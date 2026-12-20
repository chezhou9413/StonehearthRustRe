use glam::Vec3;
use sh_assets::{abilities::{Aim, Skill, Target}, native::abi};
use crate::{CitizenTask, GameWorld, HostileUnit, MonsterKind, world_gameplay::{combat_sight, in_order_area}};
use super::Unit;

impl GameWorld {
    //只向本城提供当前可见的敌人，停战阵营和不可直接攻击的剧情主体除外。
    pub fn mod_enemy_visible(&self, owner: u8, m: &HostileUnit) -> bool {
        m.hp > 0.0 && m.kind != MonsterKind::TitanGary && !self.hostile_at_truce(m) && self.hostile_in_view(m)
            && self.citizens.iter().any(|c| c.owner == owner && !c.is_incapacitated()
                && !self.on_expedition(c) && self.sees_opponent(c, Vec3::from_array(m.pos)))
    }

    //主动操作与自动施放共享准入判断，不能中断已经出手的攻击或正在进行的生产。
    fn caster_ready(&self, i: usize, slot: usize) -> Result<(), i64> {
        let c = &self.citizens[i];
        let d = &self.resources.abilities.skills[slot];
        if c.job.alias(&self.resources) != d.job || c.job_level < d.min_level { return Err(abi::SKILL_ROLE); }
        if !d.races.is_empty() && !d.races.iter().any(|&r| c.race == crate::CitizenRace::from(r)) {
            return Err(abi::SKILL_ROLE);
        }
        if !matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::Idle)
            || c.hp <= 0.0 || c.is_incapacitated() || c.working_for.is_some() || c.promotion_order.is_some()
            || self.on_expedition(c) || self.campaigns.titan.snared(c.id) || c.carrying.is_some()
            || matches!(self.current_order(c).0, crate::PartyOrder::Move(_)) {
            return Err(abi::SKILL_UNAVAILABLE);
        }
        if self.mod_state.battle.wait(c.id, slot, self.tick_count) > 0 { return Err(abi::SKILL_COOLDOWN); }
        if c.attack_cd > 0.0 || c.attack_recovery > 0.0 { return Err(abi::SKILL_RECOVERY); }
        //协同技能在施术者脱离冷却后才检查本城是否已培养出对应的职业。
        if let Some((job, level)) = &d.partner {
            let partner = crate::JobId::by_alias(&self.resources, job).unwrap();
            if !self.citizens.iter().any(|p| p.owner == c.owner && p.job_levels_history[partner.index()] >= *level) {
                return Err(abi::SKILL_ROLE);
            }
        }
        if self.mod_state.battle.units.get(&Unit::citizen(c.id).key()).is_some_and(|row|
            row.statuses.keys().any(|&n| self.resources.abilities.statuses[n].silence)) {
            return Err(abi::SKILL_SILENCED);
        }
        Ok(())
    }

    //目标的编号可以跨步保存，实际出手时重新核对阵营、距离和遮挡。
    fn skill_target(&self, i: usize, d: &Skill, target: Unit, manual: bool) -> Result<usize, i64> {
        let c = &self.citizens[i];
        let j = self.active_unit(target).ok_or(abi::SKILL_TARGET)?;
        if (d.target == Target::Enemy) != target.enemy || !target.enemy && self.citizens[j].owner != c.owner
            || manual && target.enemy && !self.hostile_in_view(&self.hostiles[j])
            || d.target == Target::Caster && i != j { return Err(abi::SKILL_TARGET); }
        let pos = self.unit_pos(target, j);
        if c.pos.distance_squared(pos) > d.range * d.range { return Err(abi::SKILL_RANGE); }
        if (target.enemy && !self.sees_opponent(c, pos))
            || (!target.enemy && j != i && !combat_sight(&self.terrain, c.pos, pos)) {
            return Err(abi::SKILL_BLOCKED);
        }
        Ok(j)
    }

    //目标编号 0 表示当前交战对象或本人。
    pub fn plan_mod_skill(&self, owner: u8, actor: u32, slot: usize, id: u32) -> Result<Unit, i64> {
        let i = self.unit_index(Unit::citizen(actor)).filter(|&i| self.citizens[i].owner == owner)
            .ok_or(abi::SKILL_UNAVAILABLE)?;
        self.caster_ready(i, slot)?;
        let d = &self.resources.abilities.skills[slot];
        let unit = if d.target == Target::Enemy {
            Unit::hostile(if id == 0 { self.citizens[i].fighting_monster().ok_or(abi::SKILL_TARGET)? } else { id })
        } else { Unit::citizen(if id == 0 { actor } else { id }) };
        self.skill_target(i, d, unit, true)?;
        Ok(unit)
    }

    //只在已进入战斗且攻击恢复结束后选择技能。玩家指定攻击对象时不改选其他敌人。
    pub(crate) fn try_mod_skill(&mut self, i: usize, primary: usize, forced: bool, center: Vec3, radius: f32, defend: bool) -> bool {
        let c = &self.citizens[i];
        if c.attack_cd > 0.0 || c.attack_recovery > 0.0 { return false; }
        let book = &self.resources.abilities;
        let Some(slots) = book.tactics.get(c.job.alias(&self.resources)) else { return false };
        let mut chosen = None;
        let mut best = 0;
        let mut nearby = Vec::new();
        for &slot in slots {
            let d = &book.skills[slot];
            let ai = d.ai.as_ref().unwrap();
            let score = ai.priority_from.as_ref().map_or_else(|| i64::from(ai.priority.get()), |n| self.policy_number(c, n).unwrap_or(0));
            if score <= best || ai.caster_hp_at_most.is_some_and(|v| c.hp * 100.0 > c.max_hp * f32::from(v))
                || self.caster_ready(i, slot).is_err() { continue; }
            let mut pick = None;
            let mut rank = (f32::INFINITY, u32::MAX);
            let mut consider = |unit: Unit, hp: f32, max: f32, pos: Vec3| {
                if ai.target_hp_at_most.is_some_and(|v| hp * 100.0 > max * f32::from(v))
                    || (d.heal > 0.0 && hp >= max && d.applied.is_empty() && d.removed.is_empty())
                    || ai.avoid_refresh && !d.applied.is_empty() && d.applied.iter()
                        .all(|&s| self.mod_state.battle.status(unit, s, self.tick_count).0 > 0) { return; }
                let value = if ai.aim == Aim::Weakest { hp / max.max(1.0) } else { c.pos.distance_squared(pos) };
                if (value, unit.id) >= rank || self.skill_target(i, d, unit, false).is_err() { return; }
                rank = (value, unit.id);
                pick = Some(unit);
            };
            match d.target {
                Target::Caster => consider(Unit::citizen(c.id), c.hp, c.max_hp, c.pos),
                Target::Ally => {
                    for ally in self.citizens.iter().filter(|a| a.owner == c.owner) {
                        consider(Unit::citizen(ally.id), ally.hp, ally.max_hp, ally.pos);
                    }
                }
                Target::Enemy if forced || ai.aim == Aim::Current => {
                    let m = &self.hostiles[primary];
                    consider(Unit::hostile(m.id), m.hp, m.max_hp, Vec3::from_array(m.pos));
                }
                Target::Enemy => {
                    nearby.clear();
                    self.spatial.hostiles.query_radius(c.pos, d.range, &mut nearby);
                    for &j in &nearby {
                        let m = &self.hostiles[j];
                        let pos = Vec3::from_array(m.pos);
                        if j == primary || in_order_area(center, radius, defend, pos, 0.0) {
                            consider(Unit::hostile(m.id), m.hp, m.max_hp, pos);
                        }
                    }
                }
            }
            if let Some(unit) = pick { chosen = Some((slot, unit)); best = score; }
        }
        let Some((slot, unit)) = chosen else { return false };
        self.cast_mod_skill(i, slot, unit, true);
        true
    }
}
