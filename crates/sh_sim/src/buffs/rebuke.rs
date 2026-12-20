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
        self.stats.courage * self.buffs.rebuke(resources).map_or(1.0, |effect| effect.courage)
    }

    //先修正治疗量再受生命上限约束，避免满血附近获得额外减免。
    pub fn received_healing(&self, resources: &ResourceCatalog, amount: f32) -> f32 {
        let factor = self.buffs.rebuke(resources).map_or(1.0, |effect| effect.healing);
        (amount * factor).min((self.max_hp - self.hp).max(0.0))
    }
}
