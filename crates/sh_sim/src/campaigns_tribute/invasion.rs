use sh_assets::i18n as lang;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::goblin_tribute::Invasion;

use super::{GameModeKind, GameWorld, GoblinWarStage, MonsterKind, Rules, SIM_SECONDS_PER_HOUR};
use super::{pillage::Warband, scout_letters::Story};
use crate::{ActiveQuest, HostileUnit, QuestObjective, QuestReward, SimEvent};

//出征、报复和战后回访分别计时，风铃只触发一次。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Expedition {
    pub(super) main_at: Option<f32>,
    pub(super) revenge_at: Option<f32>,
    pub(super) main: Option<Warband>,
    pub(super) revenge: Option<Warband>,
    pub(super) parley: bool,
    pub(super) departing: Vec<(u32, f32)>,
    honor_at: Option<f32>,
    listened: bool,
    herald_at: Option<f32>,
    victory: bool,
}

impl Expedition {
    //报复、来信和军队集结都保留剩余时间。
    pub(super) fn resume(&mut self, elapsed: f32) {
        for at in [&mut self.main_at, &mut self.revenge_at, &mut self.honor_at, &mut self.herald_at].into_iter().flatten() {
            *at += elapsed;
        }
    }

    //战役关闭后不再扫描场景或读取本场战役的资源。
    fn active(&self) -> bool {
        self.main_at.is_some() || self.revenge_at.is_some() || self.main.is_some() || self.revenge.is_some()
            || self.herald_at.is_some() || self.honor_at.is_some() || !self.departing.is_empty()
    }
}

impl GameWorld {
    //只定位这次远征中的角色，避免其他剧情生成的同类单位接管任务。
    fn army_member(&self, owner: u8, kind: MonsterKind) -> Option<&HostileUnit> {
        let wave = self.towns[owner as usize].story.tribute.invasion.main.as_ref()?.wave;
        self.hostiles.iter().find(|h| h.wave_id == wave && h.kind == kind && h.hp > 0.0)
    }

    //主力出发后建立可追踪目标。报复队不另建清剿任务。
    fn open_invasion_quest(&mut self, owner: u8) {
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.add_active_quest(ActiveQuest {
            owner,
            id: 0, tag: "goblin_act3_ogo".into(), title: "i18n(sim.campaigns_tribute.ogo_mountains)".into(),
            description: "i18n(sim.campaigns_tribute.beat_ogo_let_mountains_see)".into(),
            speaker_name: speaker.into(), portrait_path: portrait.into(),
            focus_pos: None, objective: QuestObjective::EndGoblinWar,
            reward: QuestReward { summary: "i18n(sim.campaigns_tribute.end_expedition_wait_eldne_s)".into(), ..Default::default() },
            can_abandon: false, bulletin_id: None,
        });
    }

    //首次行军和报复各有自己的选址失败延时。只在主力抵达地图后检查荣誉信物。
    fn begin_expedition(&mut self, owner: u8, revenge: bool, rules: &Invasion) {
        let army = if revenge { &rules.revenge } else { &rules.main };
        let Some(band) = self.send_army(owner, army, rules) else {
            let at = Some(self.sim_time + rules.search_delay * SIM_SECONDS_PER_HOUR);
            let state = &mut self.towns[owner as usize].story.tribute.invasion;
            if revenge { state.revenge_at = at; } else { state.main_at = at; }
            log::warn!("{}", lang::trf("sim.campaigns_tribute.goblin_expeditions_have_connected_ground", &[format_args!("{}", rules.search_delay)]));
            return;
        };
        let state = &mut self.towns[owner as usize].story.tribute.invasion;
        if revenge {
            state.revenge_at = None;
            state.revenge = Some(band);
        } else {
            state.main_at = None;
            state.main = Some(band);
            state.honor_at = Some(self.sim_time + rules.check_hours * SIM_SECONDS_PER_HOUR);
            self.towns[owner as usize].story.goblin_war = GoblinWarStage::OgoInvasionActive;
            self.open_invasion_quest(owner);
        }
    }

    //只处理已经建成的风铃，按山岳的视野半径和地形遮挡判定。
    fn listen_for_chimes(&mut self, owner: u8, rules: &Invasion) {
        let Some(mountain) = self.army_member(owner, MonsterKind::Mountain) else { return };
        let pos = Vec3::from_array(mountain.pos);
        if !self.furniture.iter().any(|f| f.owner == owner && f.built && f.uri == rules.chime
            && f.pos.distance_squared(pos) <= rules.sight.powi(2)
            && self.terrain.has_line_of_sight(pos + Vec3::Y * 2.0, f.pos + Vec3::Y * 2.0)) { return; }
        let beat = if self.army_member(owner, MonsterKind::OgoSkullbonker).is_some() { Story::Parley } else { Story::Mourning };
        let tribute = &mut self.towns[owner as usize].story.tribute;
        tribute.invasion.listened = true;
        tribute.invasion.parley = true;
        for h in self.hostiles.iter_mut().filter(|h| h.target_town == Some(owner) && tribute.goblin_neutral(h)) {
            h.target_citizen = None;
            h.siege_aim = None;
            h.path.clear();
            h.moving = false;
            h.attack_anim_timer = 0.0;
        }
        self.projectiles.retain(|p| !matches!(p.target, crate::combat::CombatTarget::Citizen(_) | crate::combat::CombatTarget::Siege(_)) || !self.hostiles.iter().any(|h| h.id == p.shooter_id && h.target_town == Some(owner) && tribute.goblin_neutral(h)));
        self.post_scout_letter(owner, beat, pos.to_array(), None);
    }

    //恢复敌对时，仍在执行任务的队伍立即重新选择地点。
    pub(super) fn resume_goblin_attack(&mut self, owner: u8) {
        self.towns[owner as usize].story.tribute.invasion.parley = false;
        let data = self.resources.vanilla.clone().unwrap();
        self.advance_armies(owner, &data.tribute, true);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //山岳的礼物只在确认收下时发放，报复队不在主力撤离名单内。
    pub(super) fn accept_mountain_gift(&mut self, owner: u8, rules: &Invasion) {
        let state = &self.towns[owner as usize].story.tribute.invasion;
        if !state.parley || state.victory { return; }
        let Some(wave) = state.main.as_ref().map(|b| b.wave) else { return };
        let (gifts, gold) = self.draw_town_gift(&rules.gifts, 0);
        self.give_town_gifts(owner, &gifts, gold);
        let leaving: Vec<_> = self.hostiles.iter().filter(|h| h.wave_id == wave).map(|h| (h.id, h.pos)).collect();
        for (id, pos) in leaving {
            let delay = self.loot_count(rules.departure_seconds) as f32 * SIM_SECONDS_PER_HOUR / 3600.0;
            self.towns[owner as usize].story.tribute.invasion.departing.push((id, self.sim_time + delay));
            self.events.push(SimEvent::ObjectDestroyed { pos: Vec3::from_array(pos) });
        }
        self.resume_goblin_attack(owner);
        self.win_expedition(owner, rules);
    }

    //击败奥戈和接受停战共用回访，幸存单位与未读遗言不影响完成条件。
    pub(super) fn win_expedition(&mut self, owner: u8, rules: &Invasion) {
        if self.towns[owner as usize].story.tribute.invasion.victory { return; }
        self.towns[owner as usize].story.tribute.invasion.victory = true;
        self.schedule_herald(owner, rules);
        if let Some(i) = self.campaigns.active_quests.iter().position(|q| q.owner == owner && matches!(q.objective, QuestObjective::EndGoblinWar)) {
            let quest = self.campaigns.active_quests.remove(i);
            self.events.push(SimEvent::QuestCompleted { owner, quest_id: quest.id, pos: self.player_camp(owner), is_epic: true });
            self.prune_bulletins();
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //回访按任务规定的间隔检查主城人口。
    fn schedule_herald(&mut self, owner: u8, rules: &Invasion) {
        let [base, extra] = rules.herald_hours;
        let delay = base + self.next_rand_f32() * extra;
        self.towns[owner as usize].story.tribute.invasion.herald_at = Some(self.sim_time + delay * SIM_SECONDS_PER_HOUR);
    }

    //埃尔德内告别后再交给后续兽人战役。
    pub(super) fn finish_goblin_war(&mut self, owner: u8) {
        self.towns[owner as usize].story.goblin_war = GoblinWarStage::Completed;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //露面和行军只做低频检查，礼物的随机离场时刻在模拟步执行。
    pub(crate) fn step_goblin_invasion(&mut self, owner: u8) {
        let state = &mut self.towns[owner as usize].story.tribute.invasion;
        if !state.active() || self.game_mode == GameModeKind::Peaceful { return; }
        let now = self.sim_time;
        if !state.departing.is_empty() {
            state.departing.retain(|&(id, at)| {
                if at > now { return true; }
                if let Some(i) = self.hostiles.iter().position(|h| h.id == id) {
                    self.hostiles.swap_remove(i);
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                }
                false
            });
        }
        if self.tick_count % 5 != 0 { return; }
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.tribute.aftermath.invasion;
        if state.main_at.is_some_and(|at| at <= now) { self.begin_expedition(owner, false, rules); }
        if self.towns[owner as usize].story.tribute.invasion.revenge_at.is_some_and(|at| at <= now) { self.begin_expedition(owner, true, rules); }
        if self.towns[owner as usize].story.tribute.invasion.honor_at.take_if(|at| *at <= now).is_some()
            && let Some(token) = self.furniture.iter().find(|f| f.built && f.owner == owner && f.uri == rules.trophy) {
            self.post_scout_letter(owner, Story::Revenge, token.pos.to_array(), None);
        }
        if self.towns[owner as usize].story.tribute.invasion.herald_at.take_if(|at| *at <= now).is_some() {
            if self.citizens.iter().filter(|c| c.owner == owner).count() >= rules.population {
                self.post_scout_letter(owner, Story::Congratulations, self.player_camp(owner).to_array(), None);
            } else { self.schedule_herald(owner, rules); }
        }
        if !self.towns[owner as usize].story.tribute.invasion.listened { self.listen_for_chimes(owner, rules); }
        if !self.towns[owner as usize].story.tribute.invasion.parley { self.advance_armies(owner, &data.tribute, false); }
    }

    //主力接受停战后只等离场，报复队继续自己的行军任务。
    fn advance_armies(&mut self, owner: u8, tribute: &Rules, resuming: bool) {
        let state = &mut self.towns[owner as usize].story.tribute.invasion;
        let rules = &tribute.aftermath.invasion;
        let withdrawing = !state.departing.is_empty();
        let mut bands = [state.main.take(), state.revenge.take()];
        for (band, army) in bands.iter_mut().zip([&rules.main, &rules.revenge]).skip(usize::from(withdrawing)) {
            if let Some(b) = band && !b.step(self, Some(army.pillage), &army.sighting, tribute, resuming) { *band = None; }
        }
        let state = &mut self.towns[owner as usize].story.tribute.invasion;
        [state.main, state.revenge] = bands;
    }

    //发现敌军后，任务面板只能定位仍在当前视野内的首领。
    pub fn expedition_focus(&self, owner: u8) -> Option<[f32; 3]> {
        let band = self.towns[owner as usize].story.tribute.invasion.main.as_ref()?;
        if !band.sighted() && !self.towns[owner as usize].story.tribute.invasion.listened { return None; }
        [MonsterKind::Mountain, MonsterKind::OgoSkullbonker].into_iter()
            .filter_map(|kind| self.army_member(owner, kind)).find(|h| self.hostile_in_view(h)).map(|h| h.pos)
    }

    //城镇面板区分停战、战斗和等待回访。
    pub fn expedition_status(&self, owner: u8) -> &'static str {
        let state = &self.towns[owner as usize].story.tribute.invasion;
        if state.parley { lang::tr("sim.campaigns_tribute.mountain_truce_waiting_answer") }
        else if state.victory { lang::tr("sim.campaigns_tribute.expedition_over_waiting_eldne_return") }
        else { lang::tr("sim.campaigns_tribute.ogo_s_army_under_pressure") }
    }

    //只在任务面板打开时汇总当前还在场的主力和风铃进度。
    pub fn expedition_progress(&self, owner: u8) -> String {
        let state = &self.towns[owner as usize].story.tribute.invasion;
        if state.victory { return lang::tr("sim.campaigns_tribute.ogo_s_expedition_over_waiting").into(); }
        if state.parley { return lang::tr("sim.campaigns_tribute.please_answer_mountain_notice_list").into(); }
        let Some(band) = &state.main else { return lang::tr("sim.campaigns_tribute.ogo_s_troops_gathering").into() };
        let count = self.hostiles.iter().filter(|h| h.wave_id == band.wave && h.hp > 0.0 && self.hostile_in_view(h)).count();
        let rules = &self.resources.vanilla.as_ref().unwrap().tribute.aftermath;
        let chime = &rules.invasion.chime;
        let status = if state.listened || self.army_member(owner, MonsterKind::Mountain).is_none() {
            lang::tr("sim.campaigns_tribute.we_t_negotiate_any_more")
        } else if self.furniture.iter().any(|f| f.owner == owner && f.built && &f.uri == chime) {
            lang::tr("sim.campaigns_tribute.wind_bells_set_mountains_stop")
        } else if self.installation_stock(owner, chime) > 0 {
            lang::tr("sim.campaigns_tribute.wind_bells_ready_place_them")
        } else if self.town(owner).unlocked_recipes.contains(&rules.recipe) {
            lang::tr("sim.campaigns_tribute.we_ve_learned_wind_bell")
        } else { lang::tr("sim.campaigns_tribute.i_haven_t_learned_wind") };
        lang::trf("sim.campaigns_tribute.s_visual_expedition", &[format_args!("{count}"), format_args!("{status}")])
    }
}
