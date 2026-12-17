use std::collections::BTreeMap;

use glam::Vec3;

use super::{CitizenTask, CombatStance, CombatTarget, GameWorld};

impl GameWorld {
    //全员完成本轮索敌后再找接应者。只登记正在迎战的队员，打猎和支援本身不会招来其他人。
    pub(super) fn join_party_combat(&mut self, available: &[usize], truce: &[u32], dt: f32) {
        if available.is_empty() { return; }
        let rules = self.resources.vanilla.as_ref().expect("战斗支援需要职业规则").constants.battle;
        let mut engaged = BTreeMap::<_, Vec<(u32, Vec3)>>::new();
        for ally in &self.citizens {
            let (Some(party), Some(enemy)) = (ally.party, ally.fighting_monster()) else { continue };
            if ally.is_incapacitated() { continue; }
            let Some(j) = self.spatial.battle_hostiles.get(enemy) else { continue };
            if self.spatial.battle_menace[j] < rules.min_menace
                || self.combat_target_position(CombatTarget::Monster(enemy), truce, ally.pos).is_none() { continue; }
            let region = self.topology.region_of(ally.cell_pos());
            if region != 0 {
                engaged.entry((ally.owner, party, region)).or_default().push((ally.id, ally.pos));
            }
        }

        for &i in available {
            let c = &self.citizens[i];
            let previous = match c.task {
                CitizenTask::Fight { supporting, .. } => supporting,
                _ => None,
            };
            let nearest = c.party.and_then(|party| {
                if !self.job_work(c).is_combat || self.combat_stance(c) != CombatStance::Aggressive
                    || !self.free_for_duty(c) || c.is_combat_anim_locked() { return None; }
                let region = self.topology.region_of(c.cell_pos());
                let allies = engaged.get(&(c.owner, party, region))?;
                allies.iter().map(|&(id, pos)| (id, pos, c.pos.distance_squared(pos)))
                    .min_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(&b.0)))
            });
            //起步和停步使用不同的距离，避免跟随移动队友时在同一格反复切换任务。
            if let Some((id, pos, distance_sq)) = nearest
                && distance_sq > if previous == Some(id) { rules.join_stop_sq } else { rules.join_combat_sq }
            {
                if previous != Some(id) {
                    self.begin_fighter_task(i, None);
                    if let CitizenTask::Fight { supporting, .. } = &mut self.citizens[i].task {
                        *supporting = Some(id);
                    }
                }
                self.move_fighter(i, pos, dt, None);
            } else if previous.is_some() {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
    }
}
