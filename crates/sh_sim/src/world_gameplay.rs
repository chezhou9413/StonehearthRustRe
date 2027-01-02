use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, VecDeque};

use glam::{IVec2, IVec3, Vec3};
use rayon::prelude::*;

use crate::combat::{
    CombatTarget, HostileUnit, MonsterKind,
};
use crate::ecology::{
    BulletinItem, BulletinKind, CritterKind, PastureZone,
    WeatherKind,
};
use crate::embark::{CitizenGender, GameModeKind};
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask, OutfitStyle};
use crate::jobs::JobId;
use crate::survival_tasks::{DeathCause, settle_deaths};
use crate::pathfinder::find_path;
use crate::resources::SimEvent;
use crate::survival::{
    BubbleKind,
    add_vanilla_thought,
    recompute_happiness_with_catalog, upsert_thought,
};
use sh_assets::event_rules::Trigger;
use sh_assets::vanilla::jobs::CombatStance;
use crate::world::GameWorld;

pub(crate) mod social;
pub mod cleric;
pub(crate) mod traits;
mod archer;
mod ranged;
mod awareness;
mod visibility;
mod panic;
mod enemy_shots;
mod enemy_siege;
mod pursuit;
pub mod strikes;
mod flight;
mod projectiles;
mod skill_shots;
mod siege;
mod support;
pub use flight::FlightRemovals;
mod hunting;
mod gizmos;
mod meal_thoughts;
pub(crate) mod dining;
pub(crate) mod sleep;
pub mod health;
mod immigration;
pub mod space;
pub(crate) mod prayer;

//敌对怪物本步锁定的活体目标：居民或创造栏放出的战斗宠物（龙等）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EnemyTarget {
    Citizen(usize),
    Pet(usize),
}

//同分时守护兽优先，其次居民，再其次宠物。
//怪物近战以战斗宠物为目标时，挑宠物身体外圈、离自己最近的落脚格，避免模型钻进龙身里。
fn approach_pet_cell(terrain: &crate::VoxelWorld, start: IVec3, target: Vec3, radius: f32, reach: f32) -> IVec3 {
    let center = standing_cell(target);
    let min_d = radius + 0.15;
    let max_d = (reach - 0.3).max(min_d);
    let span = max_d.ceil() as i32;
    let mut best: Option<(IVec3, i32)> = None;
    for dz in -span..=span {
        for dx in -span..=span {
            let d = ((dx * dx + dz * dz) as f32).sqrt();
            if d < min_d || d > max_d { continue; }
            let walk = (start.x - (center.x + dx)).abs() + (start.z - (center.z + dz)).abs();
            for y in [center.y, center.y + 1, center.y - 1] {
                let cell = IVec3::new(center.x + dx, y, center.z + dz);
                if terrain.is_walkable(cell.x, cell.y, cell.z) {
                    if best.is_none_or(|(_, best_walk)| walk < best_walk) { best = Some((cell, walk)); }
                    break;
                }
            }
        }
    }
    best.map_or(center, |(cell, _)| cell)
}

fn target_tie_rank(target: Option<EnemyTarget>) -> (u8, usize) {
    match target {
        None => (0, 0),
        Some(EnemyTarget::Citizen(i)) => (1, i),
        Some(EnemyTarget::Pet(i)) => (2, i),
    }
}

impl GameWorld {
    //新居民与后续心情演算共用难度对应的基准值。
    pub fn happiness_baseline(&self) -> f32 {
        if self.game_mode == GameModeKind::Hard { 40.0 } else {
            self.resources.mood_rules().baseline
        }
    }

    //名册成员和新移民获得开拓精神，期满后由想法表切换到安居阶段。
    pub(crate) fn add_pioneer(&mut self, mut c: Citizen) {
        add_vanilla_thought(&mut c, self.resources.thoughts(), "stonehearth:thoughts:town:founding:pioneering_spirit", 72.0);
        self.init_personality(&mut c);
        self.citizens.push(c);
    }

    //只对新加入的居民检查伴宠特性。
    pub(crate) fn spawn_animal_companions(&mut self, first: usize) {
        self.spawn_companions_for(first..self.citizens.len());
    }

    //居民首次获得伴宠特性时，在身边生成对应的宠物。
    pub(crate) fn spawn_companions_for(&mut self, residents: std::ops::Range<usize>) {
        use sh_assets::vanilla::animal_products::Companion;
        for i in residents {
            let c = &self.citizens[i];
            if !c.has_companion_trait() { continue; }
            let pet = c.trait_effects.companion;
            let owner = c.id;
            let start = c.cell_pos();
            let mut offset = start - IVec3::new(2, 0, 2);
            if let Some(y) = self.terrain.surface_y(offset.x, offset.z) { offset.y = y + 1; }
            //偏移落在障碍或断崖时，先选附近可达格，再选主人身边。
            let cell = crate::scheduler::adjacent_or_self_cells(&self.terrain, offset).into_iter()
                .chain(crate::scheduler::adjacent_preferred_cells(&self.terrain, start))
                .find(|&p| self.topology.are_connected(start, p)).unwrap_or(start);
            let companion = if let Some(pet) = pet { Companion::Pet(pet) } else {
                let roll = self.next_rand_u32() >> 8;
                let candidates = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.companion_definition_loaded").animal_products.companions;
                candidates[roll as usize % candidates.len()]
            };
            let kind = match companion {
                Companion::Wild(species) => species.into(),
                Companion::Pet(kind) => self.pet_appearance(kind),
            };
            let id = self.alloc_entity_id();
            self.place_pet(id, kind, cell, Some(owner), true);
        }
    }

    //公告按编号递增，客户端实际展示横幅时再播放提示音。
    pub fn push_bulletin(
        &mut self,
        kind: BulletinKind,
        title: String,
        message: String,
        ref_id: Option<u32>,
        choices: Vec<String>,
    ) -> u32 {
        let id = self.alloc_entity_id();
        self.bulletins.insert(
            0,
            BulletinItem {
                id,
                recipient: (!choices.is_empty()).then_some(0),
                kind,
                title,
                message,
                day: self.calendar.total_day(),
                shown_to: Default::default(),
                continued_from: None,
                town_letter: None,
                forest_letter: None,
                handled_by: Default::default(),
                ref_id,
                choices,
                resolved: false,
                portrait_path: None,
                raid_wave: None,
                speaker_name: None,
                focus_pos: None,
                zoom_to_citizen: None,
                expires_at: None,
                quest_id: None,
            },
        );
        id
    }

    //剧情和手动调候使用基础天气，避免继承旧预报的温度。
    pub fn set_weather(&mut self, weather: WeatherKind) {
        self.set_weather_variant(weather, 0);
    }

    //同属晴朗的酷暑与寒晴也需要重新计算气温和户外效果。
    pub(crate) fn set_weather_variant(&mut self, weather: WeatherKind, variant: u8) {
        if self.weather != weather || self.weather_events.variants[0] != variant {
            self.weather = weather;
            self.weather_events.variants[0] = variant;
            self.begin_weather_effects();
            traits::weather_opinions(self, true);
            self.events.push(SimEvent::WeatherChanged {
                weather_idx: weather as u8,
            });
        }
    }

    // 每帧推进 4 大核心系统：生存与每日移民、实时战斗与怪物、天气/生态/牧场、商队/事件与信号衰变
    pub(crate) fn step_extended_gameplay(&mut self, scaled_dt: f32) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::step_extended_gameplay"));
        // 地图信号光柱倒计时
        for ping in &mut self.signal_pings {
            ping.ttl -= scaled_dt;
        }
        self.signal_pings.retain(|p| p.ttl > 0.0);
        self.step_terrain_visibility();

        //统一使用单一日历时钟换算（1 游戏小时 = 32.4 模拟秒）
        let sim_hours = scaled_dt / crate::calendar::SIM_SECONDS_PER_HOUR;
        self.step_terrain_patches(scaled_dt);
        crate::hydrology::step_water_hydrology(self, scaled_dt);
        if self.tick_count % 5 == 1 { self.update_firepits(); }
        //炮楼工人只参与施工，昼夜与灯火照常推进，长时间快进不会消耗口粮或触发睡眠。
        if !self.tower_test { self.step_survival_and_daily(scaled_dt, sim_hours); }
        self.refresh_orders();
        self.step_auras_and_care(scaled_dt, sim_hours);
        crate::traveler::step_travelers(self, scaled_dt, sim_hours);
        if !self.tower_test {
            self.step_campaigns(scaled_dt);
            crate::gm::GmGraphRunner::step(self, None);
        }
        let combat_start = self.events.len();
        self.step_combat_and_monsters(scaled_dt);
        //同一轮内的箭矢、近战和装置都已结算，最后一击能打断触手。
        if !self.campaigns.titan.tentacles.is_empty() { self.step_tentacles(); }
        //批量收包时也按动作所在的模拟步播放，弹道已有更精确的接触时刻。
        flight::time_contacts(&mut self.events[combat_start..], self.sim_time);
        self.step_ecology_and_traders(scaled_dt, sim_hours);
    }

    //推进生存需求、环境感受、交谈与每日移民报告。
    fn step_survival_and_daily(&mut self, dt: f32, sim_hours: f32) {
        let _timing = sh_assets::profile::subsystem("sim.world_gameplay.live_feel", concat!(module_path!(), "::step_survival_and_daily"));
        let hour = self.calendar.hour_f32();
        let campaign_bonus = self.campaigns.morale_bonus();
        let vanilla = self.resources.vanilla.clone().expect_text("sim.world_gameplay.hearthlings_need_loaded_food_rules");
        let meals = &vanilla.constants.meals;
        let appeal_rules = &vanilla.constants.mood.appeal;
        let sleep = &vanilla.constants.sleep;
        let thresholds = &sleep.thresholds;
        let base_happiness = self.happiness_baseline();
        let thoughts_cat = &vanilla.traits_thoughts;
        let wading = vanilla.kingdoms.iter().find(|k| k.biome == self.biome && k.customs.is_some())
            .and_then(|k| thoughts_cat.thought(&k.customs.as_ref()?.wading));

        //腐败服务按整游戏小时批量更新。
        if self.tick_count % crate::calendar::TICKS_PER_HOUR == 0 {
            self.age_stored_food();
            crate::survival_tasks::spoil_food(self);
            self.decay_mod_needs();
        }

        //周期性采样环境、黑暗与多阶段对话
        self.survival_sample_timer += dt;
        let do_env_sample = self.survival_sample_timer >= 2.0;
        //每半秒按剩余意志时间派人，床边送药仍使用原有的环境采样周期。
        if !do_env_sample && self.tick_count % 10 == 0 {
            crate::survival_tasks::dispatch_care(self, false);
        }
        if do_env_sample {
            let _timing = sh_assets::profile::system("sim.world_gameplay.ambulance_weather");
            self.survival_sample_timer = 0.0;
            self.refresh_medic_requests();
            crate::survival_tasks::dispatch_care(self, true);
            traits::weather_opinions(self, false);
            traits::empathy(&mut self.citizens, &self.resources, thoughts_cat);
        }

        let mut starved = Vec::new();
        for i in 0..self.citizens.len() {
            let _resident = sh_assets::profile::citizen(self.citizens[i].id, "sim.world_gameplay.survive");
            let c = &self.citizens[i];
            if c.environment.critical_alert.is_some() && c.hp > c.max_hp * sleep.health.alert_ratio {
                self.clear_critical_alert(i);
            }
            if let Some((_, ttl)) = &mut self.citizens[i].bubble {
                *ttl -= dt;
                if *ttl <= 0.0 {
                    self.citizens[i].bubble = None;
                }
            }

            let c = &mut self.citizens[i];
            c.preferences.tick_affinity(sim_hours);
            let recovery_due = c.race != CitizenRace::Construct && c.environment.recovery_due(
                sim_hours, self.world_seed, c.id, sleep.health.behavior.regeneration_interval_seconds);
            //居民心情按编号错峰结算，倒地时也要替换原有的轻伤记录。
            let do_mood_tick = (self.tick_count + u64::from(c.id)) % 20 == 0;
            if c.tonic_cd_hours > 0.0 {
                c.tonic_cd_hours = (c.tonic_cd_hours - sim_hours).max(0.0);
                if c.tonic_cd_hours == 0.0 && self.towns[c.owner as usize].medic_requests.contains(&c.id) {
                    let owner = c.owner;
                    self.request_medics(owner);
                }
            }
            if self.citizens[i].is_incapacitated() {
                if do_mood_tick { health::update_pain(&mut self.citizens[i], &vanilla); }
                self.advance_citizen_buffs(i, dt, true);
                continue;
            }

            if self.citizens[i].race == CitizenRace::Construct { continue; }
            if self.campaigns.titan.snared(self.citizens[i].id) {
                self.advance_citizen_buffs(i, dt, true);
                continue;
            }
            space::sample(self, i, dt, thoughts_cat);
            let c = &mut self.citizens[i];
            c.step_gear_recovery(&self.resources, dt);
            if c.buffs.sand_pulse_due(dt) && c.guts >= self.resources.max_guts() && c.hp > 0.0 {
                let loss = c.max_hp * 0.025;
                self.apply_citizen_damage(i, loss);
            }
            self.advance_citizen_buffs(i, dt, false);
            if self.citizens[i].is_incapacitated() { continue; }
            self.citizens[i].attack_recovery = (self.citizens[i].attack_recovery - dt).max(0.0);
            self.citizens[i].melee.cool_down(dt);
            //困意每小时增加，消耗热量和挨饿扣血按居民各自的饮食计时器结算。
            let c = &mut self.citizens[i];
            c.environment.sleep_hours += sim_hours;
            let hourly = c.environment.sleep_hours >= 1.0;
            if hourly {
                c.environment.sleep_hours -= 1.0;
                c.sleepiness = (c.sleepiness + thresholds.hourly_sleepiness).min(sleep.maximum);
            }
            let cycles = c.environment.calorie_cycles(sim_hours, self.world_seed, c.id, meals.behavior.calorie_interval_seconds);
            if cycles > 0 {
                let burn = c.calorie_burn(meals, &self.towns[c.owner as usize].story.gm) * self.mod_state.resident_effects(&self.resources, c).calorie_rate();
                //牧师仍会主动找饭吃，饥饿不会触发边进食边自疗的循环。
                let floor = if c.job == JobId::Cleric { meals.famished } else { meals.minimum };
                for _ in 0..cycles {
                    c.food_energy = (c.food_energy - burn).max(floor);
                    if c.food_energy <= meals.starving {
                        c.hp = (c.hp - meals.hourly_health_loss).max(0.0);
                    }
                }
            }
            if c.food_energy <= meals.starving {
                if cycles > 0 {
                    self.journal_note(i, crate::town::journal::JournalEvent::Starving, "");
                    self.warn_if_critical(i, meals.hourly_health_loss);
                }
                if do_mood_tick {
                    add_vanilla_thought(&mut self.citizens[i], thoughts_cat, "stonehearth:thoughts:hunger:starving", 2.0);
                }
                if self.citizens[i].hp <= 0.0 {
                    //交战和遭袭期间保留救援机会，单纯因饥饿耗尽生命则直接去世。
                    let c = &self.citizens[i];
                    if matches!(c.task, CitizenTask::Fight { target: Some(_), .. } | CitizenTask::Panic { .. })
                        || c.is_combat_anim_locked() || c.melee.retaliation_target(self.sim_time).is_some()
                    {
                        crate::survival_tasks::collapse(self, i);
                    } else {
                        starved.push(i);
                    }
                    continue;
                }
            } else if self.citizens[i].food_energy <= meals.famished {
                if do_mood_tick {
                    add_vanilla_thought(&mut self.citizens[i], thoughts_cat, "stonehearth:thoughts:hunger:famished", 2.0);
                }
            } else if self.citizens[i].food_energy <= meals.hungry {
                if do_mood_tick {
                    add_vanilla_thought(&mut self.citizens[i], thoughts_cat, "stonehearth:thoughts:hunger:hungry", 2.0);
                }
            }
            if recovery_due { health::regenerate(self, i); }

            let c = &mut self.citizens[i];
            if do_mood_tick {
                if let Some(thought) = wading {
                    let cell = c.cell_pos();
                    if self.terrain.get(cell.x, cell.y, cell.z).is_water() {
                        crate::survival::add_defined_thought(c, thought, 1.0);
                    }
                }
                health::update_pain(c, &vanilla);
                traits::step_appeal(c, thoughts_cat, appeal_rules, sim_hours * 20.0);
                let sleepiness = c.effective_sleepiness(&self.resources);
                if sleepiness > thresholds.fatigued_thought_threshold {
                    add_vanilla_thought(c, thoughts_cat, "stonehearth:thoughts:sleepiness:fatigued", 2.0);
                } else if sleepiness > thresholds.tired_thought_threshold {
                    add_vanilla_thought(c, thoughts_cat, "stonehearth:thoughts:sleepiness:tired", 2.0);
                }
                prayer::consider(self, i, hour, sim_hours * 20.0);
                social::trait_thoughts(&mut self.citizens[i], thoughts_cat);
            }

            //吃完和睡醒后先复查需求。出口受阻时按居民编号错峰检查，避免每帧遍历床椅。
            let task = self.citizens[i].task;
            if matches!(task, CitizenTask::Eat { .. } | CitizenTask::Sleep { .. } | CitizenTask::AwaitExit { .. }) {
                match task {
                    CitizenTask::Eat { .. } => dining::step(self, i, dt, &vanilla),
                    CitizenTask::Sleep { .. } => sleep::step(self, i, dt, sleep),
                    CitizenTask::AwaitExit { .. } if do_mood_tick => crate::survival_tasks::finish_personal_activity(self, i),
                    _ => {}
                }
                if matches!(self.citizens[i].task, CitizenTask::Idle)
                    || (self.citizens[i].task.resting_from_injury() && (cycles > 0 || do_mood_tick)) {
                    crate::ai::try_daily_needs(self, i, meals, sleep, hour);
                }
                if do_mood_tick {
                    let effect = self.mod_state.resident_effects(&self.resources, &self.citizens[i]);
                    recompute_happiness_with_catalog(&mut self.citizens[i], sim_hours * 20.0, &vanilla, base_happiness + effect.happiness);
                }
                continue;
            }

            //困意仍在整点结算，常规需求沿用个人时隙，避免全城同时找床。饥饿仍立即响应。
            if do_mood_tick || cycles > 0 {
                crate::ai::try_daily_needs(self, i, meals, sleep, hour);
            }

            //每人仍然每两秒采一次环境，按数组位置把同批移民均摊到各模拟步。
            if (self.tick_count + i as u64).is_multiple_of(40) {
                if self.resources.modifiers.affinity.is_some() {
                    self.sync_appeal_index();
                    self.refresh_preference_affinity(i);
                }
                let cpos = self.citizens[i].pos;
                if self.city_tier(self.citizens[i].owner) > 1 || campaign_bonus > 0 {
                    self.encounter_subject(i, crate::survival::TalkSubject::Town);
                }
                if campaign_bonus > 0 && self.citizens[i].owner == 0 {
                    upsert_thought(&mut self.citizens[i], "town_tier", lang::tr("sim.world_gameplay.i_m_proud_honor_town"), campaign_bonus, 6.0);
                }

                //移动达到采样间距后重采环境，同时更新遇见过的物品话题。
                if cpos.distance_squared(Vec3::from_array(self.citizens[i].last_appeal_pos)) >= appeal_rules.sample_distance.powi(2) {
                    self.sync_appeal_index();
                    let mut prefs = std::mem::take(&mut self.citizens[i].preferences);
                    let mut items = Vec::new();
                    let appeal = crate::survival::sample_appeal(self, self.citizens[i].owner, cpos, Some(&mut prefs), Some(&mut items));
                    self.citizens[i].preferences = prefs;
                    for id in items {
                        self.encounter_subject(i, crate::survival::TalkSubject::Item(id));
                    }
                    self.citizens[i].last_appeal_pos = cpos.to_array();
                    self.citizens[i].last_appeal_score = appeal;
                }
            }

            if do_mood_tick {
                let effect = self.mod_state.resident_effects(&self.resources, &self.citizens[i]);
                recompute_happiness_with_catalog(&mut self.citizens[i], sim_hours * 20.0, &vanilla, base_happiness + effect.happiness);
            }
        }

        settle_deaths(self, &starved, DeathCause::Starvation);
        self.step_conversations(dt);
        self.step_daily_reports(hour);
    }

    //进入战斗时先释放原作业的预订，防止生产调度覆盖本次攻击动作。
    pub(crate) fn begin_fighter_task(&mut self, i: usize, target: Option<CombatTarget>) {
        if !matches!(self.citizens[i].task, CitizenTask::Fight { target: current, supporting: None, .. } if current == target) {
            if let Some(CombatTarget::Monster(id)) = target {
                self.enemy_memory.entry(id).or_default().seen_by.entry(self.citizens[i].id).or_default();
            }
            crate::scheduler::interrupt_citizen_task(self, i, false);
            //先归还原任务的预约，再放下手中实物，腾出主手使用职业武器。
            if self.citizens[i].carrying.is_some() {
                crate::survival_tasks::drop_held_item_now(self, i);
            }
            self.citizens[i].task = CitizenTask::Fight { target, supporting: None, swing_timer: 0.0 };
            self.citizens[i].held_tool = match self.citizens[i].job {
                JobId::Footman | JobId::Knight => Some(crate::HeldTool::Blade),
                JobId::Archer => Some(crate::HeldTool::Bow),
                JobId::Cleric => Some(crate::HeldTool::Mace),
                _ => None,
            };
        }
    }

    //居民移动和阵亡会改变位置或下标，只在本阶段需要近邻查询时刷新。
    pub(crate) fn index_active_citizens(&mut self) {
        self.spatial.citizens.reset(self.terrain.size_x(), self.terrain.size_z());
        for (i, c) in self.citizens.iter().enumerate().filter(|(_, c)| !c.is_incapacitated()) {
            self.spatial.citizens.insert(i, c.pos.x.floor() as i32, c.pos.z.floor() as i32);
        }
    }

    //移动后按当前位置分桶，停战者不再保留双方的交战记录。
    fn index_active_hostiles(&mut self, truce_camps: &[u32]) {
        self.spatial.hostiles.reset(self.terrain.size_x(), self.terrain.size_z());
        for (idx, m) in self.hostiles.iter().enumerate() {
            if m.goblin_neutral(&self.towns) || m.camp_id.is_some_and(|id| truce_camps.contains(&id)) {
                if let Some(memory) = self.enemy_memory.get_mut(&m.id) {
                    memory.seen_by.clear();
                    memory.aggro.clear();
                }
            } else if m.hp > 0.0 && m.kind != MonsterKind::TitanGary {
                self.spatial.hostiles.insert(idx, m.pos[0] as i32, m.pos[2] as i32);
            }
        }
    }

    //追击和集结沿可通行的格子移动，保留职业移速加成与出招动作。
    fn move_fighter(&mut self, i: usize, destination: Vec3, dt: f32, attack: Option<ranged::AttackArea>) {
        if self.citizens[i].pavise(self).is_some() { return; }
        let speed = self.citizens[i].effective_move_speed(self)
            * self.campaigns.move_speed_mult();
        let c = &mut self.citizens[i];
        let start = c.cell_pos();
        let goal = standing_cell(destination);
        let CitizenTask::Fight { target, supporting, swing_timer } = &mut c.task else { return };
        *swing_timer -= dt;
        //梯口换令时先完成跨阶，站稳后再用新起点查询连通区域。
        if *swing_timer <= 0.0 && !resume_step(&self.terrain, c.pos, &mut c.path) {
            *swing_timer = 0.7 + (c.id % 6) as f32 * 0.08;
            let target = *target;
            let marching = target.is_none() && supporting.is_none();
            let occupied = !c.path.is_empty();
            let valid = c.path.back().is_some_and(|&cell| match attack {
                Some(area) => area.can_attack(&self.terrain, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5), destination),
                None => cell == goal,
            });
            let structure = if let Some(CombatTarget::Camp { id, part }) = target {
                self.camp_scenery().find(|camp| camp.id == id)
                    .map(|camp| (camp, part))
            } else { None };
            if !valid && (!occupied || structure.is_none()) {
                let path = if let (Some(area), Some((camp, part))) = (attack, structure) {
                    //先找射程内有视线的站位。远途或正面受阻时沿建筑各面寻找可达的进攻位置。
                    area.path(self, start, destination, false)
                        .or_else(|| self.siege_path(self.citizens[i].owner, camp, part, start, area))
                } else if let Some(area) = attack
                    && self.terrain.is_walkable(start.x, start.y, start.z)
                    && area.can_attack(&self.terrain, start.as_vec3() + Vec3::new(0.5, 0.0, 0.5), destination) {
                    //队员停在格边时，走回本格中心就能出手，不必另找站位。
                    Some(vec![start])
                } else if let Some(area) = attack {
                    area.path(self, start, destination, false)
                } else if self.topology.are_connected(start, goal) {
                    crate::pathfinder::march_path(self, self.citizens[i].owner, start, &[goal])
                } else if marching {
                    //旗帜格被家具或后建的墙占用时，只允许走到到达半径内的可达邻格。
                    let radius_sq = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.march_requires_rules_engagement").constants.battle.arrival_sq;
                    let mut goals = crate::scheduler::adjacent_preferred_cells(&self.terrain, goal);
                    goals.retain(|&cell| self.topology.are_connected(start, cell)
                        && (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).distance_squared(destination) <= radius_sq);
                    crate::pathfinder::march_path(self, self.citizens[i].owner, start, &goals)
                } else { None };
                let c = &mut self.citizens[i];
                if let Some(path) = path {
                    c.path.clear();
                    let skip_start = path.len() > 1;
                    c.path.extend(path.into_iter().skip_while(|p| skip_start && *p == start));
                } else if let Some(target) = target {
                    //活物移动时沿用同一目标上次可达的路线，下一轮再更新出手点。
                    if !matches!(target, CombatTarget::Monster(_)) { c.path.clear(); }
                    self.block_siege_target(i, target);
                } else {
                    c.path.clear();
                }
            }
        }
        let c = &mut self.citizens[i];
        let from = c.pos;
        let mut pos = from.to_array();
        let following = !c.path.is_empty();
        let moved = step_along_voxel_path(&self.terrain, &mut pos, &mut c.yaw, &mut c.path, speed, dt);
        c.pos = Vec3::from_array(pos);
        //走完旧路或遇到封路后立即追踪新位置，真正无路时仍保留寻路间隔。
        if following && c.path.is_empty() && let CitizenTask::Fight { swing_timer, .. } = &mut c.task {
            *swing_timer = 0.0;
        }
        if !c.is_combat_anim_locked() {
            let p = c.cell_pos();
            let pose = if !moved { c.combat_idle_anim() }
                else if self.terrain.is_deep_water_swim(p.x, p.y, p.z) { AnimState::Swim }
                else { AnimState::Run };
            c.move_anim(pose, from);
        }
    }

    //按出手和命中的先后结算战斗、机关、治疗及双方移动。
    fn step_combat_and_monsters(&mut self, dt: f32) {
        let _timing = sh_assets::profile::subsystem("sim.world_gameplay.combat", concat!(module_path!(), "::step_combat_and_monsters"));
        self.refresh_gear_requests();

        //按城镇独立推进普通和困难模式的自然袭击。
        self.step_ambient_threats(dt);
        self.step_mount_fire();
        self.step_orbit();

        //架子被拆除时原站位会失效。正在跨阶的单位先走完当前一步。
        for m in &mut self.hostiles {
            if m.hp <= 0.0 || !m.path.is_empty() || m.kind == MonsterKind::TitanGary || m.kind.is_tentacle() { continue; }
            let p = standing_cell(Vec3::from_array(m.pos));
            if !self.terrain.is_walkable(p.x, p.y, p.z) && !self.terrain.is_ladder(p.x, p.y, p.z) {
                m.land_after_construction(&self.terrain, p);
            }
        }

        let truce_camps: Vec<_> = self.enemy_camps.iter().filter(|c| c.peaceful_truce).map(|c| c.id).collect();
        self.spatial.battle_menace.clear();
        self.spatial.battle_sight.clear();
        self.spatial.battle_radius.clear();
        let mut largest_radius = 0.0_f32;
        for m in &self.hostiles {
            let (menace, sight, radius) = self.hostile_perception(m);
            largest_radius = largest_radius.max(radius);
            self.spatial.battle_menace.push(m.dev_custom.menace.unwrap_or(menace));
            self.spatial.battle_sight.push(sight);
            self.spatial.battle_radius.push(radius);
        }
        //只在存在敌人时更新索敌桶，候选下标在本轮死亡清理前有效。
        if !self.hostiles.is_empty() {
            self.index_active_hostiles(&truce_camps);
            self.observe_hostiles();
        }
        for memory in self.enemy_memory.values_mut() {
            memory.cooldowns.retain_mut(|(_, left)| {
                *left -= dt;
                *left > 0.0
            });
        }
        self.step_alert_banners();
        self.advance_mod_statuses();
        self.step_gizmo_actions(dt);
        self.index_hunts();
        for i in 0..self.players.len() {
            self.advance_guardian_strike(self.players[i].player_id, dt);
        }
        self.advance_ailments();
        self.advance_melee(dt);
        //居民本轮索敌前先合并已经发生的近战受击。
        self.share_combat_threats();
        let has_destructible_camps = self
            .enemy_camps
            .iter()
            .any(|c| !c.peaceful_truce && c.alive_props() > 0) || !self.campaigns.titan.roots.is_empty();
        let has_active_combat_work = !self.hostiles.is_empty() || !self.projectiles.is_empty()
            || has_destructible_camps
            || self.towns.iter().any(|town| town.in_combat() || town.orders.has_orders()
                || town.parties.iter().any(|p| p.order != crate::combat::PartyOrder::None))
            || self.citizens.iter().any(|c| c.is_incapacitated() || c.attack_cd > 0.0
                || matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::Panic { .. }) || c.hp < c.max_hp - 0.5
                || self.condition_panic_rule(c).is_some()
                || (!self.wild_critters.is_empty() && self.hunt_due(c)));
        if !has_active_combat_work {
            return;
        }
        let constants = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.salvo_parameters_loaded_yet").constants;
        let targeting = &constants.melee;
        let (player_threshold, focus_max, npc_threshold) = (targeting.player_threshold, targeting.focus_max, targeting.npc_threshold);
        let arrival_sq = constants.battle.arrival_sq;
        let recovery = constants.battle.attack_recovery;
        let melee_margin = constants.battle.melee_margin;
        let kite_margin = constants.battle.kite_margin;
        let mut nearby = Vec::new();
        let mut dead_indices: Vec<usize> = Vec::new();
        let mut projectiles = std::mem::take(&mut self.projectiles);
        let mut available_for_support = Vec::new();
        let mut attack_arrivals = Vec::new();
        let safety_radius = constants.healing.safety_radius;
        let outside_penalty = constants.healing.outside_penalty;
        let sight = constants.battle.sight_sq.sqrt();
        let min_menace = constants.battle.min_menace;
        let mut hunts_indexed = false;
        let mut claimed_prey = None;
        for i in 0..self.citizens.len() {
            let _resident = sh_assets::profile::citizen(self.citizens[i].id, "sim.world_gameplay.combat");
            let previous_cd = self.citizens[i].attack_cd;
            self.citizens[i].attack_cd = (previous_cd - dt).max(0.0);
            //只有完整收势才开始公共恢复，防御、硬直和治疗不触发。
            let c = &mut self.citizens[i];
            if c.anim_state.is_defense() { c.anim_time += dt; }
            if previous_cd > 0.0 && c.attack_cd <= 0.0 && (c.anim_state.is_bow_action() || c.anim_state.is_melee_action())
                && matches!(c.task, CitizenTask::Fight { target: Some(_), .. }) {
                c.attack_recovery = recovery;
            }

            if self.campaigns.titan.snared(self.citizens[i].id) && !self.citizens[i].is_incapacitated() {
                self.citizens[i].bubble = Some((BubbleKind::Alert, 1.0));
                continue;
            }

            //先完成本轮全体居民的治疗和恢复，再清理仍然耗尽意志的人。
            if self.citizens[i].is_incapacitated() {
                if self.citizens[i].golem.is_some() || crate::survival_tasks::step_downed(self, i) { dead_indices.push(i); }
                continue;
            }
            if self.citizens[i].gear.deployed && self.citizens[i].pavise(self).is_none() {
                self.citizens[i].gear.deployed = false;
            }
            if self.continue_panic(i) { continue; }
            if self.citizens[i].anim_state.is_defense() {
                if self.citizens[i].attack_cd > 0.0 { continue; }
                let idle = self.citizens[i].combat_idle_anim();
                self.citizens[i].set_anim(idle, true);
            }
            //编队指令和临时反击都不能打断领信物、换装、启程或紧急解困。
            if self.on_expedition(&self.citizens[i])
                || matches!(self.citizens[i].task, CitizenTask::CollectTool(_) | CitizenTask::Promoting { .. }
                    | CitizenTask::DepartTown { .. } | CitizenTask::Teleport { .. } | CitizenTask::Manual { .. }) { continue; }
            //护送和施法由护理任务推进，索敌和编队不能在途中抢走救援者。
            if matches!(self.citizens[i].task, CitizenTask::Rescue { .. } | CitizenTask::ClericCare { .. }
                | CitizenTask::HealPatient { magic: true, .. }) { continue; }

            let c = &self.citizens[i];
            let (combat_job, job_stance) = self.combat_role(c);
            let is_soldier = combat_job || c.party.is_some();
            //警戒时先赶往安全点，进入防区的平民留在旗帜附近自卫。
            let owner = c.owner;
            let town_safety = self.town(owner).safety.assigned(c.id);
            let alert_militia = !is_soldier && c.golem.is_none() && town_safety.is_some_and(|center|
                in_order_area(center, safety_radius, true, c.pos, 0.0));
            //发怒的平民可就近迎敌，但不因此领到编队命令、攻城目标或值勤经验。
            let stance = if alert_militia { CombatStance::Aggressive } else { job_stance };
            if !is_soldier && stance != CombatStance::Aggressive {
                if matches!(self.citizens[i].task, CitizenTask::Fight { .. }) {
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                }
                if !self.town(owner).town_alert && !self.hostiles.is_empty()
                    && (self.tick_count + u64::from(self.citizens[i].id)) % 15 == 0
                {
                    self.avoid_threats(i, &mut nearby);
                }
                continue;
            }

            //驻防使用旗帜的方形防区，集结时优先赶路。
            let cpos = self.citizens[i].pos;
            let (party_order, target_id) = if !is_soldier {
                (crate::combat::PartyOrder::None, None)
            } else {
                self.current_order(&self.citizens[i])
            };
            //战技命中后保留施法动作到恢复结束，撤离和移动命令仍能优先接管。
            if matches!(self.citizens[i].anim_state, AnimState::ClericCast | AnimState::Roar)
                && self.citizens[i].attack_recovery > 0.0
                && matches!(self.citizens[i].task, CitizenTask::Fight { .. })
                && !matches!(party_order, crate::combat::PartyOrder::Move(_)) { continue; }
            let party_target = self.order_destination(&self.citizens[i], party_order, target_id)
                .or_else(|| {
                    if !combat_job || party_order != crate::PartyOrder::None || stance != CombatStance::Aggressive {
                        return None;
                    }
                    self.intercept_point(i)
                });
            let attack = self.attack_reach(&self.citizens[i]);
            let range = attack.against(0.5);
            let (search_center, aggro_radius, ignore_enemies) = if alert_militia {
                (town_safety.expect_text("sim.world_gameplay.militia_entered_security_zone"), safety_radius, false)
            } else {
                match party_order {
                    crate::combat::PartyOrder::Move(_) => (cpos, 0.0, true),
                    crate::combat::PartyOrder::Defend(p) => (Vec3::from_array(p), self.defense_radius() as f32, false),
                    crate::combat::PartyOrder::Patrol(p) => (Vec3::from_array(p), 22.0, false),
                    //攻移途中以队员自身为中心索敌，避免远处的旗帜吸走沿途敌人的优先级。
                    crate::PartyOrder::Attack(_) | crate::PartyOrder::Siege { .. } | crate::PartyOrder::Hunt(_)
                    | crate::PartyOrder::None => (cpos, sight, false),
                }
            };
            let defending = alert_militia || matches!(party_order, crate::PartyOrder::Defend(_));
            let patrol = matches!(party_order, crate::PartyOrder::Patrol(_));
            let leash = (defending || patrol).then_some((search_center, aggro_radius, defending));
            let cur_fight_id = self.citizens[i].fighting_monster();
            //驻防跟随的是友军。只有点名攻击才覆盖自卫目标，攻移和巡逻本身不指定敌人。
            let siege = matches!(party_order, crate::PartyOrder::Siege { .. });
            let objective = if let crate::PartyOrder::Siege { camp, part, .. } = party_order {
                self.siege_target(&self.citizens[i], camp, part, sight)
            } else { None };
            let attacking = siege || matches!(party_order, crate::PartyOrder::Attack(_));
            //明确的进攻令覆盖日常被动和自卫姿态，撤令后仍使用各职业的原有设置。
            let proactive = attacking || stance == CombatStance::Aggressive;
            let designated = match objective {
                Some((CombatTarget::Monster(id), _)) => Some(id),
                _ if attacking => target_id,
                _ => None,
            };
            //点名目标短暂消失时停射，禁止自动改射从旁经过的敌人或营地。
            let lost = designated.is_some_and(|id| self.hostiles.index_of(id)
                .is_none_or(|j| !self.hostile_in_view(&self.hostiles[j])));
            let ignore_enemies = ignore_enemies || lost || (siege && objective.is_none());
            let forced = designated.or_else(|| match stance {
                CombatStance::Defensive if !attacking => self.citizens[i].melee.retaliation_target(self.sim_time),
                _ => None,
            });
            //姿态变化可以收弓，已离手的箭和已开始的近战各自完成结算。
            if self.citizens[i].anim_state.is_bow_action()
                && let CitizenTask::Fight { target: Some(target), .. } = self.citizens[i].task
                && match target {
                    CombatTarget::Wildlife { owner, .. } => !proactive || attacking || ignore_enemies
                        || self.town(owner).town_alert || owner != self.citizens[i].owner,
                    CombatTarget::Monster(id) => lost || designated.is_some_and(|enemy| enemy != id)
                        || !proactive && forced != Some(id),
                    _ => !proactive && !attacking,
                }
            {
                self.citizens[i].attack_cd = 0.0;
                self.citizens[i].set_anim(AnimState::ArcherIdle, true);
            }
            if previous_cd > 0.0 && self.citizens[i].anim_state.is_melee_action() {
                if !ignore_enemies && matches!(self.citizens[i].task, CitizenTask::Fight { target: Some(_), .. }) {
                    if self.advance_melee_action(i, &truce_camps, &mut nearby, dt) { continue; }
                } else {
                    self.citizens[i].attack_cd = 0.0;
                    self.citizens[i].melee.cancel();
                }
            }
            if previous_cd > 0.0 && let Some(launch) = attack.launch && self.citizens[i].anim_state.is_bow_action()
                && !ignore_enemies && let CitizenTask::Fight { target: Some(target), .. } = self.citizens[i].task
                && self.advance_archer_action(i, target, launch, previous_cd, dt, &truce_camps, &mut projectiles)
            {
                continue;
            }
            //实体命令按编号结算，普通进攻旗仍支持任务标记。
            let ordered_structure = if siege {
                objective.filter(|(target, _)| matches!(target, CombatTarget::Camp { .. }))
            } else if is_soldier && target_id.is_none() && let crate::PartyOrder::Attack(flag) = party_order {
                self.ordered_camp_piece(Vec3::from_array(flag), cpos)
            } else { None };
            let focus = self.mod_state.battle.focus(self.citizens[i].id, self.tick_count);
            let mut nearest_enemy = None;
            if ordered_structure.is_none() && !ignore_enemies && (!proactive || forced.is_some()) {
                if let Some(id) = forced && let Some(j) = self.hostiles.index_of(id)
                    && self.hostiles[j].kind != MonsterKind::TitanGary
                    && let Some(pos) = self.combat_target_position(CombatTarget::Monster(id), &truce_camps, cpos)
                    && (!defending || in_order_area(search_center, aggro_radius, true, pos,
                        attack.against(self.spatial.battle_radius[j])))
                {
                    nearest_enemy = Some((j, pos));
                }
            } else if ordered_structure.is_none() && !ignore_enemies && !self.hostiles.is_empty() {
                let c = &self.citizens[i];
                let floor = if attacking || self.job_work(c).hunter { 0.0 } else { min_menace };
                //防区外只搜到武器能覆盖的最远一格。先评价当前目标，绕墙过程中保留已锁定的敌人。
                let query = if defending { aggro_radius + attack.against(largest_radius) } else { aggro_radius };
                self.spatial.hostiles.query_radius(search_center.floor(), query, &mut nearby);
                let locked = cur_fight_id.and_then(|id| self.hostiles.index_of(id))
                    .filter(|&j| !self.hostile_at_truce(&self.hostiles[j]) && self.hostiles[j].kind != MonsterKind::TitanGary);
                let region = self.topology.region_of(c.cell_pos());
                let mut best_score = (f32::INFINITY, usize::MAX);
                for j in locked.into_iter().chain(nearby.iter().copied().filter(|&j| Some(j) != locked)) {
                    let hostile = &self.hostiles[j];
                    let pos = Vec3::from_array(hostile.pos);
                    let current = Some(j) == locked;
                    if hostile.hp <= 0.0 || (patrol && !in_order_area(search_center, aggro_radius, false, pos, 0.0))
                        || (!current && cpos.floor().distance_squared(pos.floor()) > sight * sight) { continue; }
                    let reach = attack.against(self.spatial.battle_radius[j]);
                    let penalty = if defending {
                        let Some(cost) = Self::defense_penalty(search_center, aggro_radius, pos, reach, outside_penalty)
                            else { continue };
                        cost
                    } else { 0.0 };
                    let extra = self.enemy_memory.get(&hostile.id)
                        .and_then(|m| m.seen_by.get(&c.id)).copied().unwrap_or_default();
                    let threat = self.spatial.battle_menace[j] + extra - penalty;
                    if threat <= 0.0 { continue; }
                    let value = hostile.target_score(threat, pos.floor().distance_squared(cpos), focus_max);
                    if value <= floor { continue; }
                    //先通过威胁门槛，再比较换人收益，避免锁定本来不构成威胁的对象。
                    let score = if focus == Some(hostile.id) { f32::NEG_INFINITY } else if current {
                        -value * player_threshold
                    } else { -value };
                    if (score, j) >= best_score { continue; }
                    let reachable = region != 0 && self.topology.region_of(standing_cell(pos)) == region;
                    if !reachable {
                        let d2 = if attack.launch.is_some() { pos.floor().distance_squared(cpos.floor()) } else { pos.distance_squared(cpos) };
                        if d2 > reach * reach { continue; }
                    }
                    if (!reachable || !current) && !self.sees_opponent(c, pos) { continue; }
                    best_score = (score, j);
                    nearest_enemy = Some((j, pos));
                }
            }

            //活物和营地共用起手与收势规则，只有活物会触发弓手后撤。
            let opponent = nearest_enemy.map(|(j, pos)| {
                let reach = attack.against(self.spatial.battle_radius[j]);
                (CombatTarget::Monster(self.hostiles[j].id), pos, reach)
            }).or_else(|| {
                //追猎途中先应敌，没有敌人时按点名位置寻找射击站位，不改射附近的其他动物。
                if let (crate::PartyOrder::Hunt(pos), Some(id)) = (party_order, target_id) {
                    return Some((CombatTarget::Wildlife { id, owner }, pos.into(), range));
                }
                if ignore_enemies || !(combat_job || attacking) { return None; }
                ordered_structure.or_else(|| {
                    if !proactive || designated.is_some() || !has_destructible_camps
                        || party_order == crate::PartyOrder::None && party_target.is_some() { return None; }
                    self.find_nearest_siege_target(search_center, aggro_radius, &self.citizens[i], defending)
                }).map(|(target, pos)| (target, pos, if attack.launch.is_some() { range } else { range.max(2.6) }))
            }).or_else(|| {
                if attacking || ignore_enemies || self.wild_critters.is_empty()
                    || attack.launch.is_none() || (!defending && !patrol && party_target.is_some())
                    || !self.hunt_due(&self.citizens[i]) { return None; }
                let area = ranged::AttackArea { range, launch: attack.launch, leash };
                if party_order == crate::PartyOrder::None
                    && let Some(target) = self.marked_hunt(&self.citizens[i], area, &mut claimed_prey) {
                    return Some(target);
                }
                if !proactive { return None; }
                self.choose_hunt(i, area, &mut hunts_indexed, &mut nearby)
            });
            if let Some((target, pos, reach)) = opponent {
                self.begin_fighter_task(i, Some(target));
                let monster = matches!(target, CombatTarget::Monster(_));
                let area = ranged::AttackArea { range: reach, launch: attack.launch, leash };
                if let Some((j, _)) = nearest_enemy
                    && !self.resources.abilities.tactics.is_empty()
                    && (!defending || in_order_area(search_center, aggro_radius, true, cpos, 0.0))
                    && self.try_mod_skill(i, j, forced.is_some() || focus == Some(self.hostiles[j].id), search_center, aggro_radius, defending) {
                    continue;
                }
                let pursuing = !area.can_attack(&self.terrain, cpos, pos);
                if pursuing {
                    let seek_stand = attacking || matches!(target, CombatTarget::Camp { .. }) || attack.launch.is_some() || defending;
                    self.move_fighter(i, pos, dt, seek_stand.then_some(area));
                    //本步追入射程就起手，不给目标再移动一步后才检查距离。
                    let c = &self.citizens[i];
                    if c.pos == cpos || !area.after_pursuit(&self.terrain, c.pos, pos, monster && c.path.is_empty(), melee_margin) {
                        continue;
                    }
                }
                let c = &mut self.citizens[i];
                let dir = pos - c.pos;
                if dir.x * dir.x + dir.z * dir.z > 0.001 { c.yaw = dir.x.atan2(dir.z); }
                if let CitizenTask::Fight { swing_timer, .. } = &mut c.task { *swing_timer = 0.0; }
                if c.attack_cd <= 0.0 && c.attack_recovery <= 0.0 {
                    if let Some(launch) = attack.launch {
                        self.begin_archer_action(i, launch);
                    } else {
                        self.begin_melee(i, target, &mut nearby);
                    }
                } else if !self.citizens[i].is_combat_anim_locked() {
                    let mut stance = self.citizens[i].combat_idle_anim();
                    if !pursuing && attack.launch.is_some() && monster && self.job_work(&self.citizens[i]).can_kite
                        && self.citizens[i].attack_recovery > 0.0 && self.citizens[i].pavise(self).is_none()
                        && self.topology.are_connected(standing_cell(cpos), standing_cell(pos))
                    {
                        let step = self.citizens[i].effective_move_speed(self) * self.campaigns.move_speed_mult() * dt;
                        if let Some((next, yaw)) = area.retreat(&self.terrain, cpos, pos, step, kite_margin, false) {
                            self.citizens[i].pos = next;
                            self.citizens[i].yaw = yaw;
                            stance = AnimState::Run;
                        }
                    }
                    self.citizens[i].path.clear();
                    self.citizens[i].move_anim(stance, cpos);
                }
            } else if siege && (!self.siege_exclusions(&self.citizens[i]).is_empty()
                || party_target.is_some_and(|goal| goal.distance_squared(cpos) <= arrival_sq)) {
                //没有可见守军或暂时无路时原地待命，抵达旗点不能结束清剿。
                self.begin_fighter_task(i, None);
                self.report_siege_block(i);
                let pose = self.citizens[i].combat_idle_anim();
                self.citizens[i].set_anim(pose, false);
            } else if let Some(goal) = party_target {
                //定点驻防和巡逻没有结束时间。到位后允许严重饥饿的队员取餐，遇敌或警戒仍优先归队。
                let c = &self.citizens[i];
                let on_guard = matches!(party_order, crate::PartyOrder::Defend(_) | crate::PartyOrder::Patrol(_));
                let can_eat = on_guard && target_id.is_none() && c.race != CitizenRace::Construct
                    && c.food_energy <= self.resources.meal_rules().famished
                    && !self.town(owner).town_alert && !self.town(owner).in_combat();
                if can_eat && matches!(c.task, CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. }) { continue; }
                //旗帜在岸上时先完成登岸或离梯，避免隔着高度差提前结束行军。
                let feet = standing_cell(cpos);
                let end = standing_cell(goal);
                let leaving = (self.terrain.is_ladder(feet.x, feet.y, feet.z) && !self.terrain.is_ladder(end.x, end.y, end.z)
                    || self.terrain.get(feet.x, feet.y, feet.z).is_water() && self.terrain.get(end.x, end.y, end.z).is_air())
                    && self.topology.are_connected(feet, end);
                //军营值勤要进到指定的室内格，不能在门外按普通队旗的到达半径停下。
                let stationed = on_guard && self.town(owner).orders.duty.get(&c.id) == Some(&party_order);
                if (if stationed { feet != end } else { goal.distance_squared(cpos) > arrival_sq }) || leaving
                    || (cpos.y - feet.y as f32).abs() > 0.001 || !self.terrain.is_walkable(feet.x, feet.y, feet.z) {
                    self.begin_fighter_task(i, None);
                    self.move_fighter(i, goal, dt, None);
                } else {
                    if can_eat && matches!(c.task, CitizenTask::Idle) && c.path.is_empty()
                        && (self.tick_count + u64::from(c.id)) % 20 == 0 && self.walk_response(c).is_none()
                        && !c.buffs.has(crate::buffs::BuffKind::Lightning)
                        && crate::survival_tasks::try_begin_eat(self, i) { continue; }
                    if on_guard && self.citizens[i].job.is_combat()
                        && matches!(self.citizens[i].task, CitizenTask::Idle | CitizenTask::Fight { .. }) {
                        self.accrue_protection(i, true);
                    }
                    if matches!(party_order, crate::PartyOrder::Attack(_)) && target_id.is_none()
                        && let Some(p) = self.citizens[i].party
                        && self.town(owner).parties[p as usize].has_order_for(self.citizens[i].id) {
                        self.begin_fighter_task(i, None);
                        self.citizens[i].path.clear();
                        let pose = self.citizens[i].combat_idle_anim();
                        self.citizens[i].set_anim(pose, false);
                        attack_arrivals.push((i, owner, p));
                        continue;
                    }
                    if (target_id.is_none() || lost) && matches!(party_order, crate::combat::PartyOrder::Move(_) | crate::combat::PartyOrder::Attack(_)) {
                        self.finish_position_order(i);
                    }
                    if matches!(self.citizens[i].task, CitizenTask::Fight { .. }) {
                        crate::scheduler::interrupt_citizen_task(self, i, false);
                    }
                }
            } else if matches!(self.citizens[i].task, CitizenTask::Fight { supporting: None, .. }) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            } else if self.citizens[i].party.is_some() && matches!(self.citizens[i].task,
                CitizenTask::Idle | CitizenTask::PatrolDuty { .. } | CitizenTask::Fight { supporting: Some(_), .. }) {
                available_for_support.push(i);
            }
        }
        self.finish_attack_arrivals(&attack_arrivals);
        self.join_party_combat(&available_for_support, &truce_camps, dt);
        settle_deaths(self, &dead_indices, DeathCause::Injury);

        //居民移动和阵亡后刷新附近候选，近战与战吼影响本轮敌方选人。
        self.share_enemy_threats(&mut nearby);
        if !self.hostiles.is_empty() {
            self.index_active_citizens();
            self.spot_raiders(&mut nearby);
        } else {
            for contacts in &mut self.spatial.raid_contacts { contacts.clear(); }
        }
        let menace: Vec<_> = if self.hostiles.is_empty() { Vec::new() } else {
            self.citizens.iter().map(|c| self.citizen_menace(c)).collect()
        };
        self.step_enemy_panic(&menace, &mut nearby);
        self.prepare_enemy_heals(dt, &mut nearby);
        let mut hostile_targets: Vec<Option<EnemyTarget>> = vec![None; self.hostiles.len()];
        let sites = self.siege_sites();
        let guardians: Vec<_> = self.players.iter().filter_map(|p| self.guardian_opponent(p.player_id)).collect();
        let mut objectives = vec![None; self.hostiles.len()];
        let camp_centers: Vec<_> = self
            .players
            .iter()
            .filter(|p| p.is_camp_placed)
            .map(|p| (p.player_id, Vec3::from_array(p.camp_center)))
            .collect();
        let enemy_camp_centers: Vec<_> = self
            .enemy_camps
            .iter()
            .filter(|c| self.towns[c.owner as usize].story.tribute.camp != Some(c.id) && c.kind != crate::CampKind::GoblinWolfOutpost
                && c.can_receive_loot())
            .map(|c| (c.id, c.owner, Vec3::from_array(c.center)))
            .collect();
        //窃贼只把物资送回本次出击所属的营地，营地已毁时选择同一战役最近的友军。
        let retreat_camp = |m: &HostileUnit, pos: Vec3| {
            enemy_camp_centers.iter().filter(|c| Some(c.1) == m.target_town)
                .min_by_key(|c| (Some(c.0) != m.camp_id, c.2.distance_squared(pos).to_bits()))
                .copied()
        };
        //窃贼和居民共用地面货物的空间索引，真正拾取时再核对预约状态。
        let stealing = self.hostiles.iter().any(|m|
            m.kind.is_thief() && m.carried_loot.is_none() && m.raid_order(&self.towns).is_none()
                && (m.raiding || m.camp_id.is_none()));
        if stealing { self.sync_appeal_index(); }
        let theft_owners = (stealing && self.players.len() > 1)
            .then(|| self.dropped_items.iter().map(|it| self.drop_owner(it)).collect::<Vec<_>>());
        let data = self.resources.vanilla.as_deref().expect_text("sim.world_gameplay.we_need_monster_templates_fight");
        let intercept = self.resources.vanilla.as_ref().map(|v| v.tribute.orders.intercept_radius.powi(2));
        //索敌、找射击点和收势后撤共用同一个守卫活动半径。
        let guard_zone = |m: &HostileUnit, towns: &[crate::TownState]| {
            if !m.is_guard() { return None; }
            let radius = if let Some(member) = &m.guard {
                member.leash
            } else { match (m.target_story(towns).and_then(|story| story.khan.guard_tier(m.id)), m.kind) {
                (Some(tier), _) => data.orc_war.camps[&tier].leash,
                (_, MonsterKind::GoblinWorker) => data.tribute.aftermath.outpost.leash,
                (_, kind) if kind.is_titan_minion() => 35.0,
                _ => 24.0,
            }};
            Some((Vec3::from_array(m.spawn_pos), radius))
        };
        let targeting = sh_assets::profile::system("sim.world_gameplay.enemy_demands_pursuits");
        let target_info = |id, owner, pos: Vec3, menace| awareness::Target {
            id, owner, pos, grid: pos.floor(), region: self.topology.region_of(standing_cell(pos)), menace,
        };
        let residents: Vec<_> = self.citizens.iter().zip(&menace).map(|(c, &threat)| {
            (!c.is_incapacitated()).then(|| target_info(c.id, c.owner, c.pos, threat))
        }).collect();
        //只对当前存活的战宠参与威胁评分。
        let pets: Vec<_> = self.wild_critters.iter().enumerate().filter_map(|(index, w)| {
            let p = w.pet_combat?;
            (p.hp > 0.0).then(|| (index, target_info(w.id, p.owner, Vec3::from_array(w.pos),
                p.power * 2.0 + f32::from(p.level) * 5.0 + 10.0)))
        }).collect();
        //袭击队员先通报正在交战的目标，后排无需等自己挨打才接应。
        let mut wave_contacts = crate::nav::FastIdMap::default();
        for h in &self.hostiles {
            if h.raiding && h.wave_id != 0 && h.hp > 0.0 && !self.hostile_at_truce(h)
                && let Some(i) = h.target_citizen.and_then(|id| self.citizens.index_of(id))
                && residents[i].is_some()
            {
                wave_contacts.entry(h.wave_id).or_insert(i);
            }
        }
        //敌人只改自己的追击状态和目标槽位，按原顺序收集寻路请求，伤害仍在后面顺序结算。
        let enemies = self.hostiles.par_iter_mut().zip(hostile_targets.par_iter_mut())
            .zip(objectives.par_iter_mut()).enumerate().with_min_len(16);
        let mut routes: Vec<_> = enemies.map_init(Vec::new, |nearby, (mi, ((m, target_slot), objective_slot))| {
            if m.hp <= 0.0 || m.panic.is_some() || m.hit_stunned() || m.kind == MonsterKind::TitanGary
                || m.healing_target.is_some() || m.casting_heal() { return None; }
            let pos = Vec3::from_array(m.pos);
            let home = Vec3::from_array(m.spawn_pos);
            let start = standing_cell(pos);
            let zone = guard_zone(m, &self.towns);
            let ranged = m.ranged(data);
            if m.goblin_neutral(&self.towns) {
                if m.active_shot(ranged).is_some() { m.cancel_aim(); }
                return None;
            }
            let truce = m.camp_id.is_some_and(|id| truce_camps.contains(&id));
            let range = m.range(data);
            let area = ranged::AttackArea::enemy(ranged, range, zone);
            let story = m.target_story(&self.towns);
            let objective = story.and_then(|s| s.visits.dragon_guard)
                .filter(|g| g.wave == m.wave_id).and_then(|g| {
                let target = g.objective(m.id);
                Some(enemy_siege::Objective::story(g.owner, target, g.target_position(target)?))
            }).or_else(|| {
                let (target, pos) = story?.gm.egg_target(m.wave_id)?;
                Some(enemy_siege::Objective::story(m.target_town?, target, pos))
            });
            let breaker = !sites.is_empty() && (m.tuning(data).is_some_and(|d| d.moves.can_siege)
                || story.is_some_and(|s| s.gm.wave_members.get(&m.id).is_some_and(|look| look.siege)));
            let mut target = None;
            let thief_fleeing = m.kind.is_thief() && m.carried_loot.is_some();
            let assignment = m.raid_order(&self.towns);
            let assault = m.raiding && assignment.is_none() && !m.kind.is_thief() && objective.is_none();
            let order = assignment.or_else(|| story.and_then(|s| {
                s.tribute.pillage_goal(m.wave_id)
                    .or_else(|| s.khan.pillage_goal(m.wave_id))
                    .or_else(|| (m.kind == MonsterKind::StoneGolem).then(|| s.wild.goal(m.wave_id)).flatten())
            }).or_else(|| self.campaigns.raiders.iter().find(|r| r.band.wave == m.wave_id).map(|r| r.band.destination))
                .map(|p| (p, false, false)));
            let engage = !truce && !thief_fleeing && !order.is_some_and(|(_, leaving, busy)| leaving || busy);
            //当前锁定的目标可以是居民或战斗宠物，实体编号全局唯一。
            let locked = m.target_citizen.and_then(|id| {
                self.citizens.index_of(id).filter(|&i| residents[i].is_some()).map(EnemyTarget::Citizen)
                    .or_else(|| self.wild_critters.iter()
                        .position(|w| w.id == id && w.pet_combat.is_some_and(|p| p.hp > 0.0))
                        .map(EnemyTarget::Pet))
            });
            //起手期间只跟踪原目标，不能将已消失的机关替换为旁边的居民。
            if m.active_shot(ranged).is_some() {
                if engage && let Some(aim) = m.siege_aim
                    && let Some(site) = sites.iter().copied().chain(objective).chain(guardians.iter().map(|g| g.site))
                        .find(|s| s.target == aim)
                {
                    *objective_slot = Some(site);
                    return None;
                }
                if engage && let Some(t) = locked {
                    *target_slot = Some(t);
                    return None;
                }
                //目标已离场时空过余下的出手帧，撤退和停战才主动收弓。
                if engage { return None; }
                m.cancel_aim();
            }
            let sight = self.spatial.battle_sight[mi];
            if engage {
                let aggro = self.enemy_memory.get(&m.id).map(|memory| &memory.aggro).filter(|a| !a.is_empty());
                let grid = pos.floor();
                let region = self.topology.region_of(start);
                let locked = m.target_citizen.and_then(|id| self.citizens.index_of(id));
                let contact = if assault { wave_contacts.get(&m.wave_id).copied() } else { None };
                let mut best = f32::INFINITY;
                let mut defending = false;
                let mut pursuing_guardian = None;
                let mut consider = |unit: Option<EnemyTarget>, candidate: &awareness::Target, reach: f32| {
                    let awareness::Target { id, owner, pos: at, menace: base, .. } = *candidate;
                    let d2 = at.distance_squared(pos);
                    let is_locked = m.target_citizen == Some(id);
                    let distance = grid.distance_squared(candidate.grid);
                    let extra = aggro.and_then(|table| table.get(&id)).copied().unwrap_or_default();
                    //同队目击的袭击者可以绕路接应，实际出手仍须满足射程与视线。
                    let alerted = (extra > 0.0 || unit.is_some() && unit == contact.map(EnemyTarget::Citizen)) && distance <= 4.0 * sight * sight;
                    if !is_locked && !alerted && distance > sight * sight { return; }
                    //堆场小队只响应附近拦截，避免一出营就被远处的居民引走。
                    if !assault && order.is_some() && (!alerted && intercept.is_some_and(|limit| d2 > limit)
                        || m.kind.is_thief() && d2 > reach * reach) { return; }
                    //追兵只会被附近居民和增援截住。
                    if objective.is_some() && d2 > if is_locked { 18.0 * 18.0 } else { 12.0 * 12.0 } {
                        return;
                    }
                    //每个敌人独立累计威胁。四格内按同一距离评分，当前目标享有换人阈值。
                    let mut threat = base + extra;
                    if let Some((center, radius)) = zone {
                        let Some(cost) = Self::defense_penalty(center, radius, at, reach,
                            data.constants.healing.outside_penalty) else { return };
                        threat -= cost;
                    }
                    let threat = threat / distance.sqrt().max(4.0);
                    if threat <= 0.0 || !alerted && threat <= data.constants.battle.min_menace { return; }
                    let multiplier = if is_locked { npc_threshold } else { 1.0 };
                    let score = -threat * multiplier;
                    //定向袭击优先找本城居民，邻城增援也能近身拦截或嘲讽。
                    let local = m.target_town.is_none_or(|town| town == owner) || d2 <= reach * reach || extra > 0.0;
                    if (defending && !local) || (defending == local
                        && (score > best || (score == best && target_tie_rank(unit) < target_tie_rank(target)))) { return; }
                    let connected = region != 0 && region == candidate.region;
                    if !connected && (if ranged.is_some() { distance } else { d2 }) > reach * reach { return; }
                    //已经锁定的居民可以绕墙追击。新目标或隔断地形上的远程目标必须有直视通路。
                    if (!connected || !is_locked && !alerted) && !combat_sight(&self.terrain, pos, at) { return; }
                    best = score;
                    defending = local;
                    target = unit;
                    pursuing_guardian = unit.is_none().then_some(id);
                };
                //先评当前目标，再只为超过切换门槛的附近居民检测视线。
                let mut resident = |i: usize| {
                    if let Some(c) = &residents[i] { consider(Some(EnemyTarget::Citizen(i)), c, range); }
                };
                if let Some(i) = locked { resident(i); }
                if let Some(i) = contact && Some(i) != locked { resident(i); }
                if let Some(known) = aggro {
                    for id in known.keys() {
                        if let Some(i) = self.citizens.index_of(*id) && Some(i) != locked && Some(i) != contact { resident(i); }
                    }
                }
                self.spatial.citizens.query_radius(grid, sight, nearby);
                for &i in nearby.iter() {
                    if Some(i) != locked && Some(i) != contact && !aggro.is_some_and(|known| known.contains_key(&self.citizens[i].id)) { resident(i); }
                }
                for &(pi, ref pet) in &pets {
                    let radius = if ranged.is_some() { 0.0 } else { self.wild_critters[pi].body_radius(&self.resources) };
                    consider(Some(EnemyTarget::Pet(pi)), pet, range + radius);
                }
                if !guardians.is_empty() && !m.kind.is_tentacle() && !m.defending() {
                    let reach_for = |radius| if ranged.is_some() { range } else { range - 0.5 + radius };
                    for g in &guardians {
                        consider(None, &target_info(g.id, g.site.owner, g.site.pos, g.menace), reach_for(g.radius));
                    }
                    if let Some(g) = guardians.iter().find(|g| Some(g.id) == pursuing_guardian) {
                        let site = g.site;
                        let reach = reach_for(g.radius);
                        if m.target_citizen != Some(g.id) {
                            m.target_citizen = Some(g.id);
                            m.path.clear();
                            m.repath_timer = 0.0;
                        }
                        let can_attack = ranged::AttackArea { range: reach, ..area }.can_attack(&self.terrain, pos, site.pos);
                        if can_attack {
                            *objective_slot = Some(site);
                            m.path.clear();
                            m.repath_timer = 0.0;
                        } else if m.repath_timer <= dt {
                            return Some(pursuit::Route { mi, start, goal: None, breach: false, zone,
                                castle: Some((site.pos, reach)), patrol: false });
                        }
                        return None;
                    }
                }
            }
            if engage && !m.kind.is_tentacle() && !m.defending() {
                let citizen = target.map(|t| match t {
                    EnemyTarget::Citizen(i) => self.citizens[i].pos,
                    EnemyTarget::Pet(i) => Vec3::from_array(self.wild_critters[i].pos),
                });
                let siege = m.nearby_objective(&self.terrain, &sites, breaker, citizen, objective, area);
                if let Some(site) = siege {
                    *objective_slot = Some(site);
                    m.target_citizen = None;
                    m.path.clear();
                    m.repath_timer = 0.0;
                    return None;
                }
            }
            *target_slot = target;
            let target_id = target.map(|t| match t {
                EnemyTarget::Citizen(i) => self.citizens[i].id,
                EnemyTarget::Pet(i) => self.wild_critters[i].id,
            });
            let redirected = target_id != m.target_citizen;
            if redirected {
                m.repath_timer = 0.0;
                m.target_citizen = target_id;
            }
            if m.kind == MonsterKind::TitanGary || m.kind.is_tentacle() || m.repath_timer > dt { return None; }
            //梯顶和台阶中途换目标时，先走完脚下这一步，再从实际落脚格寻路。
            if resume_step(&self.terrain, pos, &mut m.path) {
                if redirected { m.path.truncate(1); }
                return None;
            }
            if redirected { m.path.clear(); }
            let mut goal_opt: Option<IVec3> = None;
            let mut patrol = false;
            if let Some((goal, _, busy)) = order && target.is_none() {
                if busy { m.path.clear(); return None; }
                if start == goal { m.path.clear(); return None; }
                goal_opt = Some(goal);
            } else if thief_fleeing {
                let retreat = retreat_camp(m, pos).map_or(home, |c| c.2);
                if pos.distance_squared(retreat) > 4.0 {
                    goal_opt = Some(standing_cell(retreat));
                }
            } else if stealing && m.kind.is_thief()
                && !truce && zone.is_none() && order.is_none()
                && !m.camp_id.is_some_and(|id| m.target_story(&self.towns).is_some_and(|s| s.tribute.camp == Some(id)))
                && target.is_none_or(|t| match t {
                    EnemyTarget::Citizen(i) => self.citizens[i].pos.distance_squared(pos) > 25.0,
                    EnemyTarget::Pet(i) => Vec3::from_array(self.wild_critters[i].pos).distance_squared(pos) > 25.0,
                })
                && let Some(idx) = self.spatial.loose_items.nearest(pos, |i| {
                    let it = &self.dropped_items[i];
                    (it.camp_loot.is_none() && it.reserved_by.is_none() && theft_owners.as_ref().is_none_or(|owners|
                        m.target_town.is_none_or(|owner| owners[i] == Some(owner)))).then(|| it.pos.distance_squared(pos))
                })
            {
                goal_opt = Some(standing_cell(self.dropped_items[idx].pos));
            } else if let Some(t) = target {
                let (tpos, pet_radius) = match t {
                    EnemyTarget::Citizen(i) => (self.citizens[i].pos, 0.0),
                    EnemyTarget::Pet(i) => (Vec3::from_array(self.wild_critters[i].pos),
                        if ranged.is_none() { self.wild_critters[i].body_radius(&self.resources) } else { 0.0 }),
                };
                //近战打龙时允许从身体外缘起手，同时太贴近龙身要退回外圈，别钻模型。
                let mut target_area = area;
                target_area.range += pet_radius;
                let too_close = pet_radius > 0.0 && pos.distance_squared(tpos) < (pet_radius * 0.7) * (pet_radius * 0.7);
                if target_area.can_attack(&self.terrain, pos, tpos) && !too_close { return None; }
                goal_opt = Some(if pet_radius > 0.0 {
                    approach_pet_cell(&self.terrain, start, tpos, pet_radius, target_area.range)
                } else {
                    standing_cell(tpos)
                });
            } else if let Some(site) = objective {
                goal_opt = Some(standing_cell(site.pos));
            } else if zone.is_some() {
                if pos.distance_squared(home) > 36.0 {
                    goal_opt = Some(standing_cell(home));
                } else if m.path.is_empty() && m.patrol_timer <= 0.0 {
                    //巡逻点有效时，等轮到这名守卫寻路再启动下次巡逻的计时器。
                    let ang = ((self.tick_count / 40 + u64::from(m.id * 7)) % 12) as f32 * (std::f32::consts::TAU / 12.0);
                    let r = 4.0 + (m.id % 3) as f32;
                    let px = (home.x + ang.cos() * r).floor() as i32;
                    let pz = (home.z + ang.sin() * r).floor() as i32;
                    if let Some(sy) = self.terrain.surface_y(px, pz) {
                        let pcell = IVec3::new(px, sy + 1, pz);
                        if self.terrain.is_walkable(pcell.x, pcell.y, pcell.z) {
                            goal_opt = Some(pcell);
                            patrol = true;
                        }
                    }
                    if !patrol { m.patrol_timer = 4.5 + (m.id % 5) as f32 * 0.7; }
                }
            } else if !truce {
                //尚未看见居民时，定向袭击继续向目标城镇进军，自由袭击才选择最近的营地。
                let raid_dest = if let Some(owner) = m.target_town {
                    camp_centers.iter().find(|(id, _)| *id == owner).map(|&(_, p)| p)
                } else {
                    camp_centers.iter().map(|&(_, p)| p)
                        .min_by(|a, b| a.distance_squared(pos).total_cmp(&b.distance_squared(pos)))
                };
                if m.raiding && let Some(center) = raid_dest && pos.distance_squared(center) <= sight * sight {
                    //进入城镇后继续接近本城可达的居民，实际选敌和出手仍要通过视线检查。
                    let region = self.topology.region_of(start);
                    goal_opt = residents.iter().flatten().filter(|c| m.target_town.is_none_or(|town| town == c.owner)
                        && c.region != 0 && c.region == region && center.distance_squared(c.pos) <= sight * sight)
                        .min_by_key(|c| (pos.distance_squared(c.pos).to_bits(), c.id))
                        .map(|c| standing_cell(c.pos));
                }
                if goal_opt.is_none() && let Some(raid_dest) = raid_dest && pos.distance_squared(raid_dest) > 16.0 {
                    //主旗本身有碰撞，袭击者前往旗下可达的相邻格。
                    let banner = standing_cell(raid_dest);
                    goal_opt = crate::scheduler::adjacent_preferred_cells(&self.terrain, banner).into_iter()
                        .filter(|&p| !self.terrain.hostile_blocked(p) && self.topology.are_connected(start, p))
                        .min_by_key(|&p| (p - start).length_squared());
                }
            }
            let breach = breaker && engage && objective.is_none() && !sites.is_empty();
            let castle = objective.map(|site| (site.pos, range));
            let stranded = m.path.is_empty() && pursuit::on_support(&self.terrain, start);
            if goal_opt.is_none() && !breach && castle.is_none() && !stranded { return None; }
            if goal_opt.is_some() && m.path.back() == goal_opt.as_ref() {
                m.schedule_repath();
                return None;
            }
            let goal = goal_opt.filter(|&g| self.topology.are_connected(start, g));
            if goal.is_some() || breach || castle.is_some() || stranded || ((ranged.is_some() || zone.is_some()) && target.is_some()) {
                Some(pursuit::Route { mi, start, goal, breach, zone, castle, patrol })
            } else {
                m.schedule_repath();
                m.path.clear();
                None
            }
        }).flatten_iter().collect();
        drop(targeting);
        let requested = routes.len();
        //追猎与远程站位只需要目标当前位置，居民和宠物都在这里换算成坐标。
        let target_positions: Vec<Option<Vec3>> = hostile_targets.iter().map(|t| t.map(|t| match t {
            EnemyTarget::Citizen(i) => self.citizens[i].pos,
            EnemyTarget::Pet(i) => Vec3::from_array(self.wild_critters[i].pos),
        })).collect();
        pursuit::take_batch(&mut routes, &mut self.spatial.hostile_route_cursor, &target_positions);
        sh_assets::profile::count("sim.world_gameplay.enemy_s_unit_way", routes.len());
        sh_assets::profile::count("sim.world_gameplay.enemy_s_rearrangement_unit", requested - routes.len());
        let hostile_paths = pursuit::solve(self, &routes, &target_positions);
        for (route, path_opt) in routes.into_iter().zip(hostile_paths) {
            let m = &mut self.hostiles[route.mi];
            m.schedule_repath();
            if route.patrol { m.patrol_timer = 4.5 + (m.id % 5) as f32 * 0.7; }
            if let Some(pts) = path_opt {
                m.path = pts.into();
                if m.path.front() == Some(&route.start) { m.path.pop_front(); }
            } else {
                m.path.clear();
                if pursuit::on_support(&self.terrain, route.start) {
                    m.land_after_construction(&self.terrain, route.start);
                }
            }
        }

        let mut thief_pickups: Vec<(usize, [f32; 3])> = Vec::new();
        let mut thief_deposits = Vec::new();
        let mut heals_due = Vec::new();
        let retaliate_until = self.sim_time + data.constants.battle.retaliation_seconds;
        for (mi, m) in self.hostiles.iter_mut().enumerate() {
            if m.hp <= 0.0 {
                continue;
            }
            m.advance_climate(dt);
            if m.goblin_neutral(&self.towns) {
                m.anim_time += dt;
                m.moving = false;
                continue;
            }
            let sand_damage = if m.buffs.sand_pulse_due(dt) { 0.025 * m.max_hp } else { 0.0 };
            let bleeding = m.bleed_damage(dt);
            m.buffs.tick(dt, &self.resources);
            m.hp -= sand_damage + bleeding;
            if m.hp <= 0.0 { continue; }
            m.advance_gear_pulse(&self.resources, self.tick_count);
            let speed = m.tuning(data).map_or(0.0, |def| def.speed);
            let speed = m.buffs.weakened_speed(speed, &data.jobs);
            let movement = self.mod_state.battle.vigor(m.id, &self.resources, true);
            if movement == 0.0 {
                m.moving = false;
                m.anim_time += dt;
                continue;
            }
            let move_spd = speed * crate::animal_work::SPEED_UNIT * m.buffs.move_speed_mult(&self.resources) * movement
                * m.climate_modifiers().map_or(1.0, |e| e.speed)
                * m.dev_custom.speed_mult.unwrap_or(1.0) * m.ailments.slow_multiplier(self.tick_count);
            m.attack_cd = (m.attack_cd - dt * m.dev_custom.attack_speed.unwrap_or(1.0)).max(0.0);
            let previous = m.attack_anim_timer;
            m.attack_anim_timer = (previous - dt).max(0.0);
            //生效帧只交出一次目标，动画末段仍占用施法者。
            if m.casting_heal() && let Some(id) = m.healing_target
                && let Some(spell) = m.tuning(data).and_then(|def| def.moves.healing(m.id))
                && m.attack_anim_timer <= spell.clip.end - spell.active
            {
                m.healing_target = None;
                heals_due.push((mi, id));
            }
            let ranged = m.ranged(data);
            if let Some(weapon) = ranged && let Some(shot) = m.active_shot(ranged)
                && let Some((target, at, owner)) = objectives[mi].map(|o| (CombatTarget::Siege(o.target), o.pos, o.owner))
                    .or_else(|| hostile_targets[mi].map(|t| match t {
                        EnemyTarget::Citizen(ci) => {
                            let c = &self.citizens[ci];
                            (CombatTarget::Citizen(c.id), c.pos, c.owner)
                        }
                        EnemyTarget::Pet(pi) => {
                            let w = &self.wild_critters[pi];
                            (CombatTarget::Pet(w.id), Vec3::from_array(w.pos), 0u8)
                        }
                    }))
                && let Some(launched_at) = m.release_at(shot, previous, at, self.sim_time, dt)
            {
                projectiles.push(enemy_shots::launch(m, target, at, weapon.flight, shot.pierce,
                    &mut self.next_entity_id, &mut self.events, launched_at));
                self.towns[owner as usize].combat.engage(m.id);
                if let CombatTarget::Citizen(_) = target
                    && let Some(EnemyTarget::Citizen(ci)) = hostile_targets[mi] {
                    self.citizens[ci].melee.assaulted(m.id, retaliate_until);
                }
            }
            let finished_aim = m.attack_anim_timer <= 0.0 && m.siege_aim.is_some();
            if m.attack_anim_timer <= 0.0 {
                //只有攻击收势会触发公共恢复，受击、治疗和防御结束时不延长冷却。
                if previous > 0.0 && m.kind != MonsterKind::TitanGary && !m.kind.is_tentacle()
                    && m.melee_pose.is_none_or(|(pose, _)| !pose.is_defense()
                        && !matches!(pose, AnimState::ClericCast | AnimState::CombatHit)) {
                    m.attack_cd = m.attack_cd.max(recovery);
                }
                m.melee_pose = None;
                m.melee_sound = None;
                m.siege_aim = None;
            }
            m.repath_timer = (m.repath_timer - dt).max(0.0);
            m.patrol_timer = (m.patrol_timer - dt).max(0.0);
            m.anim_time += dt;
            m.moving = false;
            if let Some(state) = m.panic {
                if state.destination.is_some() {
                    m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd, dt);
                }
                continue;
            }
            //人形怪物完成原地动作后再追击，避免收势阶段滑步或切换到其他攻击。
            if finished_aim || m.kind.is_tentacle() || m.kind == MonsterKind::TitanGary || m.melee_pose.is_some() { continue; }
            let mpos = Vec3::from_array(m.pos);

            //营地停火期间仅巡逻。带货和撤退中的队员按本队路线移动，不再顺手取货。
            let order = m.raid_order(&self.towns);
            if order.is_some_and(|(_, _, busy)| busy) { continue; }
            if m.camp_id.is_some_and(|id| truce_camps.contains(&id))
                || order.is_some_and(|(_, leaving, _)| leaving || m.carried_loot.is_some()) {
                m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd, dt);
                continue;
            }

            //设施和守护目标共用正式攻击动作，出手前被防御打断时不结算伤害。
            if let Some(site) = objectives[mi] {
                m.yaw = (site.pos.x - mpos.x).atan2(site.pos.z - mpos.z);
                if m.attack_cd <= 0.0 {
                    if let Some(weapon) = ranged {
                        m.swing_count = m.swing_count.wrapping_add(1);
                        m.siege_aim = Some(site.target);
                        m.aim(weapon);
                    } else {
                        let Some(strike) = m.start_enemy_melee(data, &mut self.enemy_memory, &mut self.rng_state,
                            CombatTarget::Siege(site.target)) else { continue };
                        self.towns[site.owner as usize].combat.engage(m.id);
                        self.melee_strikes.push(strike);
                    }
                    self.events.push(SimEvent::Combat(crate::CombatEffect::MonsterAttack { from: mpos, to: site.pos, kind: m.kind }));
                }
                continue;
            }
            //窃贼携赃逃回敌方营地，结算时复核同一批窃贼共用的空位。
            if m.kind.is_thief() && m.carried_loot.is_some() {
                let camp = retreat_camp(m, mpos);
                let retreat = camp.map_or_else(|| Vec3::from_array(m.spawn_pos), |c| c.2);
                if mpos.distance_squared(retreat) <= 12.25 {
                    m.path.clear();
                    //没有可以接收实物的营地时留在携带者手上，途中被击败仍能取回原件。
                    if let Some((camp_id, _, _)) = camp { thief_deposits.push((camp_id, mi)); }
                } else {
                    m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd * 1.15, dt);
                }
                continue;
            }

            // 窃贼靠近未锁物资时顺手盗取并转入携赃潜逃状态
            if m.kind.is_thief() && m.carried_loot.is_none() && (m.raiding || m.camp_id.is_none())
                && order.is_none() && !m.camp_id.is_some_and(|id| m.target_story(&self.towns).is_some_and(|s| s.tribute.camp == Some(id))) && self.tick_count % 10 == 0 {
                thief_pickups.push((mi, m.pos));
            }

            //途中出现门或屏障时重新寻路。
            if m.path.front().is_some_and(|cell| self.terrain.hostile_blocked(*cell)) {
                m.path.clear();
                m.repath_timer = 0.0;
            }
            if m.healing_target.is_some() {
                m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd, dt);
                continue;
            }
            let Some(target_unit) = hostile_targets[mi] else {
                //守卫巡逻回营与突袭队推进城镇共用路径步进。
                if !m.path.is_empty() {
                    m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd, dt);
                }
                continue;
            };
            //居民与战斗宠物共用追击、面向与出手流程。
            let (cpos, target_owner, target_id) = match target_unit {
                EnemyTarget::Citizen(ci) => {
                    let c = &self.citizens[ci];
                    if c.is_incapacitated() { continue; }
                    (c.pos, c.owner, Some(c.id))
                }
                EnemyTarget::Pet(pi) => {
                    let w = &self.wild_critters[pi];
                    let Some(p) = w.pet_combat.filter(|p| p.hp > 0.0) else { continue };
                    (Vec3::from_array(w.pos), p.owner, Some(w.id))
                }
            };

            {
                let range = m.range(data);
                let mut area = ranged::AttackArea::enemy(ranged, range, guard_zone(m, &self.towns));
                let pet_radius = if let EnemyTarget::Pet(pi) = target_unit && ranged.is_none() {
                    self.wild_critters[pi].body_radius(&self.resources)
                } else { 0.0 };
                area.range += pet_radius;
                let too_close = pet_radius > 0.0 && mpos.distance_squared(cpos) < (pet_radius * 0.7) * (pet_radius * 0.7);
                let pursuing = !area.can_attack(&self.terrain, mpos, cpos) || too_close;
                if pursuing {
                    let following = !m.path.is_empty();
                    m.moving = step_along_voxel_path(&self.terrain, &mut m.pos, &mut m.yaw, &mut m.path, move_spd, dt);
                    if following && m.path.is_empty() { m.repath_timer = 0.0; }
                    if !m.moving || (!too_close && !area.after_pursuit(&self.terrain, m.pos.into(), cpos, m.path.is_empty(), melee_margin)) {
                        continue;
                    }
                    if too_close { continue; }
                }
                let mpos = Vec3::from_array(m.pos);
                let diff = cpos - mpos;
                if diff.x * diff.x + diff.z * diff.z > 0.0001 { m.yaw = diff.x.atan2(diff.z); }
                if !pursuing && ranged.is_some() && m.attack_cd > 0.0 && m.attack_anim_timer <= 0.0
                    && m.tuning(data).is_some_and(|def| def.moves.can_kite)
                    && self.topology.are_connected(standing_cell(mpos), standing_cell(cpos))
                    && let Some((next, yaw)) = area.retreat(&self.terrain, mpos, cpos, move_spd * dt, kite_margin, true)
                {
                    m.pos = next.to_array();
                    m.yaw = yaw;
                    m.moving = true;
                    m.path.clear();
                    m.repath_timer = 0.0;
                } else if m.attack_cd <= 0.0 {
                    m.path.clear();
                    m.repath_timer = 0.0;
                    m.moving = false;
                    if let Some(weapon) = ranged {
                        m.swing_count = m.swing_count.wrapping_add(1);
                        m.aim(weapon);
                    } else {
                        let Some(id) = target_id else { continue };
                        let combat_target = match target_unit {
                            EnemyTarget::Citizen(_) => CombatTarget::Citizen(id),
                            EnemyTarget::Pet(_) => CombatTarget::Pet(id),
                        };
                        let Some(strike) = m.start_enemy_melee(data, &mut self.enemy_memory, &mut self.rng_state,
                            combat_target) else { continue };
                        self.towns[target_owner as usize].combat.engage(m.id);
                        if let EnemyTarget::Citizen(ci) = target_unit {
                            self.citizens[ci].melee.assaulted(m.id, retaliate_until);
                        }
                        self.melee_strikes.push(strike);
                    }
                    self.events.push(SimEvent::Combat(crate::CombatEffect::MonsterAttack { from: mpos, to: cpos, kind: m.kind }));
                }
            }
        }
        self.finish_enemy_heals(&heals_due);
        pursuit::steal(self, thief_pickups, &mut nearby);
        for (camp_id, mi) in thief_deposits {
            if let Some(ci) = self.enemy_camps.iter().position(|c| c.id == camp_id && c.can_receive_loot()) {
                let item = self.hostiles[mi].carried_loot.take().unwrap();
                self.store_raid_item(ci, item);
            }
        }
        //双方行动结束后，旧箭、机关弹药与本步新箭共用目标位置和接触次序。
        let mut defeated_at = crate::nav::FastIdMap::default();
        projectiles.append(&mut self.projectiles);
        self.advance_projectiles(&mut projectiles, dt, &truce_camps, &mut defeated_at);
        self.projectiles = projectiles;
        //灼烧直接改变生命，不走武器击杀的经验和参战通知。
        let arrows = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.battle_requires_career_schedule").constants.archery.arrows;
        for m in &mut self.hostiles {
            if m.hp > 0.0 && !m.goblin_neutral(&self.towns)
                && let Some(left) = m.buffs.finish_arrows(&mut m.hp, arrows)
            {
                defeated_at.insert(m.id, self.sim_time - left);
            }
        }
        //按阵亡清理前的原下标传递本轮所有飞行命中的仇恨。
        self.share_combat_threats();
        if !self.spatial.enemy_hits.is_empty() {
            self.index_active_hostiles(&truce_camps);
            self.share_enemy_threats(&mut nearby);
        }

        self.update_town_combat(dt, &mut nearby);
        self.resolve_fallen_hostiles(&defeated_at);
    }

    //清理阵亡怪物，结算战利品、窃贼携赃返还与参战士兵的经验。
    pub(crate) fn resolve_fallen_hostiles(&mut self, defeated_at: &crate::nav::FastIdMap<f32>) {
        let mut dead_rewards = Vec::new();
        let waiting_for_death = self.campaigns.titan.death_at.is_some_and(|t| self.sim_time < t);
        //近战和飞行命中都保留模型到画面播到接触帧，不复制寻路队列。
        for m in self.hostiles.extract_if(.., |m| {
            m.hp <= 0.0 && !(m.kind == MonsterKind::TitanGary && waiting_for_death)
        }) {
            let at = defeated_at.get(&m.id).copied().unwrap_or(self.sim_time);
            dead_rewards.push((
                Vec3::from_array(m.pos), m.kind, m.target_town, m.kind.is_boss(),
                m.carried_loot, m.id, m.defeated_by, m.wave_id, at, m.template.clone(), m.stats.reward,
                if m.dev_custom.drops_custom { m.dev_custom.drops.clone() } else { Vec::new() },
            ));
            self.flight_removals.hostiles.push((m, at));
        }
        let combat_data = self.resources.vanilla.clone().expect_text("sim.world_gameplay.booty_needs_monster_template");
        for (pos, mk, town, is_boss, stolen_drop, id, attacker, wave, at, override_key, reward, dev_drops) in dead_rewards {
            let memory = self.enemy_memory.remove(&id);
            let tuning = override_key.as_deref().or_else(|| mk.tuning_key());
            if self.campaigns.titan.owner.is_some() {
                match mk {
                    MonsterKind::CorruptBeetle => self.damage_titan(2.0),
                    MonsterKind::CorruptHearthling => self.damage_titan(4.0),
                    MonsterKind::CorruptWolf => self.damage_titan(5.0),
                    MonsterKind::CorruptZilla => self.damage_titan(8.0),
                    _ => {}
                }
            }
            //场外泰坦由风暴事件结算，不生成普通首领的落地战利品。
            if mk == MonsterKind::TitanGary {
                if let Some(owner) = self.campaigns.titan.owner {
                    self.town_mut(owner).story.bosses_defeated += 1;
                }
                self.events.push(SimEvent::Combat(crate::CombatEffect::Defeat { pos, actor: Some(id) }));
                continue;
            }
            if let Some(item) = stolen_drop {
                crate::scheduler::drop_carried_for(self, pos.floor().as_ivec3(), item, town);
            }
            //战役进度归遭遇城镇，实物、金币和击杀奖励优先归击杀者。被盗货物已归还原主。
            let credit = attacker.and_then(|source| self.combat_credit(source));
            let raid = self.raid_loot_owner(wave);
            let killer = credit.map(|c| c.0);
            let owner = raid.or(town).or(killer).unwrap_or_else(|| self.territory_at(pos));
            let pet_owner = attacker.and_then(|id| self.reward_companion(id));
            let loot_owner = pet_owner.or(killer).unwrap_or(owner);
            let def = tuning.map(|key| &combat_data.monsters_gm.monsters[key]);
            if !self.drop_army_loot(wave, mk, pos, owner, loot_owner) {
                let khan = self.resolve_khan_casualty(owner, id, pos);
                if raid.is_none() && !khan {
                    self.grant_event_drops(loot_owner, Trigger::EnemyDefeated, pos, None);
                }
                //原版掉落表始终按概率随机抽取；创造栏手动添加的掉落物作为额外必掉，叠加在随机掉落之上。
                if let Some(table) = def.and_then(|d| d.loot_drops.as_ref()) {
                    let (items, gold) = self.drop_loot_table(loot_owner, pos.floor().as_ivec3(), table);
                    if items > 0 || gold > 0 {
                        self.ledger.mark_dirty();
                        self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    }
                }
                if !dev_drops.is_empty() {
                    self.drop_dev_drops(loot_owner, pos.floor().as_ivec3(), &dev_drops);
                }
            }
            if mk == MonsterKind::StoneGolem { self.split_wild_golem(owner, wave, pos); }
            if let (Some(credit), Some(source)) = (credit, attacker) {
                if let Some(i) = self.citizens.index_of(source) {
                    self.record_victory(i, tuning.unwrap_or("titans"));
                }
                self.reward_combat_participants(credit, pos, reward, def.is_some_and(|d| d.menace > 0.0), memory.as_ref(), source);
            }
            if is_boss {
                self.town_mut(owner).story.bosses_defeated += 1;
            }
            //剧情触手播放完死亡动作才爆散，期间已经不能再被锁定。
            if mk.is_tentacle() && self.campaigns.titan.tentacles.iter().any(|t| t.unit == id) { continue; }
            let effect = crate::CombatEffect::Defeat { pos, actor: Some(id) };
            self.events.push(SimEvent::FlightImpact { at, effect });
        }
    }

    //自动寻找据点与邪根时同时检查居民自己的视距和遮挡，避免隔墙索敌或中途离开接应地点。
    fn find_nearest_siege_target(
        &self,
        search_center: Vec3,
        aggro_radius: f32,
        citizen: &Citizen,
        defending: bool,
    ) -> Option<(CombatTarget, Vec3)> {
        let citizen_pos = citizen.pos;
        let within = |point| in_order_area(search_center, aggro_radius, defending, point, 0.0);
        let mut best: Option<(f32, CombatTarget, Vec3)> = None;
        for root in &self.campaigns.titan.roots {
            if root.hp <= 0.0 { continue; }
            let Some(node) = self.harvest_node(root.id) else { continue };
            let d2 = node.pos.distance_squared(citizen_pos);
            if within(node.pos) && best.is_none_or(|(d, ..)| d2 < d)
                && self.sees_opponent(citizen, node.pos) {
                best = Some((d2, CombatTarget::Root(root.id), node.pos));
            }
        }
        for camp in &self.enemy_camps {
            if camp.peaceful_truce {
                continue;
            }
            let base = Vec3::from_array(camp.center);
            let layout = camp.has_layout().then(|| self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.camp_needs_battle_data"));
            let extent = layout.map_or(10.0, |data| camp.layout_radius(data) * std::f32::consts::SQRT_2);
            if !in_order_area(search_center, aggro_radius, defending, base, extent) { continue; }
            for (pi, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 || layout.is_some_and(|data| camp.is_decoration(data, pi)) {
                    continue;
                }
                let ppos = self.camp_contact(camp, pi, citizen_pos);
                if !within(self.camp_contact(camp, pi, search_center)) { continue; }
                let d2 = ppos.distance_squared(citizen_pos);
                if best.is_none_or(|(bd, ..)| d2 < bd) && self.sees_opponent(citizen, ppos) {
                    best = Some((d2, CombatTarget::Camp { id: camp.id, part: pi }, ppos));
                }
            }
        }
        best.map(|(_, target, ppos)| (target, ppos))
    }

    //重复使用指定的兵种顺序填满队伍。
    pub(crate) fn spawn_town_squad(&mut self, target_town: Option<u8>, center: [f32; 3], squad: &[MonsterKind], count: usize) -> u32 {
        self.spawn_formation(target_town, center, (0..count).map(|i| (squad[i % squad.len()], None)))
    }

    //普通队伍和指定装备的剧情队伍共用落位顺序。
    pub(crate) fn spawn_formation(&mut self, target_town: Option<u8>, center: [f32; 3],
        members: impl ExactSizeIterator<Item = (MonsterKind, Option<String>)>) -> u32 {
        self.wave_counter += 1;
        let worth = self.town(target_town.unwrap_or(0)).scores.net_worth();
        let count = members.len();
        for (i, (kind, template)) in members.enumerate() {
            let pos = self.squad_position(center, i, count);
            let monster = self.raid_member(target_town, kind, pos, worth, template, i);
            self.hostiles.push(monster);
        }
        self.wave_counter
    }

    //在集结点左右交错排布，越出可走范围时留在集结点。
    pub(crate) fn squad_position(&self, center: [f32; 3], i: usize, count: usize) -> [f32; 3] {
        self.formation_ground(center, (i as f32 - count as f32 * 0.5) * 2.0, (i % 2) as f32 * 2.2).unwrap_or(center)
    }

    //已经选好位置的队伍无需重新排阵。
    pub(crate) fn raid_member(&mut self, target_town: Option<u8>, kind: MonsterKind, pos: [f32; 3],
        score: u32, template: Option<String>, i: usize) -> HostileUnit {
        HostileUnit {
            raiding: true, wave_id: self.wave_counter, target_town, anim_time: i as f32 * 0.3,
            ..self.make_hostile(kind, pos, score, template)
        }
    }

    //推进动物、商队、城镇发展和剧情事件。
    fn step_ecology_and_traders(&mut self, dt: f32, sim_hours: f32) {
        let _timing = sh_assets::profile::subsystem("sim.world_gameplay.ecology_business_people", concat!(module_path!(), "::step_ecology_and_traders"));
        self.reveal_wildlife(dt);
        //先推进猎场的观察和进食，再处理仍在场的动物移动。
        self.step_trapping(sim_hours);
        self.step_pet_needs(sim_hours);
        self.avoid_wildlife_threats();
        let mut handlers: Option<HashMap<u32, u32>> = None;
        let mut critter_repath_reqs: Vec<(usize, IVec3, Vec<IVec3>)> = Vec::new();
        let mut departing = Vec::new();
        for wi in 0..self.wild_critters.len() {
            if matches!(self.wild_critters[wi].kind, CritterKind::Aquatic { .. }) {
                if !self.swim_aquatic(wi, dt, sim_hours) { departing.push((wi, None)); }
                continue;
            }
            if let Some(d) = self.wild_critters[wi].mod_critter(&self.resources) && d.aquatic {
                self.swim_modded(wi, dt, d.speed);
                continue;
            }
            if let Some(beast) = self.wild_critters[wi].summon {
                if !self.advance_summon(wi, beast, dt) { departing.push((wi, None)); }
                continue;
            }
            if self.wild_critters[wi].pet_combat.is_some() {
                if !self.advance_pet_combat(wi, dt) { departing.push((wi, None)); }
                continue;
            }
            let w = &mut self.wild_critters[wi];
            if w.kind == CritterKind::Jacko { continue; }
            w.anim_time += dt;
            if w.hunt.is_some() && !w.available_to_hunt() { w.hunt = None; }
            if let Some(state) = &mut w.hunt {
                let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_career_schedule").constants.archery.arrows;
                if let Some(left) = state.buffs.finish_arrows(&mut state.hp, rules) {
                    departing.push((wi, Some((state.burn_owner, self.sim_time - left))));
                    continue;
                }
            }
            if w.lure.is_some() {
                let speed = w.wild_move_speed(&self.resources);
                w.moving = !w.path.is_empty() && step_along_voxel_path(
                    &self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
                continue;
            }
            if w.kind == CritterKind::Koda { continue; }
            let was_egg = w.is_egg(&self.resources);
            let before = w.growth_left;
            w.growth_left = (before - sim_hours).max(0.0);
            if let CritterKind::OstrichEgg(owner) = w.kind && w.growth_left == 0.0 {
                let family = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.incubation_requires_ostrich_definition").animal_products.ostrich_family;
                w.kind = CritterKind::TownOstrich(owner);
                w.growth_left = Self::animal_interval(&mut self.rng_state, family.mature, 1.0);
            }
            //放归期间暂停羊毛再生，幼畜仍照常长大。
            let clipped = w.wool_left > 0.0 && !w.pasture_visit.is_some_and(|v| v.released);
            if clipped { w.wool_left = (w.wool_left - sim_hours).max(0.0); }
            if was_egg && w.is_egg(&self.resources) { continue; }
            let evolved = was_egg || (before > 0.0 && w.growth_left == 0.0);
            if evolved { w.anim_time = 0.0; }
            if evolved || (clipped && w.wool_left == 0.0) {
                self.events.push(SimEvent::AnimalRenewed { pos: Vec3::from_array(w.pos) });
            }
            let p = Vec3::from_array(w.pos);
            if w.pet_of.is_some() {
                let speed = w.pet_move_speed(&self.resources);
                w.moving = !w.path.is_empty()
                    && step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
                continue;
            }
            if let Some(handler) = w.handler {
                //没有待认领的野生动物时，无需逐个查看居民的工作。
                let handlers = handlers.get_or_insert_with(|| self.citizens.iter().filter_map(|c| {
                    if let CitizenTask::AnimalWork(work) = c.task { work.animal().map(|id| (c.id, id)) } else { None }
                }).collect());
                if handlers.get(&handler) == Some(&w.id) {
                    //吹哨前停在原地，认领后由家畜的跟随逻辑接管。
                    w.moving = false;
                    continue;
                }
                w.handler = None;
                w.path.clear();
            }
            if let Some(visit) = w.poultry {
                if visit.advance(w, &self.terrain, &self.resources, self.tick_count, dt) {
                    departing.push((wi, None));
                }
                continue;
            }
            //放生计时结束后，动物走完当前路线且没有牧羊人接手才离场。
            if w.path.is_empty() && w.release_at().is_some_and(|at| self.sim_time >= at) {
                departing.push((wi, None));
                continue;
            }
            if !w.path.is_empty() {
                let speed = w.wild_move_speed(&self.resources);
                w.moving = step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
                if w.path.is_empty() { w.escaping = false; }
            } else {
                w.moving = false;
                w.idle_timer -= dt;
                if w.idle_timer <= 0.0 {
                    let id = w.id;
                    w.idle_timer = 2.6 + ((id % 4) as f32);
                    //城镇共享视野外的普通猎物暂缓闲逛。逃离、受击、孵化和引诱已按原时钟处理。
                    if w.hunt.is_none() && !self.wildlife_in_view(&self.wild_critters[wi]) {
                        sh_assets::profile::count("sim.world_gameplay.wildlife_break", 1);
                        continue;
                    }
                    let start = IVec3::new(p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
                    let mut goals = Vec::with_capacity(5);
                    for attempt in 0..5 {
                        let ang = (id as f32) * 1.7 + self.sim_time * 0.43 + (attempt as f32) * 1.3;
                        let dist = 5.0 + ((id + attempt) % 6) as f32;
                        let gx = (p.x + ang.cos() * dist)
                            .clamp(16.0, (self.terrain.size_x() - 16) as f32) as i32;
                        let gz = (p.z + ang.sin() * dist)
                            .clamp(16.0, (self.terrain.size_z() - 16) as f32) as i32;
                        if let Some(gy) = self.terrain.surface_y(gx, gz)
                            && gy > self.terrain.water_level
                            && (gy + 1 - start.y).abs() <= 3
                            && self.terrain.is_walkable(gx, gy + 1, gz)
                        {
                            let g = IVec3::new(gx, gy + 1, gz);
                            if self.topology.are_connected(start, g) {
                                goals.push(g);
                            }
                        }
                    }
                    if !goals.is_empty() {
                        critter_repath_reqs.push((wi, start, goals));
                    }
                }
            }
        }
        if !critter_repath_reqs.is_empty() {
            let critter_paths: Vec<(usize, IVec3, Option<Vec<IVec3>>)> = critter_repath_reqs
                .par_iter()
                .map(|(wi, start, goals)| {
                    let mut found = None;
                    for &g in goals {
                        if let Some(pts) = find_path(&self.terrain, *start, g) {
                            found = Some(pts);
                            break;
                        }
                    }
                    (*wi, *start, found)
                })
                .collect();
            for (wi, start, path_opt) in critter_paths {
                if let Some(mut pts) = path_opt {
                    if pts.first() == Some(&start) {
                        pts.remove(0);
                    }
                    if let Some(&last) = pts.last() {
                        let w = &mut self.wild_critters[wi];
                        w.wander_target = [last.x as f32 + 0.5, last.y as f32, last.z as f32 + 0.5];
                        w.path = pts.into();
                        w.moving = true;
                    }
                }
            }
        }

        //寻路结果引用本轮下标，全部回填后再按下标倒序移除离场和灼烧倒下的动物。
        for (wi, owner) in departing.into_iter().rev() {
            if let Some((town, at)) = owner {
                let w = self.wild_critters.swap_remove(wi);
                self.finish_hunt(w, town, at);
            } else if self.wild_critters[wi].summon.is_some() || self.wild_critters[wi].release_at().is_some()
                || matches!(self.wild_critters[wi].kind, CritterKind::Aquatic { .. })
                || self.wild_critters[wi].pet_combat.is_some() {
                self.wild_critters.swap_remove(wi);
            } else {
                self.depart_poyo(wi);
            }
        }
        self.step_herds(dt, sim_hours);

        //摊位由玩家手动呼叫，冷却完成只恢复按钮。
        for f in &mut self.furniture {
            if f.built && f.stall_cooldown_hours > 0.0 {
                f.stall_cooldown_hours = (f.stall_cooldown_hours - sim_hours).max(0.0);
            }
        }
        self.step_trader_visits(sim_hours);
        self.step_caravans(sim_hours);
    }

    //新围栏在指定畜种后才计算容量并安排引种。
    pub fn create_pasture_rect(&mut self, owner: u8, a: IVec2, b: IVec2) -> Option<u32> {
        let center = self.animal_zone_center(a, b, false)?;
        let id = self.alloc_entity_id();
        self.pasture_zones.push(PastureZone {
            id,
            owner,
            center,
            min_xz: a.min(b).to_array(),
            max_xz: a.max(b).to_array(),
            animal_kind: None,
            max_animals: 0,
            breeding: None,
            stray_timer: self.resources.herding.stray_check_hours,
            feed_piles: Vec::new(),
        });
        Some(id)
    }

    //所有晋升命令都必须通过本城已选择的路线核验。
    pub(crate) fn upgrade_city(&mut self, owner: u8) -> Result<u8, String> {
        let next_tier = self.city_tier(owner) + 1;
        if next_tier > 3 {
            return Err(lang::tr("sim.world_gameplay.towns_have_reached_level_iii").into());
        }
        let qid = self.campaigns.active_quests.iter().find_map(|q| match q.objective {
            crate::quests::QuestObjective::TownUpgradeTrial { target_tier, .. }
                if q.owner == owner && target_tier == next_tier => Some(q.id),
            _ => None,
        }).ok_or_else(|| lang::tr("sim.world_gameplay.please_choose_promotion_route_first").to_string())?;
        if !self.complete_active_quest(owner, qid) {
            return Err(lang::tr("sim.world_gameplay.current_municipal_promotion_test_conditions").into());
        }
        Ok(next_tier)
    }

    //随机勒索收取金币，常规酋长剧情按实物清单收取。
    pub fn extortion_cost(&self, b: &BulletinItem) -> Option<u32> {
        if b.kind != BulletinKind::Quest || b.ref_id != Some(101) { return None; }
        Some(self.resources.vanilla.as_ref()?.tribute.extortion_gold)
    }

    //触发哥布林勒索、学者赠礼或商队委托。
    pub(crate) fn trigger_gm_encounter(&mut self, owner: u8) {
        let roll = self.next_rand_u32() % 3;
        match roll {
            0 => {
                let Some(data) = self.resources.vanilla.as_ref() else { return };
                let price = data.tribute.extortion_gold;
                let portrait = data.tribute.letters["shakedown"].bulletin.portrait.trim_start_matches('/').to_owned();
                self.push_bulletin_for(owner,
                    BulletinKind::Quest,
                    "i18n(sim.world_gameplay.blackmail_letter_chief_goblin)".to_string(),
                    lang::message("sim.world_gameplay.sheik_goblin_sent_messenger_strong", &[format_args!("{price}")]),
                    Some(101),
                    vec![lang::message("sim.world_gameplay.hand_over_gold", &[format_args!("{price}")]), "i18n(sim.world_gameplay.refuse_prepare_battle)".into()],
                );
                self.bulletins[0].portrait_path = Some(portrait);
                self.bulletins[0].speaker_name = Some(MonsterKind::GoblinChieftain.localized_label());
            }
            1 => {
                self.push_bulletin_for(owner,
                    BulletinKind::Quest,
                    "i18n(sim.world_gameplay.gift_amber_stone)".to_string(),
                    "i18n(sim.world_gameplay.passing_amber_rabbit_scholar_admires)".to_string(),
                    Some(102),
                    vec!["i18n(sim.world_gameplay.take_six_fine_irons)".into(), "i18n(sim.world_gameplay.take_gold_coins)".into()],
                );
            }
            _ => {
                self.push_bulletin_for(owner,
                    BulletinKind::Quest,
                    "i18n(sim.world_gameplay.emergency_support_request_border_guard)".to_string(),
                    "i18n(sim.world_gameplay.pack_wolves_seen_adjacent_mall)".to_string(),
                    Some(103),
                    vec!["i18n(sim.world_gameplay.funding_gold_coins)".into(), "i18n(sim.world_gameplay.i_d_like_say)".into()],
                );
            }
        }
    }

    //按收件人和来信编号处理任务与交易答复。
    pub fn resolve_bulletin(&mut self, sender: crate::PlayerId, bulletin_id: u32, choice_idx: u8) {
        let Some(idx) = self.bulletins.iter().position(|b| b.id == bulletin_id) else {
            return;
        };
        let b = self.bulletins[idx].clone();
        if !b.visible_for(sender) || usize::from(choice_idx) >= b.choices.len() { return; }
        if b.expires_at.is_some_and(|deadline| self.sim_time >= deadline) {
            self.bulletins.remove(idx);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            return;
        }
        let cost = self.extortion_cost(&b);
        if b.ref_id == Some(101) && b.kind == BulletinKind::Quest && choice_idx == 0
            && cost.is_none_or(|price| self.player_gold(sender) < price) {
            return;
        }
        self.bulletins[idx].shown_to.insert(sender);
        if b.forest_letter.is_some() {
            let current = self.bulletins.remove(idx);
            self.answer_forest(sender, current, choice_idx);
            return;
        }
        if self.town(sender).story.tribute.bulletin == Some(bulletin_id) {
            self.reply_tribute(sender, bulletin_id, choice_idx);
            return;
        }
        if self.is_scout_letter(sender, bulletin_id) {
            self.reply_scout_letter(sender, bulletin_id, choice_idx);
            return;
        }
        if let Some(event) = b.ref_id && self.town(sender).story.tribute.aftermath_bulletin(event) == Some(bulletin_id) {
            self.reply_chief_page(sender, bulletin_id, event);
            return;
        }
        if b.kind == BulletinKind::TradeOffer {
            if let Some(tid) = b.ref_id {
                self.respond_player_trade(sender, tid, choice_idx == 0);
            } else {
                self.reply_return_trade(sender, bulletin_id, choice_idx);
            }
            return;
        }
        self.bulletins[idx].resolved = true;
        if b.town_letter.is_some() {
            self.reply_town_letter(sender, &b, choice_idx);
            return;
        }
        if b.kind == BulletinKind::Reembark {
            self.reply_reembark(sender);
            return;
        }
        if self.reply_glory_wave(sender, bulletin_id, choice_idx) { return; }
        if self.reply_festival(sender, bulletin_id, choice_idx) { return; }
        if let Some(node) = self.town_mut(sender).story.gm.choose(bulletin_id, choice_idx) {
            crate::gm::GmGraphRunner::step(self, Some((sender, bulletin_id, &node)));
            return;
        }

        if let Some(eid) = b.ref_id {
            if self.resolve_campaign_choice(sender, eid, choice_idx) {
                self.keep_quest_bulletin(bulletin_id);
                return;
            }
            //条件不足时保持公告可操作，允许玩家稍后提交。
            if !matches!(eid, 101..=103) {
                //失败反馈会在队列开头插入新公告，按编号恢复原有选择。
                if let Some(original) = self.bulletins.iter_mut().find(|b| b.id == bulletin_id) {
                    original.resolved = false;
                    original.shown_to.remove(sender);
                }
                return;
            }
        }
        match (b.ref_id, choice_idx) {
            (Some(101), 0) => {
                let Some(price) = cost else { return };
                self.set_player_gold(sender, self.player_gold(sender) - price);
                self.events.push(SimEvent::QuestCompleted {
                    owner: sender, quest_id: 0,
                    pos: self.player_camp(sender),
                    is_epic: false,
                });
            }
            (Some(101), 1) => {
                self.summon_ambient_raid(sender);
                self.events.push(SimEvent::QuestAccepted {
                    owner: sender, quest_id: 0,
                    pos: self.player_camp(sender),
                });
            }
            (Some(102), 0) => {
                self.give_town_gifts(sender, &[("stonehearth:refined:iron_ingot".into(), 6, crate::storage::ItemQuality::Normal)], 0);
                self.events.push(SimEvent::QuestCompleted {
                    owner: sender, quest_id: 0,
                    pos: self.player_camp(sender),
                    is_epic: false,
                });
            }
            (Some(102), _) => {
                self.set_player_gold(sender, self.player_gold(sender) + 150);
                self.events.push(SimEvent::QuestCompleted {
                    owner: sender, quest_id: 0,
                    pos: self.player_camp(sender),
                    is_epic: false,
                });
            }
            (Some(103), 0) if self.player_gold(sender) >= 80 => {
                self.set_player_gold(sender, self.player_gold(sender) - 80);
                for job in [JobId::Footman, JobId::Archer] {
                    self.drop_promotion_tools(sender, job, 1, Default::default());
                }
                self.events.push(SimEvent::QuestCompleted {
                    owner: sender, quest_id: 0,
                    pos: self.player_camp(sender),
                    is_epic: false,
                });
            }
            _ => {}
        }
    }

    //从安装点唤醒魔像，保留具体物品编号、模型与分工。
    pub(crate) fn awaken_golem(&mut self, owner: u8, item: crate::DeployedGolem,
        spec: sh_assets::vanilla::items::GolemSpec, cell: IVec3, yaw: f32) {
        let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let id = self.alloc_entity_id();
        let role = self.resources.get(item.kind).display_name.clone();
        let mut c = self.new_citizen(crate::entity::CitizenStart {
            id, owner, name: format!("{role} {id}"),
            role, race: CitizenRace::Construct, outfit_style: OutfitStyle::ArmorSteel,
            gender: CitizenGender::Male, appearance_id: spec.job as usize,
            job: JobId::Worker, job_level: 1, history: self.initial_job_levels(JobId::Worker, 1),
            attributes: Default::default(), stats: [3, 6, 5],
            traits: Vec::new(), extra_traits: Vec::new(),
            gear: Default::default(), golem: Some(item),
            home_cell: cell, pos,
            yaw, animation: (AnimState::Idle, 0.0),
            idle_timer: 0.2, happiness: 85.0,
            preferences: crate::survival::ItemPreferences::default(),
        });
        c.food_energy = self.resources.meal_rules().maximum;
        c.sleepiness = 0.0;
        c.social_satisfaction = f32::from(self.resources.social_rules().human.maximum);
        self.citizens.push(c);
        self.refresh_player_summaries();
    }
}

//站立坐标水平取整，跨台阶时按最近的脚底高度选层。
pub(crate) fn standing_cell(pos: Vec3) -> IVec3 {
    IVec3::new(pos.x.floor() as i32, pos.y.round() as i32, pos.z.floor() as i32)
}

//跨阶中途换目标时，水平格与脚底高度可能分属两端。保留有效的下一步，旧路已清空时只走回相邻落脚点。
pub(crate) fn resume_step(terrain: &crate::VoxelWorld, pos: Vec3, path: &mut VecDeque<IVec3>) -> bool {
    let cell = standing_cell(pos);
    let open = |p: IVec3| terrain.is_walkable(p.x, p.y, p.z);
    let walkable = open(cell);
    if walkable && (pos.y - cell.y as f32).abs() <= 0.001 { return false; }
    if path.front().is_some_and(|&next| open(next)) { return true; }
    path.clear();
    if walkable {
        path.push_back(cell);
        return true;
    }

    //台面内向上一格，梯顶外向下一格。不能越过实心楼板。
    let solid = terrain.is_solid_support(cell.x, cell.y, cell.z);
    let stand = if solid { cell + IVec3::Y } else { cell - IVec3::Y };
    if open(stand) && (solid || !terrain.is_blocked(cell.x, cell.y, cell.z)) {
        path.push_back(stand);
        return true;
    }
    //家具挡住原站位时沿地面退出，不跨墙或悬空寻找远处的格子。
    if solid || !terrain.is_solid_support(cell.x, cell.y - 1, cell.z) { return false; }
    let distance = |p: IVec3| pos.distance_squared(p.as_vec3() + Vec3::new(0.5, 0.0, 0.5));
    let exit = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z].into_iter()
        .map(|dir| cell + dir).filter(|&p| open(p))
        .min_by(|&a, &b| distance(a).total_cmp(&distance(b)));
    if let Some(next) = exit { path.push_back(next); }
    !path.is_empty()
}

//驻防按地图标注的方形范围判断。大营地先用外接半径筛选，再逐件核对。
pub(crate) fn in_order_area(center: Vec3, radius: f32, defending: bool, pos: Vec3, extent: f32) -> bool {
    if defending {
        GameWorld::outside_defense_sq(center, radius, pos) <= extent * extent
    } else {
        pos.distance_squared(center) <= (radius + extent).powi(2)
    }
}

//起手和接触都按双方的脚点检查距离和遮挡。
pub(crate) fn melee_reaches(terrain: &crate::voxel_world::VoxelWorld, from: Vec3, to: Vec3, reach: f32) -> bool {
    from.distance_squared(to) <= reach * reach && combat_sight(terrain, from, to)
}

//墙体和楼板会阻挡近战及远程攻击。
pub(crate) fn combat_sight(terrain: &crate::voxel_world::VoxelWorld, from: Vec3, to: Vec3) -> bool {
    terrain.has_line_of_sight(from + Vec3::Y * 1.4, to + Vec3::Y * 1.0)
}

//沿路径前进，地形发生变化时清空已失效的路线。
pub(crate) fn step_along_voxel_path(
    terrain: &crate::voxel_world::VoxelWorld,
    pos: &mut [f32; 3],
    yaw: &mut f32,
    path: &mut VecDeque<IVec3>,
    speed: f32,
    dt: f32,
) -> bool {
    let mut remaining = speed * dt;
    let mut cur = Vec3::from_array(*pos);
    let initial = cur;
    while remaining > 0.0 && let Some(&cell) = path.front() {
        if !terrain.is_walkable(cell.x, cell.y, cell.z) { path.clear(); break; }
        let goal = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let dir = goal - cur;
        let distance = dir.length();
        if distance <= 0.001 { path.pop_front(); continue; }
        if dir.x * dir.x + dir.z * dir.z > 0.0001 { *yaw = dir.x.atan2(dir.z); }
        if remaining < distance {
            cur += dir * (remaining / distance);
            break;
        }
        cur = goal;
        path.pop_front();
        remaining -= distance;
    }
    *pos = cur.to_array();
    cur != initial
}
