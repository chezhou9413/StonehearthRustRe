use sh_assets::{abilities::{Skill, Spread, Visual}, native::{Point, abi}};
use crate::{GameWorld, SimEvent, CombatEffect, AnimState, world_gameplay::combat_sight};
use super::{Notice, Unit};

impl GameWorld {
    //命令在权威端提交时再确认目标仍可用，避免同一批技能重复击杀。
    pub fn perform_mod_skill(&mut self, owner: u8, actor: u32, slot: usize, target: Unit) -> bool {
        if self.plan_mod_skill(owner, actor, slot, target.id) != Ok(target) { return false; }
        let i = self.unit_index(Unit::citizen(actor)).unwrap();
        self.cast_mod_skill(i, slot, target, false);
        true
    }

    //效果在当前固定步命中。恢复期使用战斗公共计时，技能另有独立冷却。
    pub(super) fn cast_mod_skill(&mut self, i: usize, slot: usize, target: Unit, automatic: bool) {
        let resources = self.resources.clone();
        let d = &resources.abilities.skills[slot];
        let j = self.unit_index(target).unwrap();
        let pos = self.unit_pos(target, j);
        let damage = if d.attack_scale == 0.0 { d.damage } else {
            d.damage + d.attack_scale * self.attack_power(&self.citizens[i])
        };
        let damage = if d.muscle_bonus {
            let c = &self.citizens[i];
            let rule = &resources.vanilla.as_ref().unwrap().constants.battle;
            damage * (1.0 + self.job_benefits(c).battle.damage + c.buffs.temper_damage())
                + c.muscle(self) * rule.muscle_factor + rule.muscle_base
        } else { damage };
        let c = &mut self.citizens[i];
        let (actor, owner, from) = (c.id, c.owner, c.pos);
        let delta = pos - from;
        if delta.x != 0.0 || delta.z != 0.0 { c.yaw = delta.x.atan2(delta.z); }
        c.path.clear();
        c.attack_recovery = d.recovery_ticks.get() as f32 * crate::calendar::FIXED_TICK_DT;
        //瞄准类技能维持武器戒备，避免套用治疗动作和法杖效果。
        let pose = match d.visual {
            Visual::Aim => c.combat_idle_anim(),
            Visual::Cleave => AnimState::MeleeSpin,
            _ if d.summon.is_some() || d.spread.is_some() => AnimState::Roar,
            _ => AnimState::ClericCast,
        };
        c.set_anim(pose, true);
        let end = self.tick_count + u64::from(d.cooldown_ticks.get());
        let state = &mut self.mod_state.battle;
        state.units.entry(Unit::citizen(actor).key()).or_default().cooldowns.insert(slot, end);
        state.due = state.due.min(end);
        self.battle_changed();
        if !resources.native.hooks(Point::SkillCast).is_empty() {
            self.mod_state.notices.push(Notice {
                point: Point::SkillCast, subject: d.id.clone(), owner, actor, pos: pos.to_array(), input: target.id.into(),
                args: [target.kind().into(), u8::from(automatic).into(), d.cooldown_ticks.get().into(), d.radius.into()],
            });
        }
        if let Some(spread) = d.spread {
            let mut targets = Vec::new();
            for (k, m) in self.hostiles.iter().enumerate() {
                let delta = (glam::Vec3::from(m.pos) - pos).abs();
                if delta.x.max(delta.z) <= d.radius && delta.y <= 6.0 && self.active_unit(Unit::hostile(m.id)).is_some() {
                    targets.push(k);
                }
            }
            match spread {
                Spread::Mind => {
                    let limit = usize::from(self.citizens[i].condition_mind(&resources)).max(1);
                    if targets.iter().any(|&k| self.hostile_menace(&self.hostiles[k]) > 1.0) {
                        targets.retain(|&k| self.hostile_menace(&self.hostiles[k]) > 1.0);
                        targets.truncate(limit);
                    }
                }
                Spread::Spirit if d.projectile.is_some() => {
                    self.launch_skill_shots(i, slot, &targets, damage);
                    return;
                }
                Spread::Spirit => {
                    let count = self.citizens[i].condition_spirit(&resources);
                    let candidates = std::mem::take(&mut targets);
                    if candidates.is_empty() { return; }
                    for _ in 0..count { targets.push(candidates[self.next_rand_u32() as usize % candidates.len()]); }
                }
            }
            for k in targets {
                let m = &self.hostiles[k];
                if m.hp <= 0.0 { continue; }
                self.events.push(SimEvent::Combat(CombatEffect::Cast { from, to: m.pos.into() }));
                self.apply_skill_hit(owner, actor, d, Unit::hostile(m.id), k, damage);
            }
            return;
        }
        if d.projectile.is_some() {
            self.launch_skill_shots(i, slot, &[j], damage);
            return;
        }
        self.events.push(SimEvent::Combat(CombatEffect::Cast { from, to: pos }));
        if let Some(pack) = &d.summon { self.summon_pack(i, slot, target.id, pack); }
        self.apply_skill_hit(owner, actor, d, target, j, damage);
        if d.radius <= 0.0 { return; }
        //手动命令也能在战斗分桶更新前执行，范围覆盖按当前坐标判断。
        let count = if target.enemy { self.hostiles.len() } else { self.citizens.len() };
        let mut hits = 1usize;
        for k in 0..count {
            if d.target_limit.is_some_and(|limit| hits >= usize::from(limit.get())) { break; }
            if k == j { continue; }
            let unit = if target.enemy {
                Unit::hostile(self.hostiles[k].id)
            } else {
                let other = &self.citizens[k];
                if other.owner != owner { continue; }
                Unit::citizen(other.id)
            };
            let at = self.unit_pos(unit, k);
            if pos.distance_squared(at) > d.radius * d.radius || self.active_unit(unit).is_none()
                || !combat_sight(&self.terrain, pos, at) { continue; }
            self.apply_skill_hit(owner, actor, d, unit, k, damage);
            hits += 1;
        }
    }

    //一次命中先结算生命，再移除和施加状态。副目标沿用主目标的伤害口径。
    pub(crate) fn apply_skill_hit(&mut self, owner: u8, actor: u32, d: &Skill, unit: Unit, j: usize, damage: f32) {
        let pos = self.unit_pos(unit, j);
        if unit.enemy && damage > 0.0 {
            let armor = self.hostiles[j].armor * (1.0 - d.pierce);
            let amount = self.damage_after_armor(damage, armor, Some(0.0));
            let amount = self.monster_hit(j, actor, abi::HIT_SKILL, amount);
            if self.hostiles[j].hp > 0.0 && amount > 0.0 {
                *self.enemy_memory.entry(unit.id).or_default().aggro.entry(actor).or_default() += amount;
            }
        }
        if d.heal > 0.0 { self.mod_heal(unit, j, d.heal); }
        let visual = match d.visual {
            Visual::Fire => Some(CombatEffect::FireHit { pos }),
            Visual::Slow => Some(CombatEffect::SlowHit { pos }),
            Visual::Heal if d.heal == 0.0 => Some(CombatEffect::Heal { pos }),
            Visual::Cleave => Some(CombatEffect::Cleave { pos }),
            Visual::Impact => Some(CombatEffect::body_impact(pos)),
            _ => None,
        };
        if let Some(effect) = visual { self.events.push(SimEvent::Combat(effect)); }
        for &slot in &d.removed { self.set_mod_status(owner, actor, unit, slot, true); }
        for &slot in &d.applied { self.set_mod_status(owner, actor, unit, slot, false); }
    }
}
