use glam::{IVec3, Vec3};
use std::collections::BTreeMap;

use crate::{Citizen, CitizenTask, ConstructionPhase, GameWorld, PartyOrder};

//落脚点取格心，避免士兵站在地块交界反复重算路线。
fn center(p: IVec3) -> [f32; 3] {
    (p.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array()
}

impl GameWorld {
    //只统计分配到本城军营的哨位，不计个人驻防和返城人员。
    pub fn barracks_guards(&self, owner: u8) -> usize {
        self.town(owner).orders.duty.values().filter(|order| matches!(order, PartyOrder::Defend(_))).count()
    }

    //房主只接受本城已完工建筑，拆除、改建或改选后交还原来的值勤点。
    pub(crate) fn set_barracks(&mut self, owner: u8, id: u32, enabled: bool) {
        if enabled {
            if !self.building(id).is_some_and(|b| b.owner == owner && b.phase == ConstructionPhase::Completed) { return; }
        } else if self.town(owner).orders.barracks != Some(id) { return; }
        let orders = &mut self.town_mut(owner).orders;
        orders.barracks = enabled.then_some(id);
        orders.duty.retain(|_, order| !matches!(order, PartyOrder::Defend(_)));
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //旗杆自身阻挡通行。先找同一层的邻格，再找附近能从当前位置到达的干燥地面。
    fn rally_cell(&self, c: &Citizen) -> Option<IVec3> {
        let flag = self.player_camp(c.owner).floor().as_ivec3();
        let region = self.topology.region_of(c.cell_pos());
        [IVec3::new(2, 0, 2), IVec3::new(8, 4, 8)].into_iter().find_map(|r| {
            self.topology.find_in_box(region, flag - r, flag + r, |p| self.terrain.is_dry_stand(p))
        })
    }

    //队伍撤回以本城主旗为准，单兵撤回不会更改队友的驻防令。
    pub(super) fn recall_soldiers(&mut self, owner: u8, party: u8, soldier: Option<u32>) {
        let member = self.citizens.iter().find(|c| c.owner == owner && !c.is_incapacitated()
            && soldier.map_or(c.party == Some(party), |id| c.id == id && (c.job.is_combat() || c.party.is_some())));
        let Some(c) = member else { return };
        let goal = self.rally_cell(c).map(center).unwrap_or_else(|| self.player_camp(owner).to_array());
        self.assign_order(owner, party, soldier, PartyOrder::Move(goal), None);
    }

    //值勤不占用玩家的个人指令。失去目标的远征队返城，营内士兵轮休时由其他空闲士兵补位。
    pub(super) fn refresh_duties(&mut self) {
        for i in 0..self.players.len() {
            let owner = self.players[i].player_id;
            if !self.players[i].is_camp_placed { continue; }
            let previous = std::mem::take(&mut self.town_mut(owner).orders.duty);
            let town = self.town(owner);
            if town.town_alert || town.in_combat() || !town.work_enabled.job { continue; }
            let barracks = town.orders.barracks.and_then(|id| self.building(id))
                .filter(|b| b.owner == owner && b.phase == ConstructionPhase::Completed);
            let mut members: Vec<_> = self.citizens.iter().filter(|c| c.owner == owner && c.job.is_combat()
                && c.work_orders.job && self.free_for_duty(c) && self.can_join_party(c)
                && matches!(c.task, CitizenTask::Idle | CitizenTask::PatrolDuty { .. } | CitizenTask::Fight { target: None, supporting: None, .. })
                && c.party.is_none_or(|p| town.orders.routes[p as usize].is_empty())).collect();
            let mut duty = BTreeMap::new();
            if let Some(b) = barracks {
                members.sort_unstable_by_key(|c| (!matches!(previous.get(&c.id), Some(PartyOrder::Defend(_))), c.id));
                let count = members.len().div_ceil(3).min(members.len().saturating_sub(1))
                    .min(usize::from(self.resources.careers.barracks_guards));
                let mut stations = Vec::new();
                let hi = b.origin + b.size - IVec3::ONE;
                for c in &members {
                    if stations.len() == count { break; }
                    let spot = self.topology.find_in_box(self.topology.region_of(c.cell_pos()), b.origin, hi, |p| {
                        self.terrain.is_dry_stand(p) && self.terrain.is_sheltered(p.x, p.y, p.z)
                            && self.terrain.has_roof(p) && !stations.contains(&p)
                    });
                    if let Some(p) = spot {
                        duty.insert(c.id, PartyOrder::Defend(center(p)));
                        stations.push(p);
                    }
                }
            }
            let home = self.player_camp(owner);
            let distance = f32::from(self.resources.careers.return_distance.get());
            for c in members {
                if duty.contains_key(&c.id) { continue; }
                let returning = matches!(previous.get(&c.id), Some(PartyOrder::Move(_)));
                let limit = if returning { 8.0 } else { distance };
                if (c.pos - home).with_y(0.0).length_squared() > limit * limit {
                    let goal = self.rally_cell(c).map(center).unwrap_or_else(|| home.to_array());
                    duty.insert(c.id, PartyOrder::Move(goal));
                }
            }
            let active = barracks.map(|b| b.id);
            let orders = &mut self.town_mut(owner).orders;
            orders.barracks = active;
            orders.duty = duty;
        }
    }

    //以当前执行的指令显示值勤和断路，避免把正常的驻防等待提示成卡路。
    pub fn duty_status(&self, c: &Citizen) -> Option<&'static str> {
        let (order, target) = self.current_order(c);
        if target.is_some() || order == PartyOrder::None { return None; }
        if c.path.is_empty() && matches!(c.task, CitizenTask::Fight { target: None, supporting: None, swing_timer } if swing_timer > 0.0)
            && let Some(goal) = self.order_destination(c, order, None)
            && goal.distance_squared(c.pos) > self.resources.vanilla.as_ref()?.constants.battle.arrival_sq {
            return Some(sh_assets::i18n::tr("sim.orders.march_blocked"));
        }
        if self.town(c.owner).orders.duty.get(&c.id) != Some(&order) { return None; }
        Some(sh_assets::i18n::tr(if matches!(order, PartyOrder::Defend(_)) { "sim.orders.on_watch" } else { "sim.orders.returning" }))
    }
}
