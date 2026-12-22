use sh_assets::i18n::ExpectText as _;
use std::collections::VecDeque;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::campaigns_visitors::VisitorPose;
use crate::pathfinder::{find_path, find_path_to_any};
use crate::world_gameplay::step_along_voxel_path;
use crate::{AnimState, CitizenTask, GameWorld, SimEvent};
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;

use super::ceremony::{Stage, TownCeremony};

//来宾只存当前路径和动作，外观由本场庆典的角色目录确定。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Guest {
    id: u32,
    model: usize,
    pos: [f32; 3],
    yaw: f32,
    origin: IVec3,
    pub(super) path: VecDeque<IVec3>,
    pub(super) time: f32,
    emote: Option<usize>,
}

//访客站立坐标水平取整，跨台阶时按脚底高度就近取层。
fn guest_cell(pos: [f32; 3]) -> IVec3 {
    IVec3::new(pos[0].floor() as i32, pos[1].round() as i32, pos[2].floor() as i32)
}

impl GameWorld {
    //动作编号与声源一同绑定来宾，其他城镇的嘉宾离场时不会让现有声轨重播。
    pub fn celebration_actors(&self) -> impl Iterator<Item = (u32, usize, VisitorPose<'_>)> {
        self.campaigns.ceremonies.iter().flat_map(move |party| {
            let catalog = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_town.festival_needs_directory_guests").celebrations;
            party.guests.iter().map(move |g| {
                let model = &catalog.guests[g.model];
                let moving = !g.path.is_empty();
                let walk = model.walk.filter(|_| moving && matches!(party.stage, Stage::Celebrating { .. }));
                let action = g.emote.or(walk).unwrap_or(model.actions[usize::from(moving)]);
                let actor = VisitorPose {
                    qb: &model.model, position: g.pos, scale: model.scale, yaw: Some(g.yaw), outfit: None,
                    moving, gesturing: g.emote.is_some(), time: g.time,
                    action: None, celebration: Some(&catalog.actions[action]),
                };
                (g.id, action, actor)
            })
        })
    }

    //嘉宾按王国和晋升路线选定，分别寻找可达的聚会位置。
    pub(super) fn invite_guests(&mut self, party: &mut TownCeremony) {
        let invitees = party.rules(self).guests.clone();
        if invitees.is_empty() { return; }
        self.topology.ensure_fresh(&mut self.terrain);
        let mut goals = self.victory_party_cells(party.center);
        let regions: crate::pathfinder::FastSet<_> = goals.iter().map(|&p| self.topology.region_of(p)).collect();
        for model in invitees {
            if goals.is_empty() { break; }
            //来宾在聚会设施外围十五至五十格出场，纪念碑可能远离营地。
            let Some(pos) = self.party_destination(party.center, [15, 50], |id| regions.contains(&id)) else { continue };
            let origin = guest_cell(pos);
            let Some(path) = find_path_to_any(&self.terrain, origin, &goals) else { continue };
            if let Some(end) = path.last() { goals.retain(|p| p != end); }
            self.events.push(SimEvent::StoryArrival { pos: Vec3::from_array(pos) });
            party.guests.push(Guest {
                id: self.alloc_entity_id(), model, pos, yaw: 0.0, origin, path: path.into(), time: 0.0, emote: None,
            });
        }
    }

    //在本次集会的距离范围内选连通的地面，兼容铺路后的营地。
    fn party_destination(&mut self, center: Vec3, [min, max]: [i32; 2], accepts: impl Fn(u32) -> bool) -> Option<[f32; 3]> {
        let root = center.floor().as_ivec3();
        let angle = self.next_rand_f32() * std::f32::consts::TAU;
        for i in 0..32 {
            let a = angle + i as f32 * 2.39996;
            let r = min as f32 + self.next_rand_f32() * (max - min) as f32;
            let dx = (a.cos() * r).round() as i32;
            let dz = (a.sin() * r).round() as i32;
            if !(min * min..=max * max).contains(&(dx * dx + dz * dz)) { continue; }
            if let Some((pos, _)) = self.camp_ground(root.x + dx, root.z + dz, root.y, &accepts) {
                return Some(pos);
            }
        }
        None
    }

    //竣工和城镇庆典共用集合范围，避开门前和设施脚下。
    fn victory_party_cells(&self, center: Vec3) -> Vec<IVec3> {
        let center = center.floor().as_ivec3();
        let mut goals = Vec::new();
        let [min, max] = self.resources.construction_rules().completion.gather_radius;
        for z in -max..=max {
            for x in -max..=max {
                if !(min * min..=max * max).contains(&(x * x + z * z)) { continue; }
                let (cx, cz) = (center.x + x, center.z + z);
                if !self.terrain.is_dry_ground(cx, cz) { continue; }
                let y = if self.terrain.is_walkable(cx, center.y, cz) {
                    center.y
                } else if let Some(sy) = self.terrain.surface_y(cx, cz)
                    && (sy + 1 - center.y).abs() <= 3
                    && self.terrain.is_walkable(cx, sy + 1, cz)
                {
                    sy + 1
                } else {
                    continue;
                };
                goals.push(IVec3::new(cx, y, cz));
            }
        }
        goals
    }

    //检查位置是否仍在营地庆典范围且干燥可行走。
    fn is_party_spot(&self, center: Vec3, cell: IVec3, [min, max]: [i32; 2]) -> bool {
        let center = center.floor().as_ivec3();
        let dx = cell.x - center.x;
        let dz = cell.z - center.z;
        (min * min..=max * max).contains(&(dx * dx + dz * dz)) && (cell.y - center.y).abs() <= 3
            && self.terrain.is_walkable(cell.x, cell.y, cell.z) && self.terrain.is_dry_ground(cell.x, cell.z)
    }

    //排除来宾与已受邀居民占用的位置，避免多人重叠。
    fn free_party_cells(&self, party: &TownCeremony) -> Vec<IVec3> {
        let mut goals = self.victory_party_cells(party.center);
        for &(_, pos, _) in party.instruments.iter().skip(1) {
            for cell in self.victory_party_cells(pos) {
                if !goals.contains(&cell) { goals.push(cell); }
            }
        }
        for g in &party.guests {
            let spot = g.path.back().copied().unwrap_or_else(|| guest_cell(g.pos));
            goals.retain(|&p| p != spot);
        }
        for c in &self.citizens {
            if c.owner == party.owner && matches!(c.task, CitizenTask::VictoryParty { .. }) {
                let spot = c.path.back().copied().unwrap_or_else(|| c.cell_pos());
                goals.retain(|&p| p != spot);
            }
        }
        goals
    }

    //庆典结束或拉响警戒时释放参加庆典的居民。
    pub(super) fn release_victory_citizens(&mut self, owner: u8) {
        for c in &mut self.citizens {
            if c.owner == owner && matches!(c.task, CitizenTask::VictoryParty { .. }) {
                c.path.clear();
                c.task = CitizenTask::Idle;
                c.set_anim(AnimState::Idle, true);
            }
        }
    }

    //为离场来宾规划回程，原出口失效时改选新的城外出口。
    pub(super) fn plan_guest_exit(&mut self, owner: u8, guest: &mut Guest) -> bool {
        guest.emote = None;
        guest.time = 0.0;
        let from = guest_cell(guest.pos);
        if from == guest.origin { return false; }
        if let Some(path) = find_path(&self.terrain, from, guest.origin) {
            guest.path = path.into();
            return true;
        }
        let Some((start, _)) = self.town_arrival(owner) else { return false };
        let exit = guest_cell(start.to_array());
        guest.origin = exit;
        if from == exit { return false; }
        let Some(path) = find_path(&self.terrain, from, exit) else { return false };
        guest.path = path.into();
        true
    }

    //人类来宾表演完一段后慢步换位，再按庆典表抽取下一段动作。
    fn guest_emote(&mut self, guest: &mut Guest, center: Vec3, catalog: &sh_assets::vanilla::town_trials::Celebrations) {
        let profile = &catalog.guests[guest.model];
        if let Some(id) = guest.emote {
            let action = &catalog.actions[id];
            if profile.walk.is_none() || guest.time * action.speed < action.animation.duration_sec() { return; }
            guest.emote = None;
            guest.time = 0.0;
            let start = guest_cell(guest.pos);
            let region = self.topology.region_of(start);
            let radius = self.resources.construction_rules().completion.walk_radius;
            if let Some(pos) = self.party_destination(center, radius, |id| id == region)
                && let Some(path) = find_path(&self.terrain, start, guest_cell(pos))
                && !path.is_empty()
            {
                guest.path = path.into();
                return;
            }
        }
        let n = profile.emotes.len();
        let index = if n > 1 { self.next_rand_u32() as usize % n } else { 0 };
        let emote = profile.emotes[index];
        guest.emote = Some(emote);
        guest.time = 0.0;
        if catalog.actions[emote].confetti {
            self.events.push(SimEvent::CitizenEmote {
                citizen_id: guest.id, pos: Vec3::from_array(guest.pos), action: AnimState::Confetti,
            });
        }
    }

    //集结期间和庆典中途仍可补邀空闲居民。来宾离场后移除整场庆典。
    pub(super) fn step_party(&mut self, party: &mut TownCeremony, dt: f32) -> bool {
        let owner = party.owner;
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_town.festival_needs_directory_guests");
        let rules = &data.constants.construction.completion;
        let celebrating = matches!(party.stage, Stage::Celebrating { .. });
        let strolling = |guest: &Guest| celebrating && data.celebrations.guests[guest.model].walk.is_some();
        let radius = |guest: &Guest| if strolling(guest) { rules.walk_radius } else { rules.gather_radius };
        let mut repath_guests = Vec::new();
        for (idx, guest) in party.guests.iter_mut().enumerate() {
            guest.time += dt;
            let was_moving = !guest.path.is_empty();
            if was_moving {
                let speed = if strolling(guest) { 4.8 * rules.walk_speed } else { 4.8 };
                step_along_voxel_path(&self.terrain, &mut guest.pos, &mut guest.yaw, &mut guest.path, speed, dt);
                if guest.path.is_empty() { guest.time = 0.0; }
            }
            if guest.path.is_empty() && !matches!(party.stage, Stage::Leaving { .. }) {
                if was_moving && !self.is_party_spot(party.center, guest_cell(guest.pos), radius(guest)) {
                    repath_guests.push(idx);
                } else {
                    let face = party.center - Vec3::from_array(guest.pos);
                    if face.x * face.x + face.z * face.z > 0.0001 {
                        guest.yaw = face.x.atan2(face.z);
                    }
                    if celebrating { self.guest_emote(guest, party.center, &data.celebrations); }
                }
            }
        }
        if let Stage::Leaving { until } = party.stage {
            //回程途中路径受阻时重新寻路，抵达出口或无路可走时离场。
            party.guests.retain_mut(|g| !g.path.is_empty() || self.plan_guest_exit(owner, g));
            return !party.guests.is_empty() && self.sim_time < until;
        } else {
            let invite_due = self.sim_time >= party.next_invite;
            if invite_due {
                party.next_invite = self.sim_time + HOUR / 6.0;
                for (idx, guest) in party.guests.iter().enumerate() {
                    if guest.path.is_empty() && !self.is_party_spot(party.center, guest_cell(guest.pos), radius(guest))
                        && !repath_guests.contains(&idx)
                    {
                        repath_guests.push(idx);
                    }
                }
            }
            if !repath_guests.is_empty() {
                let mut goals = self.free_party_cells(party);
                for idx in repath_guests {
                    if goals.is_empty() { break; }
                    let from = guest_cell(party.guests[idx].pos);
                    let Some(path) = find_path_to_any(&self.terrain, from, &goals) else { continue };
                    if let Some(end) = path.last() { goals.retain(|p| p != end); }
                    party.guests[idx].emote = None;
                    party.guests[idx].time = 0.0;
                    party.guests[idx].path = path.into();
                }
            }
            if self.town(owner).town_alert {
                self.release_victory_citizens(owner);
            } else if invite_due {
                let mut goals = self.free_party_cells(party);
                let spread = party.instruments.len();
                for i in 0..self.citizens.len() {
                    if goals.is_empty() { break; }
                    let c = &self.citizens[i];
                    //城镇晋升可打断闲逛和普通劳作，保留战斗、救援、个人指令和已取货的任务。
                    let band = crate::ai::active_task_band(&c.task);
                    let routine = party.town_upgrade()
                        && (band == crate::ai::TaskUtilityBand::GENERAL_LABOR || band == crate::ai::TaskUtilityBand::JOB_SPECIALTY)
                        && !matches!(c.task, CitizenTask::HealPatient { .. } | CitizenTask::ClericCare { .. }
                            | CitizenTask::CollectTool(_) | CitizenTask::CollectGear(_));
                    if c.owner != owner || c.working_for.is_some() || c.race == crate::CitizenRace::Construct
                        || !(matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. }) || routine)
                        || c.is_incapacitated() || c.carrying.is_some() || c.carrying_reserve.is_some()
                        || !c.backpack.is_empty() || c.conversation.is_some() || self.on_expedition(c)
                        || self.current_order(c).0 != crate::PartyOrder::None { continue; }
                    let start = c.cell_pos();
                    let region = self.topology.region_of(start);
                    if region == 0 { continue; }
                    let focus = if spread > 1 { party.instruments[c.id as usize % spread].1.floor().as_ivec3() } else { start };
                    let Some((index, &spot)) = goals.iter().enumerate()
                        .filter(|(_, p)| self.topology.region_of(**p) == region)
                        .min_by_key(|(_, p)| (**p - focus).length_squared()) else { continue };
                    let Some(path) = find_path(&self.terrain, start, spot) else { continue };
                    goals.swap_remove(index);
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                    let c = &mut self.citizens[i];
                    c.task = CitizenTask::VictoryParty { next: 0.0 };
                    c.held_tool = None;
                    c.path = path.into();
                }
            }
        }
        true
    }

    //集结时正常赶路，开始庆祝后再慢步走动。
    pub(crate) fn party_strolling(&self, owner: u8) -> bool {
        self.campaigns.ceremonies.iter().any(|p| p.owner == owner && matches!(p.stage, Stage::Celebrating { .. }))
    }

    //居民到达后观礼，庆祝期间按动作实际时长轮流表演和走动。
    pub(crate) fn join_victory_party(&mut self, i: usize, next: f32, budget: &mut usize) {
        let owner = self.citizens[i].owner;
        let party = self.campaigns.ceremonies.iter().find(|p| p.owner == owner && !matches!(p.stage, Stage::Leaving { .. }));
        let Some(party) = party.filter(|_| !self.town(owner).town_alert) else {
            self.citizens[i].task = CitizenTask::Idle;
            self.citizens[i].set_anim(AnimState::Idle, true);
            return;
        };
        if self.sim_time < next { return; }
        let center = if party.instruments.is_empty() { party.center }
            else { party.instruments[self.citizens[i].id as usize % party.instruments.len()].1 };
        let face = center - self.citizens[i].pos;
        self.citizens[i].yaw = face.x.atan2(face.z);
        if !matches!(party.stage, Stage::Celebrating { .. }) {
            self.citizens[i].set_anim(AnimState::Reservation, false);
            return;
        }
        if next > 0.0 {
            if *budget == 0 { return; }
            let start = self.citizens[i].cell_pos();
            let region = self.topology.region_of(start);
            let radius = self.resources.construction_rules().completion.walk_radius;
            if let Some(pos) = self.party_destination(center, radius, |id| id == region) {
                *budget -= 1;
                if let Some(path) = find_path(&self.terrain, start, guest_cell(pos)) {
                    self.citizens[i].path = path.into();
                    self.citizens[i].task = CitizenTask::VictoryParty { next: 0.0 };
                    return;
                }
            }
        }
        let next = self.sim_time + crate::build_scheduler::completion::celebration_emote(self, i);
        self.citizens[i].task = CitizenTask::VictoryParty { next };
    }
}
