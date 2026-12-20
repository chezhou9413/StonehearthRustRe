use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use rayon::prelude::*;

use super::visits::{CareArea, stand};
use crate::nav::FAILED_TARGET_COOLDOWN_TICKS;
use crate::world_gameplay::standing_cell;
use crate::{AnimState, GameWorld, HostileUnit, SimEvent};

impl HostileUnit {
    //施法生效后继续播放收势，期间不再占用伤员。
    pub(in crate::world_gameplay) fn casting_heal(&self) -> bool {
        matches!(self.melee_pose, Some((AnimState::ClericCast, _)))
    }

    //撤退、目标失效和停战都要释放治疗路径，防御动作由自己的计时器结束。
    fn cancel_heal(&mut self) {
        if self.healing_target.take().is_some() {
            self.path.clear();
            self.repath_timer = 0.0;
        }
        if self.casting_heal() {
            self.melee_pose = None;
            self.attack_anim_timer = 0.0;
        }
    }
}

impl GameWorld {
    //牧师自己也属于友军，目标仍须存活且未满血。
    fn allied_patient(&self, caster: &HostileUnit, patient: &HostileUnit) -> bool {
        patient.hp > 0.0 && patient.hp < patient.max_hp
            && (caster.id == patient.id || self.enemy_allies(caster, patient))
    }

    //施法前段锁定原伤员。赶路途中按伤势、距离和驻地范围重新评价。
    fn enemy_patient(&self, caster: &HostileUnit, sight: f32, area: CareArea,
        nearby: &mut Vec<usize>) -> Option<usize> {
        let pos = Vec3::from_array(caster.pos);
        let rules = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.treatment_requires_rules_combat").constants.healing;
        let score = |p: &HostileUnit| {
            if !self.allied_patient(caster, p) { return None; }
            let at = Vec3::from_array(p.pos);
            let d2 = pos.floor().distance_squared(at.floor());
            if d2 > sight * sight { return None; }
            area.score(rules, d2, at, p.hp, p.max_hp)
        };
        if caster.casting_heal() {
            let j = self.spatial.battle_hostiles.get(caster.healing_target?)?;
            let p = &self.hostiles[j];
            score(p)?;
            return (!self.hostile_at_truce(p) && area.can_cast(&self.terrain, pos, p.pos.into())).then_some(j);
        }
        let blocked = self.enemy_memory.get(&caster.id).and_then(|m| m.blocked_patient);
        self.spatial.hostiles.query_radius(pos.floor(), sight, nearby);
        let mut current = None;
        let mut best = None;
        for &j in nearby.iter() {
            let p = &self.hostiles[j];
            let Some(value) = score(p) else { continue };
            let at = Vec3::from_array(p.pos);
            let rank = (-value, pos.distance_squared(at), p.id);
            let better = best.is_none_or(|(prev, _)| rank < prev);
            let keep = caster.healing_target == Some(p.id);
            if !keep && !better { continue; }
            if blocked.is_some_and(|(id, cell, until)| p.id == id && standing_cell(at) == cell && self.tick_count < until)
                && !area.can_cast(&self.terrain, pos, at) { continue; }
            if keep { current = Some((value, j)); }
            if better { best = Some((rank, j)); }
        }
        let ((negative, ..), j) = best?;
        if let Some((value, keep)) = current && -negative < value * rules.change_ratio { return Some(keep); }
        Some(j)
    }

    //各施法者独立选人，伤员离开可施法范围后才重新寻路。
    pub(crate) fn prepare_enemy_heals(&mut self, dt: f32, nearby: &mut Vec<usize>) {
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.treatment_needs_monster_template");
        let mut paths = Vec::new();
        for i in 0..self.hostiles.len() {
            let m = &self.hostiles[i];
            if m.hp <= 0.0 || m.panic.is_some()
                || (m.melee_pose.is_some() && (!m.casting_heal() || m.healing_target.is_none())) { continue; }
            let Some(spell) = m.tuning(data).and_then(|def| def.moves.healing(m.id)) else { continue };
            if self.hostile_at_truce(m) || m.raid_order(&self.towns).is_some_and(|(_, leaving, busy)| leaving || busy) {
                self.hostiles[i].cancel_heal();
                continue;
            }
            let zone = if m.raiding { None } else {
                m.target_story(&self.towns).and_then(|story| story.khan.guard_tier(m.id)).map(|tier| (m.spawn_pos.into(), data.orc_war.camps[&tier].leash))
            };
            let area = CareArea { range: spell.range, zone, travel: true };
            let Some(j) = self.enemy_patient(m, self.spatial.battle_sight[i], area, nearby) else {
                self.hostiles[i].cancel_heal();
                continue;
            };
            let p = &self.hostiles[j];
            let (id, at) = (p.id, Vec3::from_array(p.pos));
            let pos = Vec3::from_array(m.pos);
            let ready = area.can_cast(&self.terrain, pos, at);
            let approach = !ready && !m.path.back().is_some_and(|&cell| m.healing_target == Some(id)
                && area.can_cast(&self.terrain, stand(cell), at));
            let m = &mut self.hostiles[i];
            m.healing_target = Some(id);
            m.target_citizen = None;
            if approach {
                paths.push((i, area, standing_cell(pos), at));
            } else if ready {
                m.path.clear();
                let dir = at - pos;
                if dir.x != 0.0 || dir.z != 0.0 { m.yaw = dir.x.atan2(dir.z); }
                if !m.casting_heal() && m.attack_cd <= dt {
                    m.melee_pose = Some((AnimState::ClericCast, spell.clip.end));
                    m.attack_anim_timer = spell.clip.end + dt;
                    m.attack_cd = spell.cooldown.max(spell.clip.end) + dt;
                }
            }
        }
        if paths.is_empty() { return; }
        let results: Vec<_> = paths.par_iter().map(|&(i, area, start, at)| {
            (i, start, at, area.path(&self.terrain, start, at, true))
        }).collect();
        for (i, start, at, path) in results {
            let m = &mut self.hostiles[i];
            if let Some(cells) = path {
                m.path.clear();
                m.path.extend(cells.into_iter().skip_while(|&p| p == start));
            } else {
                let id = m.healing_target.expect_text("sim.world_gameplay.path_treatment_bound_wounded");
                self.enemy_memory.entry(m.id).or_default().blocked_patient =
                    Some((id, standing_cell(at), self.tick_count + FAILED_TARGET_COOLDOWN_TICKS));
                m.cancel_heal();
            }
        }
    }

    //同一步的伤害和移动全部结束后再确认双方存活、距离和视线，不能复活已阵亡的队员。
    pub(crate) fn finish_enemy_heals(&mut self, due: &[(usize, u32)]) {
        for &(i, id) in due {
            let caster = &self.hostiles[i];
            let Some(j) = self.spatial.battle_hostiles.get(id) else { continue };
            let p = &self.hostiles[j];
            if caster.hp <= 0.0 || !self.allied_patient(caster, p) { continue; }
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.treatment_needs_monster_template");
            let spell = caster.tuning(data).and_then(|def| def.moves.healing(caster.id)).expect_text("sim.world_gameplay.s_lack_therapeutic_action_part");
            let area = CareArea { range: spell.range, zone: None, travel: false };
            let pos = Vec3::from_array(p.pos);
            if !area.can_cast(&self.terrain, caster.pos.into(), pos) { continue; }
            let amount = p.received_healing(&self.resources, spell.amount);
            self.hostiles[j].hp += amount;
            self.events.push(SimEvent::EnemyHealed { id, pos, amount });
        }
    }
}
