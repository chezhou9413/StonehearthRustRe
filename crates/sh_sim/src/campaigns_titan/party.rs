use std::collections::VecDeque;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::campaigns_visitors::VisitorPose;
use crate::pathfinder::{find_path, find_path_to_any};
use crate::world_gameplay::step_along_voxel_path;
use crate::{AnimState, CitizenTask, GameWorld, SimEvent};
use super::{HOUR, TitanCrisis};

//狂欢哥布林、兔人使者和兽人使者使用各自的原版骨骼。
const GUESTS: [&str; 3] = [
    "stonehearth/entities/npc/herald/male/herald_untz.qb",
    "stonehearth/entities/npc/herald/male/herald_sasha.qb",
    "stonehearth/entities/npc/herald/female/herald_erdene.qb",
];

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Guest {
    model: usize,
    pos: [f32; 3],
    yaw: f32,
    origin: IVec3,
    path: VecDeque<IVec3>,
    time: f32,
}

//庆典结束时居民回归日常工作，来客沿可走的道路离开。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Party {
    guests: Vec<Guest>,
    end: f32,
    leaving: bool,
    next_invite: f32,
    fireworks: f32,
}

impl TitanCrisis {
    //离场期间仍需绘制访客，但不再维持庆典音乐。
    pub fn celebrating(&self) -> bool {
        self.party.as_ref().is_some_and(|p| !p.leaving)
    }

    //访客步行、鼓掌与跳舞共用模拟时钟。
    pub fn guests(&self) -> impl Iterator<Item = VisitorPose> + '_ {
        self.party.iter().flat_map(|party| party.guests.iter().map(|g| VisitorPose {
            qb: GUESTS[g.model], position: g.pos, scale: 0.1, yaw: Some(g.yaw),
            moving: !g.path.is_empty(), gesturing: g.path.is_empty() && !party.leaving,
            time: g.time,
        }))
    }
}

//访客站立坐标水平取整，跨台阶时按脚底高度就近取层。
fn guest_cell(pos: [f32; 3]) -> IVec3 {
    IVec3::new(pos[0].floor() as i32, pos[1].round() as i32, pos[2].floor() as i32)
}

impl GameWorld {
    //优先使用靠近炉火的空地，每名访客寻找独立的可达终点。
    pub(super) fn start_victory_party(&mut self) {
        if self.campaigns.titan.party.is_some() { return; }
        let mut guests = Vec::new();
        let mut goals = self.victory_party_cells();
        for model in 0..GUESTS.len() {
            let Some((from, fallback)) = self.town_arrival(0) else { break };
            let origin = guest_cell(from.to_array());
            if goals.is_empty() {
                let spot = guest_cell(fallback.to_array());
                if !guests.iter().any(|g: &Guest| g.path.back().copied() == Some(spot)) {
                    goals.push(spot);
                }
            }
            let Some(path) = find_path_to_any(&self.terrain, origin, &goals) else { continue };
            if let Some(end) = path.last() { goals.retain(|p| p != end); }
            guests.push(Guest { model, pos: from.to_array(), yaw: 0.0, origin, path: path.into(), time: 0.0 });
        }
        self.campaigns.titan.party = Some(Party {
            guests, end: self.sim_time + 3.0 * HOUR, leaving: false,
            next_invite: self.sim_time, fireworks: self.sim_time,
        });
    }

    //选取营地周围两至六格的干燥平地，避免占用同一落脚点。
    fn victory_party_cells(&self) -> Vec<IVec3> {
        let center = self.camp_center.floor().as_ivec3();
        let mut goals = Vec::new();
        for z in -6i32..=6 {
            for x in -6i32..=6 {
                if !(4..=36).contains(&(x * x + z * z)) { continue; }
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
    fn is_party_spot(&self, cell: IVec3) -> bool {
        let center = self.camp_center.floor().as_ivec3();
        let dx = cell.x - center.x;
        let dz = cell.z - center.z;
        dx * dx + dz * dz >= 4 && dx.abs().max(dz.abs()) <= 8 && (cell.y - center.y).abs() <= 3
            && self.terrain.is_walkable(cell.x, cell.y, cell.z) && self.terrain.is_dry_ground(cell.x, cell.z)
    }

    //排除来宾与已受邀居民占用的位置，避免多人重叠。
    fn free_party_cells(&self, guests: &[Guest]) -> Vec<IVec3> {
        let mut goals = self.victory_party_cells();
        for g in guests {
            let spot = g.path.back().copied().unwrap_or_else(|| guest_cell(g.pos));
            goals.retain(|&p| p != spot);
        }
        for c in &self.citizens {
            if matches!(c.task, CitizenTask::VictoryParty { .. }) {
                let spot = c.path.back().copied().unwrap_or_else(|| c.cell_pos());
                goals.retain(|&p| p != spot);
            }
        }
        goals
    }

    //庆典结束或拉响警戒时释放参加庆典的居民。
    fn release_victory_citizens(&mut self) {
        for c in &mut self.citizens {
            if matches!(c.task, CitizenTask::VictoryParty { .. }) {
                c.path.clear();
                c.task = CitizenTask::Idle;
                c.set_anim(AnimState::Idle, true);
            }
        }
    }

    //为离场来宾规划回程，原出口失效时改选新的城外出口。
    fn plan_guest_exit(&mut self, guest: &mut Guest) -> bool {
        let from = guest_cell(guest.pos);
        if from == guest.origin { return false; }
        if let Some(path) = find_path(&self.terrain, from, guest.origin) {
            guest.path = path.into();
            return true;
        }
        let Some((start, _)) = self.town_arrival(0) else { return false };
        let exit = guest_cell(start.to_array());
        guest.origin = exit;
        if from == exit { return false; }
        let Some(path) = find_path(&self.terrain, from, exit) else { return false };
        guest.path = path.into();
        true
    }

    //每十至二十游戏分钟燃放一次烟花，晚到的空闲居民也可以加入。
    pub(super) fn step_victory_party(&mut self, dt: f32) {
        let Some(mut party) = self.campaigns.titan.party.take() else { return };
        if self.sim_time >= party.end && !party.leaving {
            party.leaving = true;
            party.guests.retain_mut(|g| self.plan_guest_exit(g));
            self.release_victory_citizens();
        }
        let mut repath_guests = Vec::new();
        for (idx, guest) in party.guests.iter_mut().enumerate() {
            guest.time += dt;
            let was_moving = !guest.path.is_empty();
            if was_moving {
                step_along_voxel_path(&self.terrain, &mut guest.pos, &mut guest.yaw, &mut guest.path, 4.8, dt);
                if guest.path.is_empty() { guest.time = 0.0; }
            }
            if guest.path.is_empty() && !party.leaving {
                if was_moving && !self.is_party_spot(guest_cell(guest.pos)) {
                    repath_guests.push(idx);
                } else {
                    let face = self.camp_center - Vec3::from_array(guest.pos);
                    if face.x * face.x + face.z * face.z > 0.0001 {
                        guest.yaw = face.x.atan2(face.z);
                    }
                }
            }
        }
        if party.leaving {
            //回程途中路径受阻时重新寻路，抵达出口或无路可走时离场。
            party.guests.retain_mut(|g| !g.path.is_empty() || self.plan_guest_exit(g));
            if party.guests.is_empty() || self.sim_time >= party.end + HOUR { return; }
        } else {
            if self.sim_time >= party.fireworks {
                self.events.push(SimEvent::VictoryFireworks { pos: self.camp_center });
                party.fireworks = self.sim_time + (10.0 + 10.0 * self.next_rand_f32()) * HOUR / 60.0;
            }
            let invite_due = self.sim_time >= party.next_invite;
            if invite_due {
                party.next_invite = self.sim_time + HOUR / 6.0;
                for (idx, guest) in party.guests.iter().enumerate() {
                    if guest.path.is_empty() && !self.is_party_spot(guest_cell(guest.pos))
                        && !repath_guests.contains(&idx)
                    {
                        repath_guests.push(idx);
                    }
                }
            }
            if !repath_guests.is_empty() {
                let mut goals = self.free_party_cells(&party.guests);
                for idx in repath_guests {
                    if goals.is_empty() { break; }
                    let from = guest_cell(party.guests[idx].pos);
                    let Some(path) = find_path_to_any(&self.terrain, from, &goals) else { continue };
                    if let Some(end) = path.last() { goals.retain(|p| p != end); }
                    party.guests[idx].path = path.into();
                }
            }
            if self.town(0).town_alert {
                self.release_victory_citizens();
            } else if invite_due {
                let mut goals = self.free_party_cells(&party.guests);
                for c in &mut self.citizens {
                    if goals.is_empty() { break; }
                    if c.owner != 0 || !matches!(c.task, CitizenTask::Idle) || c.is_incapacitated()
                        || !c.backpack.is_empty() || c.conversation.is_some() || !c.path.is_empty() { continue; }
                    let Some(path) = find_path_to_any(&self.terrain, c.cell_pos(), &goals) else { continue };
                    let spot = path.last().copied().unwrap_or_else(|| c.cell_pos());
                    goals.retain(|&p| p != spot);
                    c.task = CitizenTask::VictoryParty { next: 0.0 };
                    c.held_tool = None;
                    c.path = path.into();
                }
            }
        }
        self.campaigns.titan.party = Some(party);
    }

    //居民到达再开始动作，各人独立选取下一段庆祝动作和时长。
    pub(crate) fn join_victory_party(&mut self, i: usize, next: f32) {
        if !self.campaigns.titan.celebrating() || self.town(0).town_alert {
            self.citizens[i].task = CitizenTask::Idle;
            self.citizens[i].set_anim(AnimState::Idle, true);
            return;
        }
        if self.sim_time < next { return; }
        let next = self.sim_time + 2.0 + self.next_rand_f32() * 2.0;
        self.citizens[i].task = CitizenTask::VictoryParty { next };
        let face = self.camp_center - self.citizens[i].pos;
        self.citizens[i].yaw = face.x.atan2(face.z);
        crate::build_scheduler::completion::celebration_emote(self, i);
    }
}
