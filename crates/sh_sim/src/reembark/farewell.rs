use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::jobs::JobId;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_preferred_cells, interrupt_citizen_task, stop_current_job, try_push_stand_cell};
use crate::survival::BubbleKind;
use crate::survival_tasks::{drop_held_item_now, release_citizen_personal_locks};
use crate::{Citizen, CitizenRace, CitizenTask, GameWorld, SimEvent};
use glam::Vec3;

//队员保留完整居民身份直至走出城镇，游戏中途存档也保留送别阶段。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Farewell {
    crew: Vec<u32>,
    cargo: Vec<super::ReEmbarkItem>,
    banner: Vec3,
    until: f32,
    next_invite: f32,
    leaving: bool,
}

//读取当前城镇仍在场的队员与当前阶段的剩余游戏时间。
pub struct FarewellProgress<'a> {
    pub crew: &'a [u32],
    pub banner: Vec3,
    pub hours_left: f32,
    pub leaving: bool,
}

impl GameWorld {
    //集合阶段显示欢送倒计时，离场阶段的截止时间只表示最迟离开的时刻。
    pub fn farewell_progress(&self, owner: u8) -> Option<FarewellProgress<'_>> {
        let party = self.town(owner).farewell.as_ref()?;
        Some(FarewellProgress {
            crew: &party.crew, banner: party.banner, leaving: party.leaving,
            hours_left: (party.until - self.sim_time).max(0.0) / HOUR,
        })
    }

    //队伍档案已确定，不能在临行时再外派、换装或转职。
    pub fn on_expedition(&self, c: &Citizen) -> bool {
        self.town(c.owner).farewell.as_ref().is_some_and(|f| f.crew.contains(&c.id))
    }

    //临行前归还工位、预约和手边物资，原城中的床位留到离开时释放。
    pub(crate) fn release_cargo(&mut self, i: usize) {
        stop_current_job(self, i);
        drop_held_item_now(self, i);
        self.citizens[i].conversation = None;
        if matches!(self.citizens[i].bubble, Some((BubbleKind::Conversation(_), _))) {
            self.citizens[i].bubble = None;
        }
    }

    //为可自由行动的队员规划离场路线，倒地或受困时等待恢复或由超时结算。
    fn dispatch_departure(&mut self, i: usize) {
        let c = &self.citizens[i];
        if c.is_incapacitated() || self.campaigns.titan.snared(c.id) { return; }
        self.release_cargo(i);
        self.clear_expedition_duties(i);
        let start = self.citizens[i].cell_pos();
        let (exit, path) = crate::traveler::departure::route(self, start);
        self.citizens[i].task = CitizenTask::DepartTown { exit };
        self.citizens[i].path = path.into();
    }

    //离场后释放个人锁、床主、巡逻队长、救援治疗目标及无人接手的工坊台面。
    pub(crate) fn cleanup_departed_citizen(&mut self, owner: u8, id: u32, job: JobId) {
        release_citizen_personal_locks(self, id);
        for f in &mut self.furniture {
            if f.owner_citizen == Some(id) { f.owner_citizen = None; }
        }
        self.release_away_work(owner, id, job);
    }

    //临时外派和永久离场都撤销救护目标及无人接替的工位，外派居民保留原床位。
    pub(crate) fn release_away_work(&mut self, owner: u8, id: u32, job: JobId) {
        for party in &mut self.town_mut(owner).parties {
            if party.patrol_leader == Some(id) { party.patrol_leader = None; }
        }
        for j in 0..self.citizens.len() {
            if matches!(self.citizens[j].task,
                CitizenTask::Rescue { target_citizen_id, .. } if target_citizen_id == id)
                || matches!(self.citizens[j].task,
                    CitizenTask::HealPatient { patient_id, .. } | CitizenTask::ClericCare { patient_id, .. } if patient_id == id)
            {
                interrupt_citizen_task(self, j, false);
            }
        }
        self.release_unstaffed_batches(owner, job);
    }

    //以所属城镇的营旗为集合点，欢送会持续两个游戏小时。
    pub(super) fn begin_farewell(&mut self, owner: u8, ids: &[u32], cargo: Vec<super::ReEmbarkItem>) {
        for i in 0..self.citizens.len() {
            if ids.contains(&self.citizens[i].id) {
                self.release_cargo(i);
                self.clear_expedition_duties(i);
            }
        }
        self.ledger.mark_dirty();
        let banner = Vec3::from_array(self.players.iter().find(|p| p.player_id == owner).unwrap().camp_center);
        let now = self.sim_time;
        self.town_mut(owner).farewell = Some(Farewell {
            crew: ids.to_vec(), cargo, banner, until: now + 2.0 * HOUR, next_invite: now, leaving: false,
        });
    }

    //先在旗帜四至十五格内集合，后来空闲的同城居民可在庆典中途加入。
    fn gather_farewell(&mut self, owner: u8, party: &Farewell) {
        if self.town(owner).town_alert { return; }
        let center = party.banner.floor().as_ivec3();
        let mut goals = Vec::new();
        for x in -15i32..=15 {
            for z in -15i32..=15 {
                if (16..=225).contains(&(x * x + z * z)) {
                    try_push_stand_cell(&self.terrain, center.x + x, center.z + z, center.y, &mut goals);
                }
            }
        }
        for c in &self.citizens {
            if matches!(c.task, CitizenTask::Farewell { .. }) {
                let cell = c.path.back().copied().unwrap_or_else(|| c.cell_pos());
                goals.retain(|&p| p != cell);
            }
        }
        //优先安排远征队员入场，旁观居民须空手以免丢下运输中的货物。
        let mut candidates: Vec<usize> = (0..self.citizens.len()).filter(|&i| {
            let c = &self.citizens[i];
            let in_crew = party.crew.contains(&c.id);
            c.owner == owner && c.race != CitizenRace::Construct && !c.is_incapacitated()
                && !self.campaigns.titan.snared(c.id) && c.conversation.is_none()
                && c.working_for.is_none() && matches!(c.task, CitizenTask::Idle) && c.path.is_empty()
                && (in_crew || (c.carrying.is_none() && c.carrying_reserve.is_none() && c.backpack.is_empty()))
        }).collect();
        candidates.sort_by_key(|&i| !party.crew.contains(&self.citizens[i].id));
        for i in candidates {
            if goals.is_empty() { break; }
            let start = self.citizens[i].cell_pos();
            let Some(path) = find_path_to_any(&self.terrain, start, &goals) else { continue };
            let spot = path.last().copied().unwrap_or(start);
            goals.retain(|&p| p != spot);
            self.release_cargo(i);
            self.citizens[i].task = CitizenTask::Farewell { next: 0.0 };
            self.citizens[i].path = path.into();
        }
    }

    //到达后播放七种庆祝动作，在两段动作间慢走换位。
    pub(crate) fn join_farewell(&mut self, i: usize, next: f32, budget: &mut usize) {
        let c = &self.citizens[i];
        let town = self.town(c.owner);
        let Some(party) = town.farewell.as_ref().filter(|f| !f.leaving && !town.town_alert) else {
            interrupt_citizen_task(self, i, false);
            return;
        };
        if self.sim_time < next { return; }
        if next > 0.0 && *budget > 0 {
            let at = c.cell_pos();
            let center = party.banner.floor().as_ivec3();
            let mut goals = adjacent_preferred_cells(&self.terrain, at);
            goals.retain(|p| *p != at && (4..=20).contains(&(p.x - center.x).abs().max((p.z - center.z).abs())));
            if !goals.is_empty() {
                *budget -= 1;
                if let Some(path) = find_path_to_any(&self.terrain, at, &goals) {
                    self.citizens[i].path = path.into();
                    self.citizens[i].task = CitizenTask::Farewell { next: 0.0 };
                    return;
                }
            }
        }
        let face = party.banner - c.pos;
        self.citizens[i].yaw = face.x.atan2(face.z);
        let next = self.sim_time + crate::build_scheduler::completion::celebration_emote(self, i);
        self.citizens[i].task = CitizenTask::Farewell { next };
    }

    //散场时结束留守者动作，队员沿各自可通行的路线离开。
    fn send_off(&mut self, owner: u8, party: &Farewell) {
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.owner != owner { continue; }
            if party.crew.contains(&c.id) {
                self.dispatch_departure(i);
            } else if matches!(c.task, CitizenTask::Farewell { .. }) {
                interrupt_citizen_task(self, i, false);
            }
        }
    }

    //到达城外或经过一小时后移出人口，清理个人预约和床位归属。
    fn finish_departures(&mut self, owner: u8, party: &mut Farewell) {
        let before = party.crew.len();
        party.crew.retain(|&id| {
            let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner) else { return false };
            let c = &self.citizens[i];
            if self.sim_time < party.until && !matches!(c.task, CitizenTask::DepartTown { exit } if c.cell_pos() == exit) {
                return true;
            }
            self.release_cargo(i);
            self.finish_personal_order(i);
            let citizen = self.citizens.remove(i);
            self.cleanup_departed_citizen(owner, id, citizen.job);
            self.events.push(SimEvent::TravelerDeparted { pos: citizen.pos });
            false
        });
        if before != party.crew.len() {
            self.ledger.mark_dirty();
            self.refresh_town_caps(owner);
            self.refresh_player_summaries();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //每个营地独立推进集合、欢送和离场，警报期间不再召集居民。
    pub(crate) fn step_farewells(&mut self) {
        for index in 0..self.towns.len() {
            let owner = index as u8;
            let Some(mut party) = self.town_mut(owner).farewell.take() else { continue };
            if party.leaving {
                self.finish_departures(owner, &mut party);
                if party.crew.is_empty() { continue; }
                //警戒、战斗或伤愈可能打断离场，按固定间隔为仍在场的队员补派离场路线。
                if self.sim_time >= party.next_invite {
                    party.next_invite = self.sim_time + HOUR / 12.0;
                    for &id in &party.crew {
                        if let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner)
                            && !matches!(self.citizens[i].task, CitizenTask::DepartTown { .. })
                        {
                            self.dispatch_departure(i);
                        }
                    }
                }
            } else if self.sim_time >= party.until {
                party.leaving = true;
                party.until = self.sim_time + HOUR;
                party.next_invite = self.sim_time + HOUR / 12.0;
                self.send_off(owner, &party);
                super::cargo::settle(self, owner, std::mem::take(&mut party.cargo));
            } else if self.sim_time >= party.next_invite {
                party.next_invite = self.sim_time + HOUR / 6.0;
                self.gather_farewell(owner, &party);
            }
            self.town_mut(owner).farewell = Some(party);
        }
    }
}
