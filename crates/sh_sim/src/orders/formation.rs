use sh_assets::i18n::ExpectText as _;
use glam::{IVec2, IVec3, Vec3};

use crate::nav::topology::can_step_between;
use crate::{Citizen, CitizenTask, GameWorld, PartyOrder, VoxelWorld};

//队长占据中心格，其他居民按编号依次填充方阵并跳过队长的位置。
fn offset(rank: usize, count: usize) -> IVec2 {
    if rank == 0 { return IVec2::ZERO; }
    let width = (count as f32).sqrt().ceil() as i32;
    let center = (width - 1) / 2;
    let mut slot = rank as i32 - 1;
    if slot >= center * width + center { slot += 1; }
    IVec2::new(slot % width - center, slot / width - center)
}

//沿旗帜到队列位置的直线逐格检查台阶。碰到墙体、断崖或地图边界时在近侧停下。
fn formation_point(terrain: &VoxelWorld, flag: Vec3, offset: IVec2, spacing: i32) -> Vec3 {
    if offset == IVec2::ZERO { return flag; }
    let start = flag.floor().as_ivec3();
    let mut cell = start;
    let span = offset.abs();
    let mut walked = IVec2::ZERO;
    for _ in 0..i64::from(span.x + span.y) * i64::from(spacing) {
        let step = if (2 * walked.x + 1) * span.y < (2 * walked.y + 1) * span.x {
            walked.x += 1;
            IVec3::X * offset.x.signum()
        } else {
            walked.y += 1;
            IVec3::Z * offset.y.signum()
        };
        let Some(next) = [0, 1, -1].into_iter().map(|dy| cell + step + IVec3::Y * dy)
            .find(|p| terrain.is_walkable(p.x, p.y, p.z) && can_step_between(terrain, cell, *p))
        else { break; };
        cell = next;
    }
    flag + (cell - start).as_vec3()
}

impl GameWorld {
    //只在下令或有新成员加入时编排队列，巡逻途中更换领队不挪动已有落点。
    fn formation_members(&self, owner: u8, index: u8) -> Vec<usize> {
        let leader = self.town(owner).parties[index as usize].patrol_leader;
        let mut members: Vec<_> = self.citizens.iter().enumerate()
            .filter(|(_, c)| c.owner == owner && c.party == Some(index))
            .map(|(i, _)| i).collect();
        members.sort_unstable_by_key(|&i| {
            let id = self.citizens[i].id;
            (Some(id) != leader, id)
        });
        members
    }

    //地面命令保存每人各自的落点，跟随对象则直接读取队旗的实时坐标。
    fn give_member_order(&mut self, i: usize, index: u8, rank: usize, count: usize) {
        let (owner, id) = (self.citizens[i].owner, self.citizens[i].id);
        let party = &self.town(owner).parties[index as usize];
        let Some(flag) = party.order.target_pos() else { return };
        let goal = if party.target_id.is_some() || matches!(party.order, PartyOrder::Siege { .. }) { flag } else {
            let spacing = self.resources.vanilla.as_ref().expect_text("sim.orders.formation_needs_rules_engagement").constants.battle.formation_spacing;
            formation_point(&self.terrain, flag, offset(rank, count), spacing)
        };
        let town = self.town_mut(owner);
        town.orders.personal.remove(&id);
        town.orders.patrols.remove(&id);
        town.parties[index as usize].destinations.insert(id, goal);
    }

    //新队令覆盖本队原有个人指令，单独撤旗只打断仍在执行队令的成员。
    pub(super) fn issue_party_order(&mut self, owner: u8, index: u8, order: PartyOrder, target: Option<u32>) {
        let members = self.formation_members(owner, index);
        if order == PartyOrder::None {
            let party = &mut self.town_mut(owner).parties[index as usize];
            let pending = std::mem::take(&mut party.destinations);
            party.clear_order();
            for i in members {
                if pending.contains_key(&self.citizens[i].id) {
                    self.interrupt_order_task(i);
                }
            }
            return;
        }
        if members.is_empty() { return; }
        let party = &mut self.town_mut(owner).parties[index as usize];
        party.order = order;
        party.target_id = target;
        party.destinations.clear();
        for (rank, &i) in members.iter().enumerate() {
            if matches!(order, PartyOrder::Hunt(_)) && !self.can_direct_hunter(&self.citizens[i]) { continue; }
            self.give_member_order(i, index, rank, members.len());
            self.interrupt_order_task(i);
        }
    }

    //入队或手动撤销个人指令时只给本人补发仍有效的队令。
    pub(crate) fn join_party_order(&mut self, i: usize) {
        let c = &self.citizens[i];
        let Some(index) = c.party else { return };
        let order = self.town(c.owner).parties[index as usize].order;
        if order == PartyOrder::None || matches!(order, PartyOrder::Hunt(_)) && !self.can_direct_hunter(c) { return; }
        let members = self.formation_members(c.owner, index);
        if let Some(rank) = members.iter().position(|&member| member == i) {
            self.give_member_order(i, index, rank, members.len());
        }
    }

    //先到的队员守住进攻点，等同队行军和交战结束。倒地或无路的成员不阻塞其余人。
    pub(crate) fn finish_attack_arrivals(&mut self, arrived: &[(usize, u8, u8)]) {
        if arrived.is_empty() { return; }
        let busy: std::collections::BTreeSet<_> = self.citizens.iter().filter_map(|c| {
            let party = c.party?;
            let CitizenTask::Fight { target, .. } = c.task else { return None };
            if c.path.is_empty() && (target.is_none() || (c.attack_cd <= 0.0 && c.attack_recovery <= 0.0)) {
                return None;
            }
            self.town(c.owner).parties[party as usize].has_order_for(c.id).then_some((c.owner, party))
        }).collect();
        for &(i, owner, party) in arrived {
            if !busy.contains(&(owner, party)) {
                self.finish_position_order(i);
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
    }

    //防区仍以旗帜为中心。队形落点后来被封住时，改往同一面可达的队旗。
    pub(crate) fn order_destination(&self, c: &Citizen, order: PartyOrder, target: Option<u32>) -> Option<Vec3> {
        let flag = order.target_pos()?;
        if self.town(c.owner).orders.duty.get(&c.id) == Some(&order) { return Some(flag); }
        if target.is_none() && let Some(index) = c.party
            && let Some(&goal) = self.town(c.owner).parties[index as usize].destinations.get(&c.id) {
            if goal != flag && !self.topology.are_connected(c.cell_pos(), goal.floor().as_ivec3())
                && self.topology.are_connected(c.cell_pos(), flag.floor().as_ivec3()) {
                return Some(flag);
            }
            return Some(goal);
        }
        Some(flag)
    }
}
