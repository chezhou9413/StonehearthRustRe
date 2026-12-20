use crate::{AnimState, Citizen, CitizenTask, GameWorld, PartyOrder, buffs::BuffKind};
use glam::IVec3;
use sh_assets::vanilla::medicine::CompelledPanic;
use std::collections::VecDeque;

impl GameWorld {
    //状态按编号排序，免疫恐慌时即使仍在受到伤害也不强迫移动。
    pub(in crate::world_gameplay) fn condition_panic_rule(&self, c: &Citizen) -> Option<CompelledPanic> {
        if c.buffs.conditions.is_empty() { return None; }
        let mut rule = None;
        for (def, _, _) in c.conditions(&self.resources) {
            if def.cannot_panic { return None; }
            rule = rule.or(def.compelled_panic);
        }
        rule
    }

    //围绕当前位置选点，沿途逐格检查台阶和墙角，不进入敌人索敌或仇恨结算。
    fn compelled_route(&mut self, start: IVec3, radius: [u8; 2]) -> Option<VecDeque<IVec3>> {
        let [min, max] = radius.map(i32::from);
        for goal in self.placement_cells(start, min, max) {
            let delta = goal - start;
            if delta.length_squared() > max * max { continue; }
            if let Some(path) = super::direct_route(&self.terrain, start, delta.as_vec3(), (min * min - 1) as f32)
                && let Some(&end) = path.back()
                && !self.terrain.is_ladder(end.x, end.y, end.z)
                && !self.terrain.is_portal(end.x, end.y, end.z) {
                return Some(path);
            }
        }
        None
    }

    //只在前一段动作结束时重选。找到可执行的动作后才释放工作预约和手持物。
    pub(super) fn continue_condition_panic(&mut self, i: usize, rule: CompelledPanic) -> bool {
        let c = &self.citizens[i];
        if c.hp <= 0.0 || c.is_incapacitated() || c.golem.is_some() || self.on_expedition(c)
            || c.attack_cd > 0.0 || c.attack_recovery > 0.0 || self.current_order(c).0 != PartyOrder::None
            || c.buffs.has(BuffKind::Furious) || c.buffs.has(BuffKind::Lightning)
            || self.town(c.owner).town_alert && c.responds_to_alert(self)
            || matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::ClericCare { .. } | CitizenTask::Rescue { .. }
                | CitizenTask::Teleport { .. } | CitizenTask::DepartTown { .. } | CitizenTask::Promoting { .. }
                | CitizenTask::CollectTool(_) | CitizenTask::AwaitExit { .. }) { return false; }
        let Some(start) = self.departure_cell(i) else { return false };
        let can_cower = rule.cower > 0 && !self.terrain.is_ladder(start.x, start.y, start.z);
        let continuing = matches!(c.task, CitizenTask::Panic { threat: 0, .. });
        if continuing {
            if !c.path.is_empty() { return true; }
            let panic = self.resources.vanilla.as_ref().unwrap().constants.battle.panic;
            if can_cower && c.anim_state == AnimState::Cower && c.anim_time < f32::from(rule.loops) * panic.cower_loop_seconds {
                return true;
            }
        }
        let total = u32::from(rule.wander) + u32::from(rule.cower);
        let wander = rule.wander > 0 && (!can_cower || self.next_rand_u32() % total < u32::from(rule.wander));
        let route = if wander { self.compelled_route(start, rule.radius) } else { None };
        if route.is_none() && !can_cower { return false; }
        if !continuing {
            crate::scheduler::interrupt_citizen_task(self, i, false);
            crate::survival_tasks::drop_held_item_now(self, i);
        }
        let c = &mut self.citizens[i];
        c.task = CitizenTask::Panic { threat: 0, cower: route.is_none() };
        if let Some(route) = route {
            c.path = route;
            c.set_anim(AnimState::Panic, true);
        } else {
            c.set_anim(AnimState::Cower, true);
        }
        true
    }
}
