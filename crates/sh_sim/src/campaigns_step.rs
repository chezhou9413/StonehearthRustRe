use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::Vec3;
use sh_assets::vanilla::raids::wild::Kind;
use std::collections::VecDeque;

use crate::campaigns::{
    CampKind, EnemyCamp, TitanGaryStage,
};
use crate::combat::{EquippedGear, HostileUnit, MonsterKind};
use crate::ecology::BulletinKind;
use crate::embark::{CitizenGender, GameModeKind};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask, APPEARANCE_PRESETS};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::resources::SimEvent;
use crate::survival::{BubbleKind, upsert_thought};
use crate::world::GameWorld;

//营地编号、成员、回营点和任务指定的出发点。普通营地仍由集结点选取落脚格。
pub(crate) type CampRaider = (u32, MonsterKind, [f32; 3], Option<[f32; 3]>);

//战役事件 ID 常量表（与 BulletinItem.ref_id 对应）
pub const EVT_GOBLIN_SHAKEDOWN: u32 = 210;
pub const EVT_CHIEF_DEATH: u32 = 211;
pub const EVT_SCOUT_WARNING: u32 = 212;
pub const EVT_AMBERSTONE_1: u32 = 220;
pub const EVT_AMBERSTONE_CANCEL: u32 = 221;
pub const EVT_HESTIA: u32 = 231;
pub const EVT_DRAGONBORN: u32 = 232;
pub const EVT_TITAN_GONG_PROMPT: u32 = 240;

pub(crate) const P_HERALD_ERDENE: &str = "stonehearth/data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/images/herald_erdene.png";
const P_REFUGEE: &str = "stonehearth/data/gm/campaigns/goblin_war/arcs/challenge/forward_scouts/encounters/images/refugee.png";
const P_ERDENE: &str = "stonehearth/data/gm/campaigns/goblin_war/arcs/climax/ogo_invasion/encounters/images/erdene.png";

impl GameWorld {
    //开拓队在首个完整昼夜后才接收自发的支线任务和敌袭。
    pub(crate) fn opening_day_complete(&self, owner: u8) -> bool {
        let age = self.calendar.elapsed_days.saturating_sub(self.town(owner).story.settled_day);
        age > 1 || (age == 1 && self.calendar.hour >= 8.0)
    }

    //任务预算随战役状态存档，读档和切换速度都不会重复发出邀请。
    pub(crate) fn can_offer_story(&self, owner: u8) -> bool {
        self.opening_day_complete(owner) && self.town(owner).story.last_story_offer_day != self.calendar.total_day()
    }

    //在营地外围生成驻军。
    pub fn spawn_enemy_camp(&mut self, owner: u8, kind: CampKind, custom_name: &str, dist: f32) -> Option<u32> {
        if matches!(kind, CampKind::Ruin(_)) { return None; }
        if kind == CampKind::UndeadCrypt { return self.place_crypt(owner, custom_name); }
        let range = [dist as u32, (dist * 1.24).ceil() as u32];
        if kind == CampKind::GoblinWolfOutpost {
            return self.place_scout_camp(owner, custom_name, Some(range));
        }
        let radius = kind.site_radius(self.resources.vanilla.as_deref()?);
        let center = self.campaign_camp_site(owner, range, radius, &[])?;
        let id = self.place_enemy_camp(owner, kind, custom_name, center, kind.initial_garrison());
        self.scout_camp(id);
        Some(id)
    }

    //首领事件按自己的队伍组成选择驻军，一般据点沿用预设。
    pub(crate) fn place_enemy_camp(&mut self, owner: u8, kind: CampKind, custom_name: &str, center: [f32; 3],
        garrison: Vec<(MonsterKind, Option<&'static str>)>) -> u32 {
        let camp_id = self.alloc_entity_id();
        let props = kind.build_props();
        let reward_gold = match kind {
            CampKind::Ruin(_) => unreachable!("{}", lang::tr("sim.campaigns_step.monuments_t_created_enemy_camps")),
            CampKind::GoblinRaidCamp => 280,
            CampKind::GoblinWolfOutpost => 320,
            CampKind::OgoInvasionCamp => 950,
            CampKind::KoboldOutpost => 480,
            CampKind::OrcWarchiefFortress => 1600,
            CampKind::UndeadCrypt | CampKind::Wild(_) => 0,
            CampKind::ForestWildsLair => 360,
            CampKind::TitanRift | CampKind::Khan(_) => 0,
        };

        self.enemy_camps.push(EnemyCamp {
            id: camp_id,
            owner,
            kind,
            name: custom_name.to_string(),
            center,
            props,
            raid_timer: 0.0,
            crypt: None,
            raid_interval: if kind == CampKind::TitanRift { crate::calendar::SIM_SECONDS_PER_HOUR / 360.0 } else { 75.0 },
            peaceful_truce: false,
            reward_gold,
            store_slots: Vec::new(),
            stolen_loot: Vec::new(),
        });

        self.wave_counter += 1;
        let wid = self.wave_counter;
        let nw = self.town(owner).scores.net_worth();
        let home = self.player_camp(owner);
        self.spawn_camp_treasure(owner, kind, camp_id, center, nw, false);
        for (idx, (mk, cname)) in garrison.into_iter().enumerate() {
            let a = (idx as f32) * 1.25;
            let rad = if idx == 0 { 0.8 } else { 3.2 };
            let [mx, my, mz] = self.formation_ground(center, a.cos() * rad, a.sin() * rad).unwrap_or(center);
            let mid = self.alloc_entity_id();
            let template = (kind == CampKind::GoblinWolfOutpost).then(|| {
                let spec = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_step.forward_camp_needs_battle_data").tribute.aftermath.outpost;
                match mk {
                    MonsterKind::GoblinWolfTrainer => spec.trainer_template.clone(),
                    MonsterKind::GoblinWorker => spec.worker_template.clone(),
                    _ => unreachable!("{}", lang::tr("sim.campaigns_step.front_line_troops_only_include")),
                }
            });
            let (tuned_hp, armor, stats) = self.monster_tuned_stats(mk, template.as_deref(), mid, nw);
            self.hostiles.push(HostileUnit {
                id: mid,
                kind: mk,
                pos: [mx, my, mz],
                yaw: (home.x - mx).atan2(home.z - mz),
                hp: tuned_hp,
                max_hp: tuned_hp,
                attack_cd: 0.8,
                target_citizen: None, siege_aim: None,
                raiding: false,
                spawn_pos: [mx, my, mz],
                wave_id: wid,
                target_town: Some(owner),
                camp_id: Some(camp_id),
                healing_target: None,
                custom_name: cname.map(str::to_string),
                anim_time: (idx as f32) * 0.4,
                moving: false,
                attack_anim_timer: 0.0,
                melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(), template, guard: None,
                armor, stats,
                buffs: Default::default(),
                carried_loot: None, defeated_by: None,
                swing_count: 0,
                patrol_timer: (idx as f32) * 1.1,
                retreat_goal: None, repath_timer: 0.0,
                path: VecDeque::new(),
            });
        }
        self.install_raid_stores(camp_id, kind);
        camp_id
    }

    //每帧推进战役、城镇晋升邀约、北境狩猎与敌营结算。
    pub fn step_campaigns(&mut self, dt: f32) {
        let mut online = [false; crate::MAX_TOWNS];
        for p in self.players.iter().filter(|p| p.is_camp_placed) {
            let town = &mut self.towns[p.player_id as usize];
            if p.online {
                online[p.player_id as usize] = true;
                if let Some(at) = town.story.suspended_at.take() {
                    town.resume_story(self.sim_time, self.calendar.hour, self.sim_time - at);
                    if p.player_id == 0 {
                        self.town_progression.reembark_hour = town.town_progression.reembark_hour;
                    }
                }
            } else {
                town.story.suspended_at.get_or_insert(self.sim_time);
            }
        }
        self.step_titan_crisis(dt);
        self.step_active_quests(dt);
        self.step_ceremonies(dt);
        self.step_town_bonuses();
        self.step_reembark_invitations();
        self.step_farewells();
        self.step_town_story();
        self.step_northern_alliance_hunt();

        //据点各自派兵。主墓室控制亡灵事件，普通营地需同时清理守卫和构件。
        let mut cleared_camps: Vec<(u32, CampKind, String, [f32; 3], u32)> = Vec::new();
        let mut spawn_raiders: Vec<CampRaider> = Vec::new();
        for i in 0..self.players.len() {
            if !self.players[i].is_camp_placed { continue; }
            let owner = self.players[i].player_id;
            self.step_story_visits(owner, dt);
            if !online[owner as usize] { continue; }
            self.step_amberstone(owner);
            //独立王国的阵营接触与战争由战役节点驱动，避免重复召集同一支军队。
            if self.town_campaign(owner).is_none() {
                self.step_tribute(owner, &mut spawn_raiders);
                self.step_scout_warning(owner);
                self.step_scout_camps(owner, dt, &mut spawn_raiders);
                self.step_goblin_invasion(owner);
                self.step_orc_war(owner);
            }
            self.step_wild(owner, dt, &mut spawn_raiders);
        }
        self.step_crypts(&online);
        let mut defenders = [0; crate::MAX_TOWNS];
        if !self.enemy_camps.is_empty() {
            for h in &self.hostiles {
                if let Some(owner) = h.target_town { defenders[owner as usize] += 1; }
            }
        }
        for camp in &mut self.enemy_camps {
            if matches!(camp.kind, CampKind::Ruin(_)) { continue; }
            if camp.kind == CampKind::UndeadCrypt {
                if camp.crypt.is_none() {
                    cleared_camps.push((camp.id, camp.kind, camp.name.clone(), camp.center, camp.reward_gold));
                }
                continue;
            }
            //袭扰营地跟随火塘存亡，侦察任务只要求消灭弓手，宝箱只由巨僵尸看守。
            if let CampKind::Wild(kind) = camp.kind {
                let clear = match kind {
                    Kind::Thieves | Kind::Raiders => camp.alive_props() == 0,
                    Kind::Scouts | Kind::Chest => !self.hostiles.iter().any(|h| h.camp_id == Some(camp.id)
                        && h.hp > 0.0 && (kind == Kind::Chest || h.kind == MonsterKind::KoboldArcher)),
                    _ => unreachable!("{}", lang::tr("sim.campaigns_step.s_camp_loitering_team")),
                };
                if clear { cleared_camps.push((camp.id, camp.kind, camp.name.clone(), camp.center, 0)); }
                continue;
            }
            let alive_guards = self.hostiles.iter().any(|h| h.camp_id == Some(camp.id) && h.hp > 0.0)
                || spawn_raiders.iter().any(|r| r.0 == camp.id);
            let alive_props = camp.alive_props() > 0;
            //摧毁传送营火会立刻终止盗虫生成，幸存守卫仍留在原地。
            let clear = !alive_props && (!alive_guards || camp.kind == CampKind::TitanRift);
            if clear {
                cleared_camps.push((camp.id, camp.kind, camp.name.clone(), camp.center, camp.reward_gold));
                continue;
            }
            if matches!(camp.kind, CampKind::TitanRift | CampKind::GoblinWolfOutpost | CampKind::Khan(_)) { continue; }
            if online[camp.owner as usize] && !camp.peaceful_truce && self.game_mode != GameModeKind::Peaceful {
                //酋长营地的袭扰由战役控制，不能叠加普通营地的无限出兵。
                if alive_guards && self.towns[camp.owner as usize].story.tribute.camp != Some(camp.id) {
                    camp.raid_timer += dt;
                    if camp.raid_timer >= camp.raid_interval && defenders[camp.owner as usize] < 26 {
                        camp.raid_timer = 0.0;
                        spawn_raiders.push((camp.id, camp.kind.raid_unit(), camp.center, None));
                    }
                }
            }
        }
        //营地援军不借用最近一次挑战或外部袭击的波次。
        let mut last_camp = None;
        for (cid, mk, center, assigned) in spawn_raiders {
            let Some(owner) = self.enemy_camps.iter().find(|c| c.id == cid).map(|c| c.owner) else { continue };
            if last_camp != Some(cid) {
                self.wave_counter += 1;
                last_camp = Some(cid);
            }
            let Some(pos) = assigned.or_else(|| self.formation_ground(center, 2.0, 2.0)) else { continue; };
            let mid = self.alloc_entity_id();
            let template = assigned.and_then(|_| self.assign_raid_member(owner, cid, mid, pos));
            let nw = self.town(owner).scores.net_worth();
            let (tuned_hp, armor, stats) = self.monster_tuned_stats(mk, template.as_deref(), mid, nw);
            self.hostiles.push(HostileUnit {
                id: mid,
                kind: mk,
                pos,
                yaw: 0.0,
                hp: tuned_hp,
                max_hp: tuned_hp,
                attack_cd: 0.6,
                target_citizen: None, siege_aim: None,
                raiding: true,
                spawn_pos: center,
                wave_id: self.wave_counter,
                target_town: Some(owner),
                camp_id: Some(cid),
                healing_target: None,
                custom_name: None,
                anim_time: 0.0,
                moving: false,
                attack_anim_timer: 0.0,
                melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(), template, guard: None,
                armor, stats,
                buffs: Default::default(),
                carried_loot: None, defeated_by: None,
                swing_count: 0,
                patrol_timer: 0.0,
                retreat_goal: None, repath_timer: 0.0,
                path: VecDeque::new(),
            });
        }
        //先登记当帧实际出发的队员，再更新命令和移除空队，避免清掉尚未完成登记的小队。
        for i in 0..self.players.len() {
            let owner = self.players[i].player_id;
            self.step_raid_orders(owner);
        }
        for (cid, kind, name, center, reward) in cleared_camps {
            //退还营地保管的实物。墓室倒塌时，剩余构件留在原位，后续不再触发守卫和宝箱。
            let Some(index) = self.enemy_camps.iter().position(|c| c.id == cid) else { continue };
            let mut camp = self.enemy_camps.remove(index);
            let owner = camp.owner;
            let stolen = std::mem::take(&mut camp.stolen_loot);
            if kind == CampKind::TitanRift { self.damage_titan(8.0); }
            if matches!(kind, CampKind::UndeadCrypt | CampKind::Wild(Kind::Scouts)) && camp.alive_props() > 0 {
                self.campaigns.crypt_ruins.push(camp);
            }
            let worth = self.town(owner).scores.net_worth();
            self.spawn_camp_treasure(owner, kind, cid, center, worth, true);
            for item in stolen {
                crate::scheduler::drop_carried_for(self, Vec3::from_array(center).floor().as_ivec3(), item, Some(owner));
            }
            let quest_id = self.close_camp_quest(cid).unwrap_or(0);
            self.set_player_gold(owner, self.player_gold(owner).saturating_add(reward));
            self.town_mut(owner).story.camps_cleared += 1;
            self.events.push(SimEvent::Combat(crate::CombatEffect::Defeat {
                pos: Vec3::from_array(center), actor: None,
            }));
            self.events.push(SimEvent::QuestCompleted {
                owner, quest_id,
                pos: Vec3::from_array(center),
                is_epic: matches!(
                    kind,
                    CampKind::OgoInvasionCamp | CampKind::OrcWarchiefFortress
                ),
            });
            self.on_camp_cleared(owner, kind, &name, reward);
            if !matches!(kind, CampKind::Khan(_)) { self.reveal_camp_treasure(cid); }
        }
    }

    //野外墓穴落地后登记任务，找不到合适的地面时不发送通知。
    pub(crate) fn spawn_wild_crypt(&mut self, owner: u8) -> Option<u32> {
        let camp_id = self.place_crypt(owner, CampKind::UndeadCrypt.label())?;
        let bid = self.push_story_bulletin_at(
            owner, BulletinKind::Alert,
            "i18n(sim.campaigns_step.s_grave_wilderness)".into(),
            "i18n(sim.campaigns_step.old_tomb_found_wilderness_skulls)".into(),
            "i18n(sim.campaigns_step.camp_sentry)",
            P_REFUGEE,
            None,
            Vec::new(),
            None,
        );
        self.register_camp_quest(
            camp_id,
            &format!("ambient_undead_crypt_{camp_id}"),
            "i18n(sim.campaigns_step.cleaning_graves_dead_wilderness)".into(),
            "i18n(sim.campaigns_step.destroy_main_grave_prevent_dead)".into(),
            "i18n(sim.campaigns_step.camp_sentry)",
            P_REFUGEE,
            Some(bid),
        );
        Some(camp_id)
    }

    //敌方营地被剿灭后的剧情推进与奖励发放。
    fn on_camp_cleared(&mut self, owner: u8, kind: CampKind, name: &str, reward_gold: u32) {
        match kind {
            CampKind::Ruin(_) => {}
            CampKind::Wild(kind) => {
                let message = match kind {
                    Kind::Thieves | Kind::Raiders => "i18n(sim.campaigns_step.fire_extinguished_camp_longer_sends)",
                    Kind::Scouts => "i18n(sim.campaigns_step.scout_archers_have_eliminated)",
                    Kind::Chest => "i18n(sim.campaigns_step.zombies_down_we_send_hearthlings)",
                    _ => unreachable!("{}", lang::tr("sim.campaigns_step.s_camp_loitering_team")),
                };
                self.push_bulletin_for(owner, BulletinKind::LevelUp, name.into(), message.into(), None, Vec::new());
            }
            CampKind::UndeadCrypt => {
                self.push_bulletin_for(owner,
                    BulletinKind::LevelUp,
                    "i18n(sim.campaigns_step.main_grave_destroyed)".into(),
                    "i18n(sim.campaigns_step.will_new_ones_tomb_watch)".into(),
                    None, Vec::new(),
                );
            }
            CampKind::GoblinRaidCamp => {
                self.give_town_gifts(owner, &[("stonehearth:refined:iron_ingot".into(), 4, crate::storage::ItemQuality::Normal)], 0);
                self.push_story_bulletin_at(
                    owner, BulletinKind::LevelUp,
                    "i18n(sim.campaigns_step.victory_coblin_s_looting_camp)".into(),
                    lang::message("sim.campaigns_step.chief_s_camp_cleared_secured", &[format_args!("{reward_gold}")]),
                    "i18n(sim.campaigns_step.pioneer_eldne)",
                    P_ERDENE,
                    None,
                    Vec::new(),
                    None,
                );
            }
            CampKind::GoblinWolfOutpost => {
                self.push_bulletin_for(owner, BulletinKind::LevelUp, lang::message("sim.campaigns_step.cleared", &[format_args!("{name}")]),
                    lang::message("sim.campaigns_step.post_cleared_secured_gold", &[format_args!("{reward_gold}")]), None, Vec::new());
            }
            //脚本生成的普通营地独立结算，不替代奥戈远征的结局。
            CampKind::OgoInvasionCamp => {
                self.push_bulletin_for(owner, BulletinKind::LevelUp, lang::message("sim.campaigns_step.cleared", &[format_args!("{name}")]),
                    lang::message("sim.campaigns_step.camp_cleared_get_gold", &[format_args!("{reward_gold}")]), None, Vec::new());
            }
            CampKind::Khan(_) => {
                self.push_bulletin_for(owner, BulletinKind::LevelUp, lang::message("sim.campaigns_step.cleared", &[format_args!("{name}")]),
                    "i18n(sim.campaigns_step.remaining_guard_installations_camp_have)".into(), None, Vec::new());
            }
            CampKind::TitanRift => {
                self.push_bulletin_for(owner, BulletinKind::LevelUp, "i18n(sim.campaigns_step.corruption_transmission_fire_extinguished)".into(),
                    "i18n(sim.campaigns_step.s_way_send_any_more)".into(), None, Vec::new());
            }
            _ => {
                self.push_bulletin_for(owner,
                    BulletinKind::LevelUp,
                    lang::message("sim.campaigns_step.we_ve_destroyed_enemy_positions", &[format_args!("{name}")]),
                    lang::message("sim.campaigns_step.successfully_emptied_garrison_completely_razed", &[format_args!("{reward_gold}")]),
                    None,
                    Vec::new(),
                );
            }
        }
    }

    //开发指令可直接在营地触发决战。
    pub fn ring_orc_titan_gong(&mut self, owner: u8) {
        self.summon_titan_at(owner, None, self.player_camp(owner), false);
    }

    //风暴先到，泰坦在二十游戏分钟后出现在地图北侧或南侧。
    pub(crate) fn summon_titan_at(&mut self, owner: u8, source: Option<u32>, pos: Vec3, slayer: bool) {
        if self.campaigns.titan.owner.is_some() || self.titan_stage(owner) == TitanGaryStage::Defeated { return; }
        self.start_titan_crisis(owner, source, pos);
        self.set_weather(crate::ecology::WeatherKind::Titanstorm);
        self.events.push(SimEvent::TitanSummoned { pos, slayer });
    }

    //处理剧情分支选择（返回 true 表示已由战役引擎接管）
    pub fn resolve_campaign_choice(&mut self, owner: u8, event_id: u32, choice_idx: u8) -> bool {
        match event_id {
            EVT_AMBERSTONE_1 | 222..=229 | 233..=239 => self.answer_clan_dialog(owner, event_id, choice_idx),
            EVT_AMBERSTONE_CANCEL => self.cancel_charging(owner),
            EVT_HESTIA => self.resolve_hestia_visit(owner, choice_idx),
            EVT_DRAGONBORN => self.resolve_dragonborn_visit(owner, choice_idx),
            EVT_TITAN_GONG_PROMPT => self.advance_gong_letter(owner),
            _ => false,
        }
    }

    //定居事件按 3∶3∶2 的权重生成石匠、弓箭手或工人。
    pub(crate) fn spawn_rabbit_clan_ally(&mut self, owner: u8, name: &str) -> (u32, String) {
        let (job, level) = match self.next_rand_u32() % 8 {
            0..=2 => (JobId::Mason, 5),
            3..=5 => (JobId::Archer, 5),
            _ => (JobId::Worker, 1),
        };
        let worker = job == JobId::Worker;
        let limits = sh_assets::vanilla::crops_ecology::AttrDistribution {
            allocated_min: if worker { 4 } else { 5 }, allocated_max: if worker { 7 } else { 9 },
            mind_min: 2, mind_max: 7, body_min: if worker { 3 } else { 1 }, body_max: 4,
            spirit_min: if worker { 3 } else { 1 }, spirit_max: 7,
        };
        self.add_rabbit_ally(owner, name, job, level, limits)
    }

    //按邀请指定的职业和属性分布迎接一名氏族居民。
    pub(crate) fn add_rabbit_ally(&mut self, owner: u8, name: &str, job: JobId, level: u8,
        limits: sh_assets::vanilla::crops_ecology::AttrDistribution) -> (u32, String) {
        let (mind, body, spirit) = crate::embark::roll_attributes(limits, || self.next_rand_u32());
        let id = self.alloc_entity_id();
        let center = self.player_camp(owner);
        let kingdom = self.player_kingdom(owner);
        let cx = center.x as i32;
        let cz = center.z as i32;
        let cy = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
        let r = self.next_rand_u32();
        let gender = if r % 2 == 0 { CitizenGender::Female } else { CitizenGender::Male };
        let name = if name.is_empty() { self.roll_kingdom_citizen_name(kingdom, gender) } else { lang::resolve_text(name) };
        let (traits, extra_traits) = self.immigrant_traits(gender);
        let work_speed = 1.0;
        let move_speed = self.resources.careers.hearthling_move_speed;
        let mut hist = vec![0u8; self.workshops.len()];
        hist[JobId::Worker.index()] = 1;
        hist[job.index()] = level;
        let mut c = Citizen {
            id,
            owner,
            name: name.clone(),
            role: job.label().to_string(),
            race: CitizenRace::Rabbit,
            outfit_style: Self::default_kingdom_outfit(kingdom),
            job,
            job_level: level,
            job_xp: 0.0,
            attributes: self.roll_attributes(),
            protection_ticks: vec![0; hist.len()],
            job_levels_history: hist,
            job_xp_history: Default::default(),
            allowed_jobs: None,
            work_orders: WorkOrderFlags::default(),
            working_for: None,
            saved_work_orders: Default::default(),
            avoid_taming: false,
            avoid_training: false,
            promotion_order: None,
            gender,
            mind,
            body,
            spirit,
            trait_effects: crate::entity::TraitEffects::collect(&self.resources, &traits, &extra_traits),
            traits,
            work_speed,
            appearance_id: (r as usize) % APPEARANCE_PRESETS.len(),
            golem: None,
            home_cell: glam::IVec3::new(cx, cy, cz),
            pos: Vec3::new(cx as f32 + 2.0, cy as f32, cz as f32 + 2.0),
            yaw: 0.0,
            anim_state: AnimState::Idle,
            anim_time: 0.0,
            prev_anim_state: AnimState::Idle,
            prev_anim_time: 0.0,
            anim_blend: 1.0,
            path: VecDeque::new(),
            move_speed,
            idle_timer: 0.2,
            path_fail_streak: 0,
            idle_rounds: 0,
            carrying: None,
            carrying_quality: Default::default(),
            carrying_maker: None,
            carrying_component: None,
            carrying_food: Default::default(),
            carrying_voxels: 0,
            fertilizer_bags: Vec::new(),
            carrying_reserve: None,
            backpack: Vec::new(),
            craft_pack: Vec::new(),
            haul_stops: Vec::new(),
            held_tool: None,
            task: CitizenTask::Idle,
            party: None,
            hp: 140.0,
            max_hp: 140.0,
            guts_ticks: 0,
            guts: self.resources.max_guts(),
            rescue_reserved_by: None,
            rescue_requested: false,
            recuperating_on_ground: false,
            gear: EquippedGear::default(),
            attack_cd: 0.0,
            cleric: Default::default(),
            food_energy: self.resources.meal_rules().initial,
            sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
            happiness: 85.0,
            morale_target: 85.0,
            journal: Default::default(),
            environment: Default::default(),
            teleport_day: None,
            thoughts: Vec::new(),
            bubble: Some((BubbleKind::ChatPositive, 5.0)),
            extra_traits,
            social_satisfaction: self.resources.social_rules().human.initial(id),
            prayer_need: 0,
            social_timer: 0.0,
            prayer_timer: 1.0,
            preferences: crate::survival::ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761)),
            last_appeal_pos: [0.0; 3],
            last_appeal_score: 0.0,
            conversation: None,
            buffs: Default::default(),
            melee: Default::default(),
            attack_recovery: 0.0,
            courage_pulse: None,
            tonic_cd_hours: 0.0,
        };
        if let Some((cell, pos)) = self.town_arrival(owner) {
            c.home_cell = cell.floor().as_ivec3();
            c.pos = pos;
        }
        c.reset_vitals(self);
        upsert_thought(&mut c, "amberstone_ally", "i18n(sim.campaigns_step.s_pleasure_join_friendly_town)", 18, 24.0);
        self.init_personality(&mut c);
        self.citizens.push(c);
        self.spawn_animal_companions(self.citizens.len() - 1);
        self.refresh_player_summaries();
        (id, lang::message("sim.campaigns_step.levels", &[format_args!("{}", level), format_args!("{}", job.label()), format_args!("{}", name)]))
    }
}
