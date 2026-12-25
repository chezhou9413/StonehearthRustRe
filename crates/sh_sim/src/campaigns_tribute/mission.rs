use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::{VanillaData, raids::wild::Kind};

use super::{GameWorld, MonsterKind, Rules, SIM_SECONDS_PER_HOUR, Tribute};
use crate::{HostileUnit, VoxelWorld};

//模拟端记录动作起点，客户端从同一时钟采样骨骼。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Action { Pickup, Putdown, Work }

impl Action {
    //片段已经包含所属效果的播放速率。
    fn clip(self, rules: &Rules) -> &sh_assets::rig::RigAnimation {
        match self {
            Self::Pickup => &rules.motions.pickup,
            Self::Putdown => &rules.motions.putdown,
            Self::Work => &rules.motions.work,
        }
    }
}

//任务索引在所属的营地内解析，绿锣队伍使用自己的撤退地点。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) enum Source {
    Chief(usize, u8),
    Outpost,
    Wild(Kind, usize),
    Khan(IVec3),
}

//同队共享目的地和一次发现警报，队员各自计时、预约货物和撤离。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Party {
    pub(super) camp: u32,
    source: Source,
    members: Vec<Member>,
    zone: Option<u32>,
    rally: IVec3,
    rethink: f32,
    cleanup: f32,
    sighted: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Member {
    id: u32,
    deadline: f32,
    leaving: bool,
    pub(super) goal: IVec3,
    pub item: Option<u32>,
    pub swings: u8,
    retry_at: f32,
    pub action: Option<(Action, f32)>,
}

impl Member {
    //工作、抱起和放下都在原地执行，动作完成后再下达移动指令。
    fn finished(&self, now: f32, rules: &Rules) -> bool {
        self.action.is_some_and(|(a, at)| now - at >= a.clip(rules).duration_sec())
    }

    //改变目的地时立即丢弃旧路线，仍使用现有的并行寻路。
    pub(super) fn direct(&mut self, h: &mut HostileUnit, goal: IVec3) {
        if self.goal == goal { return; }
        self.goal = goal;
        h.path.clear();
        h.repath_timer = 0.0;
    }

    //货位邻格必须能直接接触，隔墙或跨楼板不能取物。
    pub(super) fn adjacent(&self, h: &HostileUnit, terrain: &VoxelWorld) -> bool {
        let pos = Vec3::from_array(h.pos);
        let target = self.goal.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        pos.distance_squared(target) <= 2.25 &&
            terrain.has_line_of_sight(pos + Vec3::Y * 0.65, target + Vec3::Y * 0.45)
    }

    //更换物品时重新计算工作动作次数。
    pub(super) fn clear_item(&mut self) {
        self.item = None;
        self.swings = 0;
    }
}

impl Tribute {
    //战斗与移动只需要读取当前命令，无需扫描堆场或解析任务定义。
    pub(crate) fn raid_order(&self, id: u32) -> Option<(IVec3, bool, bool)> {
        self.parties.iter().flat_map(|p| &p.members).find(|r| r.id == id).map(|r| (r.goal, r.leaving, r.action.is_some()))
    }

    //酋长倒下后各队终止当前指令。
    pub(super) fn recall_raids(&mut self) {
        for member in self.parties.iter_mut().flat_map(|p| &mut p.members) {
            member.deadline = 0.0;
        }
    }
}

impl GameWorld {
    //返回片段、已播放时间、是否循环和是否持锤。只在实际执行任务时覆盖常规动作。
    pub fn goblin_motion(&self, h: &HostileUnit) -> Option<(&sh_assets::rig::RigAnimation, f32, bool, bool)> {
        let t = &h.target_story(&self.towns)?.tribute;
        if t.parties.is_empty() || h.panic.is_some() { return None; }
        let m = t.parties.iter().flat_map(|p| &p.members).find(|r| r.id == h.id)?;
        let rules = &self.resources.vanilla.as_ref()?.tribute;
        if let Some((action, start)) = m.action {
            return Some((action.clip(rules), (self.sim_time - start).max(0.0), false, action == Action::Work));
        }
        h.carried_loot?;
        let clip = if h.moving { &rules.motions.walk } else { &rules.motions.idle };
        Some((clip, h.anim_time, true, false))
    }

    //延迟清理只处理卡住的队员，正常情况由每个成员的撤退动作结束任务。
    pub(super) fn new_raid_party(&mut self, owner: u8, camp: u32, source: Source, [base, spread]: [f32; 2]) {
        let cleanup = self.sim_time + (base + self.next_rand_f32() * spread) * SIM_SECONDS_PER_HOUR;
        self.towns[owner as usize].story.tribute.parties.push(Party {
            camp, source, members: Vec::new(), zone: None, rally: IVec3::ZERO,
            rethink: 0.0, cleanup, sighted: false,
        });
    }

    //绿锣窃贼按本次袭扰的清理时间离开，警报由兽人任务单独发出。
    pub(crate) fn send_khan_thieves(&mut self, owner: u8, wave: u32, origin: IVec3, camp: Option<u32>) {
        let members = self.hostiles.iter().filter(|h| h.wave_id == wave).map(|h| Member {
            id: h.id, deadline: f32::MAX, leaving: false, goal: origin,
            item: None, swings: 0, retry_at: 0.0, action: None,
        }).collect();
        self.towns[owner as usize].story.tribute.parties.push(Party {
            camp: camp.unwrap_or(0), source: Source::Khan(origin), members, zone: None,
            rally: origin, rethink: 0.0, cleanup: f32::MAX, sighted: true,
        });
    }

    //按本队的出发顺序取狼笼成员，其他营地同帧生成的队员不占序号。
    pub(crate) fn assign_raid_member(&mut self, owner: u8, camp: u32, id: u32, pos: [f32; 3]) -> Option<String> {
        let index = self.towns[owner as usize].story.tribute.parties.iter().rposition(|p| p.camp == camp)
            .expect_text("sim.campaigns_tribute.team_assigned_departure_position_must");
        let data = self.resources.vanilla.as_ref().unwrap();
        let party = &self.towns[owner as usize].story.tribute.parties[index];
        let info = party.mission(data).expect_text("sim.campaigns_tribute.camp_attack");
        let template = matches!(party.source, Source::Outpost)
            .then(|| data.tribute.aftermath.outpost.raid_templates[party.members.len()].clone());
        let (base, variance) = (info.raid_timeout_minutes, info.raid_timeout_variance_minutes);
        let minutes = base as f32 + self.next_rand_f32() * variance as f32;
        let deadline = self.sim_time + minutes * (SIM_SECONDS_PER_HOUR / 60.0);
        self.towns[owner as usize].story.tribute.parties[index].members.push(Member {
            id, deadline, leaving: false, goal: Vec3::from_array(pos).floor().as_ivec3(),
            item: None, swings: 0, retry_at: 0.0, action: None,
        });
        template
    }

    //只在有袭扰队时检查命令。成员靠编号匹配，战斗删除或交换下标后仍能继续。
    pub(crate) fn step_raid_orders(&mut self, owner: u8) {
        if self.towns[owner as usize].story.tribute.parties.is_empty() { return; }
        let data = self.resources.vanilla.clone().unwrap();
        if self.tick_count % 5 != 0 && !self.towns[owner as usize].story.tribute.parties.iter()
            .flat_map(|p| &p.members).any(|m| m.finished(self.sim_time, &data.tribute)) { return; }
        let mut parties = std::mem::take(&mut self.towns[owner as usize].story.tribute.parties);
        for party in &mut parties { party.step(self, owner, &data); }
        parties.retain(|p| !p.members.is_empty());
        self.towns[owner as usize].story.tribute.parties = parties;
    }

    //撤离优先走出各城镇的共享视野，四周封死时等道路恢复。
    pub(super) fn raid_exit(&mut self, owner: u8, cell: IVec3, rules: &Rules) -> IVec3 {
        let [min, max] = rules.orders.depart_range.map(i32::from);
        let mut nearby = None;
        for p in self.placement_cells(cell, min, max) {
            let Some((pos, _)) = self.encounter_ground(p.x, p.z) else { continue };
            let goal = Vec3::from_array(pos).floor().as_ivec3();
            if !self.topology.are_connected(cell, goal) { continue; }
            let point = Vec3::from_array(pos);
            if !self.terrain_visible(point) { return goal; }
            if !self.citizens.iter().any(|c| c.owner == owner && !c.is_incapacitated()
                && c.pos.distance_squared(point) <= rules.orders.sight_radius.powi(2)
                && self.terrain.has_line_of_sight(c.pos + Vec3::Y, point + Vec3::Y)) { return goal; }
            nearby.get_or_insert(goal);
        }
        nearby.unwrap_or(cell)
    }

    //共享任务允许盟友先发现敌人，专属任务只检查本城居民的真实视线。
    pub(super) fn raid_visible(&self, owner: Option<u8>, point: Vec3) -> bool {
        self.citizens.iter().any(|c| owner.is_none_or(|id| c.owner == id) && !c.is_incapacitated()
            && self.sees_opponent(c, point) && !self.on_expedition(c))
    }
}

impl Party {
    //野外营地固定使用出发时选定的队伍和任务时限。
    fn mission<'a>(&self, data: &'a VanillaData) -> Option<&'a sh_assets::vanilla::goblin_tribute::Mission> {
        Some(match self.source {
            Source::Chief(i, _) => &data.tribute.raids[i].mission,
            Source::Outpost => &data.tribute.aftermath.outpost.raid,
            Source::Wild(kind, i) => &data.raid_parties.wild.sites[&kind].raids.as_ref().unwrap().missions[i].1.mission,
            Source::Khan(_) => return None,
        })
    }

    //堆场清空后重选，城内无货时在落营点附近活动并按脚本间隔再检查。
    fn select_zone(&mut self, world: &mut GameWorld, owner: u8, origin: IVec3, rules: &Rules) {
        if let Some(id) = self.zone && world.stockpile_slots.iter().any(|s| s.zone_id == id && s.occupied_by.is_some()) {
            return;
        }
        if world.sim_time < self.rethink { return; }
        for m in &mut self.members { m.clear_item(); m.retry_at = 0.0; }
        if let Some((id, cell)) = world.closest_raid_zone(owner, origin) {
            self.zone = Some(id);
            self.rally = cell;
            return;
        }
        self.zone = None;
        let radius = i32::from(rules.orders.rally_radius);
        self.rally = world.placement_cells(world.player_camp(owner).floor().as_ivec3(), 0, radius).find_map(|p| {
            let (pos, _) = world.encounter_ground(p.x, p.z)?;
            let cell = Vec3::from_array(pos).floor().as_ivec3();
            world.topology.are_connected(origin, cell).then_some(cell)
        }).unwrap_or(origin);
        self.rethink = world.sim_time + rules.orders.rally_hours * SIM_SECONDS_PER_HOUR;
    }

    //时间到了先放下未送达的物资再撤退，撤离不触发击杀、经验和战利品。
    fn dismiss(world: &mut GameWorld, owner: u8, hi: usize, m: &mut Member, cleanup: f32, rules: &Rules) -> bool {
        let pos = Vec3::from_array(world.hostiles[hi].pos);
        let cell = pos.floor().as_ivec3();
        if !m.leaving {
            m.leaving = true;
            m.action = None;
            m.clear_item();
            if let Some(item) = world.hostiles[hi].carried_loot.take() {
                crate::scheduler::drop_carried_for(world, cell, item, Some(owner));
            }
            let goal = world.raid_exit(owner, cell, rules);
            m.direct(&mut world.hostiles[hi], goal);
        }
        if m.goal != cell && world.sim_time < cleanup && world.hostiles[hi].retreat_goal.is_none() { return true; }
        if world.awaiting_departure(hi, owner) { return true; }
        let unit = world.hostiles.swap_remove(hi);
        world.enemy_memory.remove(&unit.id);
        world.events.push(crate::SimEvent::GoblinDeparted { pos });
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
        false
    }

    //同一件货只分配给一名队员，城镇工人仍可在其到达之前取走。
    fn step(&mut self, world: &mut GameWorld, owner: u8, data: &VanillaData) {
        let rules = &data.tribute;
        let mission = self.mission(data);
        let khan_origin = if let Source::Khan(origin) = self.source { Some(origin) } else { None };
        let ci = world.enemy_camps.iter().position(|c| c.id == self.camp);
        let mut free = ci.map_or(0, |i| world.enemy_camps[i].free_stores().count());
        if let Some(origin) = khan_origin {
            self.select_zone(world, owner, origin, rules);
            if ci.is_none_or(|i| world.enemy_camps[i].store_slots.is_empty()) { free = self.members.len(); }
        } else if let Some(i) = ci {
            self.select_zone(world, owner, Vec3::from_array(world.enemy_camps[i].center).floor().as_ivec3(), rules);
        }
        let mut claimed: Vec<_> = self.members.iter().filter_map(|m| m.item).collect();
        for h in world.hostiles.iter().filter(|h| h.kind.is_thief() && self.members.iter().any(|m| m.id == h.id)) {
            if h.carried_loot.is_some() || self.members.iter().any(|m| m.id == h.id && m.item.is_some()) {
                free = free.saturating_sub(1);
            }
        }
        self.members.retain_mut(|m| {
            let Some(hi) = world.hostiles.iter().position(|h| h.id == m.id) else { return false };
            let h = &world.hostiles[hi];
            if h.hp <= 0.0 { return false; }
            if world.sim_time >= m.deadline || (ci.is_none() && khan_origin.is_none()) {
                return Self::dismiss(world, owner, hi, m, self.cleanup, rules);
            }
            if h.panic.is_some() {
                m.action = None;
                return true;
            }
            if m.action.is_some() {
                if !m.finished(world.sim_time, rules) { return true; }
                if !matches!(m.action, Some((Action::Putdown, _))) { m.action = None; }
            }
            let pos = Vec3::from_array(h.pos);
            let thief = h.kind.is_thief();
            let smash = h.kind == MonsterKind::GoblinBannerman;
            if !self.sighted && let Some(mission) = mission
                && world.raid_visible(mission.only_notify_owner.then_some(owner), pos) {
                self.sighted = true;
                let b = &mission.sighted_bulletin;
                let progress = match self.source {
                    Source::Chief(_, n) => Some((n, rules.raid_count)),
                    _ => None,
                };
                world.announce_raid(owner, h.wave_id, progress, b.title.clone(), b.message.clone(), pos.to_array(), mission.only_notify_owner);
            }
            if world.hostiles[hi].carried_loot.is_some() {
                if let Some(i) = ci && !world.enemy_camps[i].store_slots.is_empty() {
                    world.deposit_raid_item(hi, i, m, rules);
                } else if let Some(origin) = khan_origin {
                    m.direct(&mut world.hostiles[hi], origin);
                }
                return true;
            }
            if let Some(zone) = self.zone && (thief || smash) {
                if let Some(id) = m.item && !world.stockpile_slots.iter().any(|s| s.zone_id == zone && s.occupied_by == Some(id)) {
                    m.clear_item();
                    if thief { free += 1; }
                }
                if m.item.is_none() && world.sim_time >= m.retry_at && (!thief || free > 0) {
                    if let Some((id, cell)) = world.raid_item(zone, thief, &claimed, pos.floor().as_ivec3()) {
                        m.item = Some(id);
                        m.direct(&mut world.hostiles[hi], cell);
                        claimed.push(id);
                        if thief { free -= 1; }
                    } else {
                        let delay = world.loot_count(rules.orders.retry_minutes);
                        m.retry_at = world.sim_time + delay as f32 * (SIM_SECONDS_PER_HOUR / 60.0);
                    }
                }
                if m.item.is_some() {
                    world.handle_raid_item(hi, zone, m, rules);
                    return true;
                }
            }
            m.direct(&mut world.hostiles[hi], self.rally);
            true
        });
    }
}
