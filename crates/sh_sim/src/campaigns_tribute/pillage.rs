use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::i18n::resolve_text;
use sh_assets::vanilla::goblin_tribute::{Army, Invasion, Rank};

use super::{GameWorld, MonsterKind, Rules, SIM_SECONDS_PER_HOUR, Tribute};
use crate::HostileUnit;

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

impl HostileUnit {
    //同一战场上的队伍可能来自不同城镇的剧本，按最初的袭击目标读取军令和停战状态。
    pub(crate) fn target_story<'a>(&self, towns: &'a [crate::TownState]) -> Option<&'a crate::campaigns::TownCampaign> {
        self.target_town.map(|owner| towns[owner as usize].story.as_ref())
    }

    //谈判只影响这一支军队，别的城镇仍可继续进行各自的战役。
    pub(crate) fn goblin_neutral(&self, towns: &[crate::TownState]) -> bool {
        self.target_story(towns).is_some_and(|story| story.tribute.goblin_neutral(self))
    }

    //撤退、偷窃和交赃期间使用所属队伍的任务，避免被普通战斗派工覆盖。
    pub(crate) fn raid_order(&self, towns: &[crate::TownState]) -> Option<(IVec3, bool, bool)> {
        if let Some(goal) = self.retreat_goal { return Some((goal, true, false)); }
        self.target_story(towns)?.tribute.raid_order(self.id)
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
    //进攻目标围绕城镇中心选取，不能作为来袭者的出生点。
    pub(crate) fn pillage_site(&mut self, owner: u8, [near, far]: [i32; 2], regions: &[u32]) -> Option<IVec3> {
        let home = Vec3::from_array(self.players.iter().find(|p| p.player_id == owner)?.camp_center).floor().as_ivec3();
        self.placement_cells(home, 0, far).find_map(|cell| {
            let r2 = (cell - home).length_squared();
            if r2 < near * near || r2 > far * far { return None; }
            //营地铺上道路或地板后，掠夺目标也能落在连通的已建地面上。
            let (p, _) = self.camp_ground(cell.x, cell.z, home.y, |region| regions.contains(&region))?;
            let cell = Vec3::from_array(p).floor().as_ivec3();
            (!self.is_plot_blocked_by_obstacle(cell)).then_some(cell)
        })
    }

    //每组在任务指定的偏移附近散开，不同组不能占用同一格。
    pub(super) fn send_army(&mut self, owner: u8, army: &Army, rules: &Invasion) -> Option<Warband> {
        let spread = army.groups.iter().map(|g| g.offset[0].abs().max(g.offset[1].abs()) + g.radius).max()?;
        let origin = self.outside_town(owner, army.distance, spread, |world, p, _| {
            crate::traveler::departure::flat_ground(world, p)
        })?;
        let region = self.topology.region_of(origin);
        let destination = self.pillage_site(owner, army.pillage, &[region])?;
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
        let wave = self.spawn_town_squad(Some(owner), center.to_array(), &squad, squad.len());
        let home = self.player_camp(owner);
        for (m, pos) in self.hostiles.iter_mut().filter(|m| m.wave_id == wave).zip(cells) {
            m.pos = pos;
            m.spawn_pos = pos;
            m.yaw = (home.x - pos[0]).atan2(home.z - pos[2]);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(Warband::new(owner, wave, destination, self.sim_time, rules))
    }

    //从遇袭城镇查询波次和剧情，按击杀归属发放该波次的装备和旗帜。
    pub(crate) fn drop_army_loot(&mut self, wave: u32, unit: MonsterKind, pos: Vec3, owner: u8, loot_owner: u8) -> bool {
        let state = &self.towns[owner as usize].story.tribute.invasion;
        let main = state.main.as_ref().is_some_and(|b| b.wave == wave);
        if !main && !state.revenge.as_ref().is_some_and(|b| b.wave == wave) { return false; }
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.tribute.aftermath.invasion;
        let army = if main { &rules.main } else { &rules.revenge };
        let Some(group) = army.groups.iter().find(|g| kind(g.rank) == unit) else { return false; };
        self.drop_campaign_loot(loot_owner, &group.loot, pos);
        if main && unit == MonsterKind::OgoSkullbonker {
            self.post_scout_letter(owner, super::scout_letters::Story::Dying, pos.to_array(), None);
            self.win_expedition(owner, rules);
        }
        true
    }

    //外衣在读包时已解析，渲染与战斗都按同一支队伍和成员类别查找。
    pub fn expedition_outfit(&self, unit: &HostileUnit) -> Option<&str> {
        if let Some(look) = unit.target_story(&self.towns).and_then(|s| s.gm.wave_members.get(&unit.id)) {
            return look.outfit.as_deref();
        }
        if let Some(key) = unit.template.as_deref()
            && let Some(variants) = self.resources.vanilla.as_ref()?.monsters_gm.spawn_outfits.get(key) {
            return Some(&variants[unit.id as usize % variants.len()]);
        }
        if let Some(outfit) = self.khan_outfit(unit) { return Some(outfit); }
        let state = &unit.target_story(&self.towns)?.tribute.invasion;
        let invasion = &self.resources.vanilla.as_ref()?.tribute.aftermath.invasion;
        let army = if state.main.as_ref().is_some_and(|b| b.wave == unit.wave_id) { &invasion.main }
            else if state.revenge.as_ref().is_some_and(|b| b.wave == unit.wave_id) { &invasion.revenge }
            else { return None; };
        army.groups.iter().find(|g| kind(g.rank) == unit.kind)?.outfit.as_deref()
    }

    //统一处理营地停火、风铃谈判和撤离中的单位。
    pub fn hostile_at_truce(&self, unit: &HostileUnit) -> bool {
        unit.goblin_neutral(&self.towns)
            || unit.camp_id.is_some_and(|id| self.enemy_camps.iter().any(|c| c.id == id && c.peaceful_truce))
    }

    //计时结束先脱离战场。所有城镇共享视野，仍可见的队员沿原路撤回或就近找出口。
    pub(crate) fn awaiting_departure(&mut self, i: usize, owner: u8) -> bool {
        let h = &self.hostiles[i];
        if h.hp <= 0.0 || h.attack_anim_timer > 0.0 || h.target_citizen.is_some() || h.siege_aim.is_some() {
            return true;
        }
        let pos = Vec3::from_array(h.pos);
        let visible = if self.terrain_visibility.is_empty() { self.raid_visible(owner, pos) } else { self.hostile_in_view(h) };
        if !visible { return self.citizens.iter().any(|c| c.fighting_monster() == Some(h.id)); }
        if h.retreat_goal.is_some() && (!h.path.is_empty() || h.repath_timer > 0.0) { return true; }
        let cell = crate::world_gameplay::standing_cell(pos);
        let home = crate::world_gameplay::standing_cell(Vec3::from_array(h.spawn_pos));
        let goal = if h.retreat_goal.is_none() && home != cell && self.topology.are_connected(cell, home) {
            home
        } else {
            let data = self.resources.vanilla.clone().unwrap();
            self.raid_exit(owner, cell, &data.tribute)
        };
        let h = &mut self.hostiles[i];
        h.retreat_goal = Some(goal);
        h.path.clear();
        h.repath_timer = 0.0;
        if cell == goal { h.schedule_repath(); }
        true
    }

    //按游戏秒错开离场。阵亡者仍交给战斗结算，离场不发击杀奖励。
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
                if self.awaiting_departure(i, owner) { return true; }
                let h = self.hostiles.swap_remove(i);
                let pos = Vec3::from_array(h.pos);
                if let Some(item) = h.carried_loot {
                    crate::scheduler::drop_carried_for(self, pos.floor().as_ivec3(), item, Some(owner));
                }
                self.enemy_memory.remove(&id);
                self.towns[owner as usize].story.khan.units.remove(&id);
                self.events.push(crate::SimEvent::GoblinDeparted { pos });
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
            false
        });
        !leaving.is_empty()
    }
}

impl Warband {
    //战役和野外队伍共用首次受阻超时。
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
            if !self.sighted && seen.is_none() && world.raid_visible(self.owner, pos) { seen = Some(h.pos); }
        }
        //守护猫等先于战斗结算行动，最后一名队员的掉落和遗言仍需查到所属队伍。
        let Some(cell) = lead else { return world.hostiles.iter().any(|h| h.wave_id == self.wave) };
        if let Some(pos) = seen {
            self.sighted = true;
            world.announce_raid(self.owner, self.wave, None, resolve_text(sighting), String::new(), pos);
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
