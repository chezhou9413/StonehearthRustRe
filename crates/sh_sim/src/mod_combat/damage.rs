use sh_assets::native::{Point, abi};
use crate::{GameWorld, SimEvent, CombatEffect};
use super::{Active, Notice, Unit};

impl GameWorld {
    //同一方向的百分比按层相加，输出与承伤分开相乘，最低为零。
    fn status_factor(&self, unit: Unit, outgoing: bool) -> f32 {
        let Some(entry) = self.mod_state.battle.units.get(&unit.key()) else { return 1.0 };
        let pct = entry.statuses.iter().map(|(&slot, s)| {
            let def = &self.resources.abilities.statuses[slot];
            let modifier = if outgoing { def.dealt_pct } else { def.taken_pct };
            modifier as f32 * s.stacks as f32
        }).sum::<f32>();
        (1.0 + pct * 0.01).max(0.0)
    }

    //居民受到的伤害沿用原有 damage 补丁，附带来源和攻击类型。
    pub(crate) fn resident_hit(&mut self, ci: usize, source: u32, kind: u32, amount: f32) -> f32 {
        let c = &self.citizens[ci];
        let subject = c.job.alias(&self.resources);
        let factor = if matches!(kind, abi::HIT_MELEE | abi::HIT_PROJECTILE) {
            self.status_factor(Unit::hostile(source), true)
        } else { 1.0 };
        let net = amount * factor * self.status_factor(Unit::citizen(c.id), false);
        let mut call = c.mod_call(subject, f64::from(net));
        call.tick = self.tick_count;
        call.args = [c.hp.into(), source.into(), kind.into(), c.max_hp.into()];
        let damage = self.resources.native.numeric(Point::Damage, call, subject, |v| v)
            .clamp(0.0, f64::from(f32::MAX)) as f32;
        let actual = damage.min(c.hp.max(0.0));
        if !self.resources.native.hooks(Point::CombatHit).is_empty() {
            self.mod_state.notices.push(Notice { point: Point::CombatHit, subject: subject.to_owned(),
                owner: c.owner, actor: c.id, pos: c.pos.to_array(), input: actual.into(),
                args: [source.into(), kind.into(), abi::ENTITY_CITIZEN.into(), (c.hp - actual).max(0.0).into()] });
        }
        self.lose_citizen_health(ci, damage);
        if self.citizens[ci].hp == 0.0 { crate::survival_tasks::collapse(self, ci); }
        actual
    }

    //近战、箭矢、技能和持续伤害共享实际扣血与击杀归属。护甲只在上游计算一次。
    pub(crate) fn monster_hit(&mut self, j: usize, source: u32, kind: u32, amount: f32) -> f32 {
        let m = &self.hostiles[j];
        //同一步的后续命中不能改写已经结算的致命一击。
        if m.hp <= 0.0 { return 0.0; }
        let catalog = &self.resources.native;
        let mut damage = amount * m.buffs.trap_damage_multiplier() * self.status_factor(Unit::citizen(source), true)
            * self.status_factor(Unit::hostile(m.id), false);
        if (!catalog.hooks(Point::AttackDamage).is_empty() || !catalog.hooks(Point::CombatHit).is_empty())
            && let Some(i) = self.unit_index(Unit::citizen(source)) {
            let c = &self.citizens[i];
            let subject = c.job.alias(&self.resources);
            let mut call = c.mod_call(subject, damage.into());
            call.args = [m.id.into(), m.hp.into(), kind.into(), m.max_hp.into()];
            call.tick = self.tick_count;
            damage = catalog.numeric(Point::AttackDamage, call, subject, |v| v).clamp(0.0, f64::from(f32::MAX)) as f32;
            if !catalog.hooks(Point::CombatHit).is_empty() {
                self.mod_state.notices.push(Notice { point: Point::CombatHit, subject: subject.to_owned(),
                    owner: c.owner, actor: m.id, pos: m.pos, input: damage.min(m.hp.max(0.0)).into(),
                    args: [source.into(), kind.into(), abi::ENTITY_HOSTILE.into(), (m.hp - damage).max(0.0).into()] });
            }
        }
        let m = &mut self.hostiles[j];
        m.hp -= damage;
        if m.hp <= 0.0 { m.defeated_by = (source != 0).then_some(source); }
        if damage > 0.0 && kind != abi::HIT_PERIODIC && let Some(i) = self.citizens.index_of(source) {
            self.report_fight(i, j, false);
        }
        damage
    }

    //自定义治疗不能复活或越过最大生命值。
    pub(super) fn mod_heal(&mut self, target: Unit, i: usize, amount: f32) {
        let amount = if target.enemy { self.hostiles[i].received_healing(&self.resources, amount) } else { amount };
        let (hp, max) = if target.enemy {
            let m = &mut self.hostiles[i];
            (&mut m.hp, m.max_hp)
        } else {
            let c = &mut self.citizens[i];
            (&mut c.hp, c.max_hp)
        };
        if *hp >= max { return; }
        *hp = (*hp + amount).min(max);
        if !target.enemy && self.citizens[i].hp > self.citizens[i].max_hp * self.resources.sleep_rules().health.alert_ratio {
            self.clear_critical_alert(i);
        }
        self.events.push(SimEvent::Combat(CombatEffect::Heal { pos: self.unit_pos(target, i) }));
    }

    //周期伤害直接进入扣血阶段，不重复投掷护甲或格挡。
    pub(super) fn mod_pulse(&mut self, unit: Unit, i: usize, s: Active, pulse: sh_assets::abilities::Pulse) {
        if self.active_unit(unit).is_none() { return; }
        let stacks = s.stacks as f32;
        if !unit.enemy && (pulse.sleepiness != 0 || pulse.sleepiness_pct != 0) {
            let max = self.resources.sleep_rules().maximum;
            let delta = f32::from(pulse.sleepiness) + f32::from(pulse.sleepiness_pct) * max * 0.01;
            let c = &mut self.citizens[i];
            c.sleepiness = (c.sleepiness + delta * stacks).clamp(0.0, max);
        }
        let hp = if unit.enemy { self.hostiles[i].max_hp } else { self.citizens[i].max_hp };
        let current = if unit.enemy { self.hostiles[i].hp } else { self.citizens[i].hp };
        let amount = (pulse.hp as f32 + hp * f32::from(pulse.hp_pct) * 0.01) * stacks
            + current * f32::from(pulse.current_hp_pct) * 0.01;
        if amount == 0.0 { return; }
        if amount > 0.0 {
            self.mod_heal(unit, i, amount);
        } else if unit.enemy {
            let damage = self.monster_hit(i, s.source, abi::HIT_PERIODIC, -amount);
            if s.source != 0 { self.record_aggro(i, s.source, damage); }
        } else {
            self.resident_hit(i, s.source, abi::HIT_PERIODIC, -amount);
        }
    }
}
