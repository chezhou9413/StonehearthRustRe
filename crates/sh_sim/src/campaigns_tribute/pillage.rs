use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::i18n::resolve_text;
use sh_assets::vanilla::goblin_tribute::{Army, Invasion, Rank};

use super::{GameWorld, MonsterKind, Rules, SIM_SECONDS_PER_HOUR, Tribute};
use crate::{BulletinKind, HostileUnit};

//部队只记录实际生成的波次，避免脚本和其他战役的同类角色触发终幕。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Warband {
    pub wave: u32,
    pub(crate) owner: u8,
    pub(crate) destination: IVec3,
    retry_at: Option<f32>,
    sighted: bool,
}

//战役中的同名角色与一般野外怪物共用寻路和战斗系统。
fn kind(rank: Rank) -> MonsterKind {
    match rank {
        Rank::Ogo => MonsterKind::OgoSkullbonker,
        Rank::Mountain => MonsterKind::Mountain,
        Rank::Champion => MonsterKind::GoblinChieftain,
        Rank::Guard => MonsterKind::GoblinGuard,
        Rank::Marauder => MonsterKind::GoblinMarauder,
        Rank::Wolf => MonsterKind::GoblinWolf,
    }
}

impl Tribute {
    //没有发生近身接触时，整队向当前的掠夺地点前进。
    pub(crate) fn pillage_goal(&self, wave: u32) -> Option<IVec3> {
        let state = &self.invasion;
        state.main.iter().chain(&state.revenge).find(|b| b.wave == wave).map(|b| b.destination)
    }

    //风铃谈判期间全体哥布林停战，接受礼物后的分批离场仅保护主力。
    pub(crate) fn goblin_neutral(&self, h: &HostileUnit) -> bool {
        let state = &self.invasion;
        if !state.departing.is_empty() && state.main.as_ref().is_some_and(|a| a.wave == h.wave_id) { return true; }
        state.parley && matches!(h.kind, MonsterKind::OgoSkullbonker | MonsterKind::Mountain
            | MonsterKind::GoblinChieftain | MonsterKind::GoblinGuard | MonsterKind::GoblinRaider
            | MonsterKind::GoblinMarauder | MonsterKind::GoblinThief | MonsterKind::GoblinNinjaThief
            | MonsterKind::GoblinWolfTrainer | MonsterKind::GoblinWolf | MonsterKind::GoblinWorker
            | MonsterKind::GoblinBannerman | MonsterKind::GoblinWarMammoth)
    }
}

impl GameWorld {
    //以受袭城镇为中心，在指定距离内寻找队伍可达的集结点或行军目标。
    pub(crate) fn pillage_site(&mut self, owner: u8, [near, far]: [i32; 2], regions: &[u32]) -> Option<IVec3> {
        let home = Vec3::from_array(self.players.iter().find(|p| p.player_id == owner)?.camp_center).floor().as_ivec3();
        self.placement_cells(home, 0, far).find_map(|cell| {
            let r2 = (cell - home).length_squared();
            if r2 < near * near || r2 > far * far { return None; }
            let (p, region) = self.encounter_ground(cell.x, cell.z)?;
            let cell = Vec3::from_array(p).floor().as_ivec3();
            (regions.contains(&region) && !self.is_plot_blocked_by_obstacle(cell)).then_some(cell)
        })
    }

    //每组在任务指定的偏移附近散开，不同组不能占用同一格。
    pub(super) fn send_army(&mut self, army: &Army, rules: &Invasion) -> Option<Warband> {
        self.topology.ensure_fresh(&mut self.terrain);
        let regions: Vec<_> = self.citizens.iter().filter(|c| c.owner == 0 && !c.is_incapacitated())
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|&r| r != 0).collect();
        if regions.is_empty() { return None; }
        let origin = self.pillage_site(0, army.distance, &regions)?;
        let region = self.topology.region_of(origin);
        let destination = self.pillage_site(0, army.pillage, &[region])?;
        let mut cells = Vec::new();
        let mut squad = Vec::new();
        for group in &army.groups {
            let [x, z] = group.offset;
            let center = origin + IVec3::new(x, 0, z);
            let count = self.loot_count(group.counts) as usize;
            let limit = squad.len() + count;
            for p in self.placement_cells(center, 0, group.radius) {
                if squad.len() == limit { break; }
                let Some((pos, area)) = self.encounter_ground(p.x, p.z) else { continue };
                if area != region || cells.contains(&pos)
                    || self.is_plot_blocked_by_obstacle(Vec3::from_array(pos).floor().as_ivec3()) { continue; }
                cells.push(pos);
                squad.push(kind(group.rank));
            }
            if squad.len() != limit { return None; }
        }
        let center = origin.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let wave = self.spawn_town_squad(Some(0), center.to_array(), &squad, squad.len());
        for (m, pos) in self.hostiles.iter_mut().filter(|m| m.wave_id == wave).zip(cells) {
            m.pos = pos;
            m.spawn_pos = pos;
            m.yaw = (self.camp_center.x - pos[0]).atan2(self.camp_center.z - pos[2]);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(Warband::new(0, wave, destination, self.sim_time, rules))
    }

    //阵亡使用所属波次的完整掉落表，首领的旗帜与装备分组独立抽取。
    pub(crate) fn drop_army_loot(&mut self, wave: u32, unit: MonsterKind, pos: Vec3, owner: u8) -> bool {
        let state = &self.campaigns.tribute.invasion;
        let main = state.main.as_ref().is_some_and(|b| b.wave == wave);
        if !main && !state.revenge.as_ref().is_some_and(|b| b.wave == wave) { return false; }
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.tribute.aftermath.invasion;
        let army = if main { &rules.main } else { &rules.revenge };
        let Some(group) = army.groups.iter().find(|g| kind(g.rank) == unit) else { return false; };
        self.drop_campaign_loot(owner, &group.loot, pos);
        if main && unit == MonsterKind::OgoSkullbonker {
            self.post_scout_letter(super::scout_letters::Story::Dying, pos.to_array(), None);
            self.win_expedition(rules);
        }
        true
    }

    //外衣在读包时已解析，渲染与战斗都按同一支队伍和成员类别查找。
    pub fn expedition_outfit(&self, unit: &HostileUnit) -> Option<&str> {
        if let Some(outfit) = self.khan_outfit(unit) { return Some(outfit); }
        let state = &self.campaigns.tribute.invasion;
        let invasion = &self.resources.vanilla.as_ref()?.tribute.aftermath.invasion;
        let army = if state.main.as_ref().is_some_and(|b| b.wave == unit.wave_id) { &invasion.main }
            else if state.revenge.as_ref().is_some_and(|b| b.wave == unit.wave_id) { &invasion.revenge }
            else { return None; };
        army.groups.iter().find(|g| kind(g.rank) == unit.kind)?.outfit.as_deref()
    }

    //统一处理营地停火、风铃谈判和撤离中的单位。
    pub fn hostile_at_truce(&self, unit: &HostileUnit) -> bool {
        self.campaigns.tribute.goblin_neutral(unit)
            || unit.camp_id.is_some_and(|id| self.enemy_camps.iter().any(|c| c.id == id && c.peaceful_truce))
    }
    //原版销毁任务按游戏秒错开离场。阵亡者仍交给战斗结算，离场不发击杀奖励。
    pub(crate) fn depart_wave(&mut self, owner: u8, wave: u32, leaving: &mut Vec<(u32, f32)>, delay: [u32; 2]) -> bool {
        if leaving.is_empty() {
            let ids: Vec<_> = self.hostiles.iter().filter(|h| h.wave_id == wave).map(|h| h.id).collect();
            for id in ids {
                let seconds = self.loot_count(delay) as f32;
                leaving.push((id, self.sim_time + seconds * SIM_SECONDS_PER_HOUR / 3600.0));
            }
        }
        leaving.retain(|&(id, at)| {
            if self.sim_time < at { return true; }
            if let Some(i) = self.hostiles.iter().position(|h| h.id == id) {
                if self.hostiles[i].hp <= 0.0 { return true; }
                let h = self.hostiles.swap_remove(i);
                let pos = Vec3::from_array(h.pos);
                if let Some(item) = h.carried_loot {
                    crate::scheduler::drop_carried_for(self, pos.floor().as_ivec3(), item, Some(owner));
                }
                self.enemy_memory.remove(&id);
                self.campaigns.khan.units.remove(&id);
                self.events.push(crate::SimEvent::GoblinDeparted { pos });
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
            false
        });
        !leaving.is_empty()
    }
}

impl Warband {
    //战役和野外队伍共用原版首次受阻超时。
    pub(crate) fn new(owner: u8, wave: u32, destination: IVec3, now: f32, rules: &Invasion) -> Self {
        Self { owner, wave, destination, retry_at: Some(now + rules.retry_hours * SIM_SECONDS_PER_HOUR), sighted: false }
    }

    //手动召袭会直接显示出场位置，后续目击不再重复通知。
    pub(crate) fn reveal(&mut self) { self.sighted = true; }

    //保留远征军原来的归属城镇和波次。
    pub(crate) fn depart(&self, world: &mut GameWorld, leaving: &mut Vec<(u32, f32)>, delay: [u32; 2]) -> bool {
        world.depart_wave(self.owner, self.wave, leaving, delay)
    }

    //未被发现的队伍不提供地图追踪。
    pub(super) fn sighted(&self) -> bool { self.sighted }

    //每支队伍独立发出发现警报。到达后改选地点，首次受阻只扩一次搜索范围。
    pub(crate) fn step(&mut self, world: &mut GameWorld, pillage: Option<[i32; 2]>, sighting: &str, rules: &Rules, resuming: bool) -> bool {
        let mut lead = None;
        let mut seen = None;
        let mut arrived = false;
        for h in world.hostiles.iter().filter(|h| h.wave_id == self.wave && h.hp > 0.0) {
            let pos = Vec3::from_array(h.pos);
            let cell = pos.floor().as_ivec3();
            lead.get_or_insert(cell);
            arrived |= (cell - self.destination).length_squared() <= 1;
            if !self.sighted && seen.is_none() && world.raid_visible(self.owner, pos, rules) { seen = Some(h.pos); }
        }
        //守护猫等先于战斗结算行动，最后一名队员的掉落和遗言仍需查到所属队伍。
        let Some(cell) = lead else { return world.hostiles.iter().any(|h| h.wave_id == self.wave) };
        if let Some(pos) = seen {
            self.sighted = true;
            world.push_bulletin(BulletinKind::Alert, resolve_text(sighting), String::new(), None, Vec::new());
            world.bulletins[0].recipient = Some(self.owner);
            world.bulletins[0].focus_pos = Some(pos);
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        let Some(mut radius) = pillage else { return true };
        let invasion = &rules.aftermath.invasion;
        if resuming {
            self.retry_at = Some(world.sim_time + invasion.retry_hours * SIM_SECONDS_PER_HOUR);
        } else {
            if !arrived && !self.retry_at.is_some_and(|at| world.sim_time >= at) { return true; }
            if !arrived { radius[1] += invasion.extra_radius; }
            self.retry_at = None;
        }
        let region = world.topology.region_of(cell);
        if region != 0 && let Some(goal) = world.pillage_site(self.owner, radius, &[region]) {
            self.destination = goal;
            for h in world.hostiles.iter_mut().filter(|h| h.wave_id == self.wave && h.target_citizen.is_none()) {
                h.path.clear();
                h.repath_timer = 0.0;
            }
        }
        true
    }
}
