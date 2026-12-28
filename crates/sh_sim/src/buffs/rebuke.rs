use super::{BuffKind, BuffSet, ResourceCatalog};
use crate::{HostileUnit, ResourceId, calendar::SIM_SECONDS_PER_HOUR};
use sh_assets::vanilla::items::Rebuke;

impl BuffSet {
    //效果随受击者保存，更换武器或施加者离场都不会改变已经生效的斥责。
    fn rebuke<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a Rebuke> {
        self.active.iter().find_map(|b| match b.kind {
            BuffKind::Rebuke(id) => resources.get(id).meta.equipment.as_ref()?.rebuke.as_ref(),
            _ => None,
        })
    }
}

impl HostileUnit {
    //同种武器效果只刷新持续时间，较弱的效果不覆盖较强的效果。
    pub(crate) fn weapon_hit_effect(&mut self, resources: &ResourceCatalog, attacker: u32,
        rule: sh_assets::vanilla::items::WeaponHit) {
        use sh_assets::vanilla::items::HitEffect;
        if self.tuning(resources.vanilla.as_ref().unwrap()).is_some_and(|d| d.moves.siege_object) { return; }
        let duration = rule.minutes * SIM_SECONDS_PER_HOUR / 60.0;
        let (kind, amount) = match rule.effect {
            HitEffect::Hamstring => (BuffKind::Hamstrung, rule.fraction),
            HitEffect::Bleed => (BuffKind::Bleeding, rule.fraction / duration),
            HitEffect::Demoralize => (BuffKind::Demoralized, rule.fraction),
        };
        if self.buffs.active.iter().any(|b| b.kind == kind && b.attribute_bonus > amount) { return; }
        self.buffs.apply_attribute(kind, duration, attacker, amount);
    }

    //按有效时长扣除生命，最后一帧只计算到流血结束。
    pub(crate) fn bleed_damage(&self, dt: f32) -> f32 {
        self.buffs.active.iter().find(|b| b.kind == BuffKind::Bleeding)
            .map_or(0.0, |b| self.max_hp * b.attribute_bonus * dt.min(b.remaining_secs))
    }

    //高阶斥责覆盖低阶，同级再次命中刷新时长。物种和攻城物体的豁免取自目标本身。
    pub fn rebuke_on_hit(&mut self, resources: &ResourceCatalog, attacker: u32, weapon: ResourceId, roll: f32) {
        let Some(rule) = resources.get(weapon).meta.equipment.as_ref().and_then(|item| item.rebuke.as_ref()) else { return };
        if self.hp <= 0.0 || roll >= rule.chance { return; }
        let Some(def) = self.tuning(resources.vanilla.as_ref().unwrap()) else { return };
        if rule.exclude_siege && def.moves.siege_object
            || def.moves.species.as_ref().is_some_and(|s| rule.excluded.contains(s))
            || self.buffs.rebuke(resources).is_some_and(|old| old.rank > rule.rank) { return; }
        self.buffs.active.retain(|b| !matches!(b.kind, BuffKind::Rebuke(_)));
        self.buffs.apply(BuffKind::Rebuke(weapon), rule.minutes * SIM_SECONDS_PER_HOUR / 60.0, attacker);
    }

    //受击和主动避险均采用当前勇气。
    pub fn effective_courage(&self, resources: &ResourceCatalog) -> f32 {
        let morale = self.buffs.active.iter().find(|b| b.kind == BuffKind::Demoralized)
            .map_or(1.0, |b| 1.0 - b.attribute_bonus);
        self.stats.courage * morale * self.buffs.rebuke(resources).map_or(1.0, |effect| effect.courage)
    }

    //先修正治疗量再受生命上限约束，避免满血附近获得额外减免。
    pub fn received_healing(&self, resources: &ResourceCatalog, amount: f32) -> f32 {
        let factor = self.buffs.rebuke(resources).map_or(1.0, |effect| effect.healing);
        (amount * factor).min((self.max_hp - self.hp).max(0.0))
    }
}
