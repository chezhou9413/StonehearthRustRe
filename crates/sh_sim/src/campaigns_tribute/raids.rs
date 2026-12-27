use sh_assets::i18n as lang;
use sh_assets::vanilla::{goblin_tribute::{Raid, Role}, raids::wild::{Kind, Sorties}};
use super::mission::Source;

use super::{CampRaider, GameWorld, GoblinWarStage, MonsterKind, Rules, Stage};
use crate::treasure::TreasureSource;

impl GameWorld {
    //拒交或撤回承诺时才生成讨伐入口，确认威胁和重复点击不会重复发任务。
    pub(super) fn end_truce(&mut self, owner: u8, id: u32) {
        let Some(camp) = self.enemy_camps.iter_mut().find(|c| c.id == id && c.peaceful_truce) else { return };
        camp.peaceful_truce = false;
        if self.is_blue_tribute(owner) { return; }
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.register_camp_quest(id, "goblin_act1", "i18n(sim.campaigns_tribute.fight_against_goblin_camp)".into(),
            "i18n(sim.campaigns_tribute.defeat_chief_take_back_stolen)".into(), speaker, portrait, None);
    }

    //第一队随玩家确认出发，后续各队按生成器的间隔与时段选取成员。
    pub(super) fn tribute_raid(&mut self, owner: u8, done: u8, rules: &Rules, waves: &mut Vec<CampRaider>) {
        let Some(camp) = self.enemy_camps.iter().find(|c| Some(c.id) == self.towns[owner as usize].story.tribute.camp) else {
            self.stop_tribute(owner);
            return;
        };
        if done > 0 && self.tick_count < self.town(owner).raid_rest_until {
            self.wait_tribute(owner, Stage::Raids(done), rules.check_hours);
            return;
        }
        let (id, center) = (camp.id, camp.center);
        let has_space = camp.free_stores().next().is_some();
        let available: Vec<_> = rules.raids.iter().enumerate().filter(|(_, r)| {
            (has_space || !r.mission.require_free_stockpile_space)
                && !r.denied_hours.is_some_and(|hours| self.calendar.in_encounter_hours(hours))
        }).collect();
        if available.is_empty() {
            self.wait_tribute(owner, Stage::Raids(done), rules.check_hours);
            return;
        }
        let (index, raid) = available[self.loot_count([0, available.len() as u32 - 1]) as usize];
        let run = self.towns[owner as usize].story.tribute.raid_runs[index] + 1;
        if !self.queue_raid_members(id, center, raid, run, waves) {
            self.wait_tribute(owner, Stage::Raids(done), rules.check_hours);
            return;
        }
        self.mark_raid(owner);
        self.towns[owner as usize].story.tribute.raid_runs[index] = run;
        self.new_raid_party(owner, id, Source::Chief(index, done + 1), rules.cleanup_hours);
        if done + 1 >= rules.raid_count {
            self.wait_tribute(owner, Stage::Leaving, rules.move_hours);
        } else {
            let [base, spread] = rules.raid_delay;
            let delay = base + self.next_rand_f32() * spread;
            self.wait_tribute(owner, Stage::Raids(done + 1), delay);
        }
    }

    //谈判期间停止派遣，回营时仍按出发营地存入赃物。
    pub(crate) fn send_wild_raid(&mut self, owner: u8, id: u32, kind: Kind, index: usize, rules: &Sorties, waves: &mut Vec<CampRaider>) {
        let Some(camp) = self.enemy_camps.iter().find(|c| c.id == id) else { return };
        if self.tick_count < self.town(owner).raid_rest_until { return; }
        let raid = &rules.missions[index].1;
        if self.towns[owner as usize].story.tribute.invasion.parley || camp.peaceful_truce || camp.alive_props() == 0
            || raid.mission.require_free_stockpile_space && camp.free_stores().next().is_none() { return; }
        if self.queue_raid_members(id, camp.center, raid, 1, waves) {
            self.mark_raid(owner);
            self.new_raid_party(owner, id, Source::Wild(kind, index), [rules.cleanup, 0.0]);
        }
    }

    //确定落脚格后再建队，同一帧从其他营地出发的成员不计入本队。
    fn queue_raid_members(&mut self, id: u32, center: [f32; 3], raid: &Raid, run: u8, waves: &mut Vec<CampRaider>) -> bool {
        let before = waves.len();
        for group in &raid.units {
            let kind = match group.role {
                Role::Thief => MonsterKind::GoblinThief,
                Role::Ninja => MonsterKind::GoblinNinjaThief,
                Role::Marauder => MonsterKind::GoblinBannerman,
                Role::Guard => MonsterKind::GoblinGuard,
                Role::Thug => MonsterKind::GoblinRaider,
                Role::Wolf => MonsterKind::GoblinWolf,
            };
            let multiplier = group.scale_cap.map_or(1, |cap| run.min(cap));
            let count = self.loot_count(group.counts.map(|n| u32::from(n) * u32::from(multiplier)));
            let [dx, dz] = group.offset;
            let origin = glam::IVec3::new(dx, 0, dz);
            //只有固定地点的队伍先用指定格，其他成员取同片地面上的相邻空格。
            let radius = group.radius.map_or(1, i32::from);
            let cells = self.placement_cells(origin, 1, radius);
            let mut placed = 0;
            for cell in group.radius.is_none().then_some(origin).into_iter().chain(cells) {
                if placed == count { break; }
                let Some(pos) = self.formation_ground(center, cell.x as f32, cell.z as f32) else { continue };
                if pos == center || waves.iter().any(|w| w.3 == Some(pos)) { continue; }
                waves.push((id, kind, center, Some(pos)));
                placed += 1;
            }
            if placed < count {
                log::warn!("{}", lang::trf("sim.campaigns_tribute.camps_s_without_connections_we", &[format_args!("{id}"),
                            format_args!("{kind:?}"),
                            format_args!("{placed}"),
                            format_args!("{count}")]));
            }
        }
        waves.len() > before
    }

    //撤营带走驻军、远征队和营地宝箱，不发剿灭奖励，也不推进至前锋狼群。
    pub(super) fn depart_tribute_camp(&mut self, owner: u8, id: u32, rules: &Rules) {
        self.close_tribute_letter(owner);
        self.enemy_camps.retain(|c| c.id != id);
        for h in self.hostiles.extract_if(.., |h| h.camp_id == Some(id)) {
            self.enemy_memory.remove(&h.id);
        }
        self.towns[owner as usize].story.tribute.parties.retain(|p| p.camp != id);
        self.close_camp_quest(id);
        if let Some(i) = self.furniture.iter().position(|f|
            matches!(f.treasure, Some(TreasureSource::Camp { id: source, .. }) if source == id)) {
            self.remove_furniture_raw(i);
        }
        self.prune_bulletins();
        self.towns[owner as usize].story.goblin_war = GoblinWarStage::NotStarted;
        self.towns[owner as usize].story.tribute.camp = None;
        self.wait_tribute(owner, Stage::NewCamp, rules.return_hours);
    }
}
