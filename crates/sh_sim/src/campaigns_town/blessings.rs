use crate::buffs::{BuffKind, CheerDay};
use crate::{Citizen, CitizenRace, GameWorld, KingdomKind, ResourceCatalog};

impl BuffKind {
    //神龛加值与居民一起保存，即使切换了内容包也能撤回原来的数值。
    fn shrine_gain(self) -> Option<[u8; 3]> {
        match self {
            Self::DeityBlessing(gain) | Self::WolfBlessing(gain) => Some(gain),
            _ => None,
        }
    }

    //祝福图标使用生效增益的资源，不借用神龛家具缩略图。
    pub fn town_bonus_icon(self, resources: &ResourceCatalog) -> &str {
        let rules = resources.town_bonuses();
        match self {
            Self::DeityBlessing(_) => &rules.deity.icon,
            Self::WolfBlessing(_) => &rules.wolf.as_ref().expect("苍狼祝福需要北方联盟定义").icon,
            Self::Cheer(day) => &rules.day(day).icon,
            _ => unreachable!("非城镇增益没有祝福图标"),
        }
    }

    //公告和城镇概览按当前定义说明具体收益。
    pub fn town_bonus_description(self, resources: &ResourceCatalog) -> String {
        let r = resources.town_bonuses();
        let percent = |n: f32| format!("{:+.0}%", (n - 1.0) * 100.0);
        match self {
            Self::DeityBlessing(gain) | Self::WolfBlessing(gain) =>
                ["心智", "体魄", "精神"].into_iter().zip(gain)
                    .filter(|(_, value)| *value > 0).map(|(name, value)| format!("{name} +{value}"))
                    .collect::<Vec<_>>().join("，"),
            Self::Cheer(day) => match day {
                CheerDay::Peasant => format!("清晨在岗的工人移动速度 {}", percent(r.peasant_speed)),
                CheerDay::Racing => format!("居民移动速度 {}", percent(r.racing_speed)),
                CheerDay::Health => format!("意志充足的居民每 {:.0} 分钟恢复 {} 点生命", r.recovery.minutes, r.recovery.amount),
                CheerDay::Hero => format!("战斗职业移动速度 {}，勇气 {}，肌力 {}",
                    percent(r.hero_speed), percent(r.hero_courage), percent(r.hero_muscle)),
                CheerDay::Wisdom => format!("职业经验 {}", percent(r.wisdom_multiplier)),
                CheerDay::Muse => format!("工匠灵感 {:+}", r.muse_inspiration),
                CheerDay::Jungle => format!("植物生长速度变为平时的 {} 倍", r.growth_multiplier),
                CheerDay::Fast => format!("每 {} 分钟恢复饱食", r.fast_minutes),
                CheerDay::Vigil => format!("每 {} 分钟消除困意", r.vigil_minutes),
                CheerDay::Poultry => format!("领地内每 {} 至 {} 分钟会出现波约鸟", r.poultry_minutes[0], r.poultry_minutes[1]),
            },
            _ => unreachable!("非城镇增益没有祝福说明"),
        }
    }
}

impl Citizen {
    //远征名册只带走个人属性，职业成长和居民自身的天赋不受影响。
    pub(crate) fn unblessed_attributes(&self) -> [u8; 3] {
        let mut values = [self.mind, self.body, self.spirit];
        for gain in self.buffs.active.iter().filter_map(|b| b.kind.shrine_gain()) {
            for (v, amount) in values.iter_mut().zip(gain) { *v -= amount; }
        }
        values
    }

    //先撤销原城实际给予的加值，再一次性重算移速和生命上限，避免换城时重复回血。
    pub(crate) fn sync_shrine(&mut self, desired: Option<BuffKind>, resources: &ResourceCatalog, stamina: f32) {
        if self.race == CitizenRace::Construct { return; }
        self.replace_shrine(desired);
        //两城可能拥有相同的神龛，但使用不同的王国职业表。
        self.refresh_health_limit(resources, stamina);
    }

    //只有神龛效果变化时才撤销和重新应用基础属性。
    fn replace_shrine(&mut self, desired: Option<BuffKind>) {
        let current = self.buffs.active.iter().find(|b| b.kind.shrine_gain().is_some());
        if current.map(|b| b.kind) == desired { return; }
        let base = self.unblessed_attributes();
        self.buffs.active.retain(|b| b.kind.shrine_gain().is_none());
        let mut values = base;
        if let Some(kind) = desired {
            let mut gain = kind.shrine_gain().expect("神龛祝福需要属性加值");
            for i in 0..3 {
                values[i] = base[i].saturating_add(gain[i]);
                gain[i] = values[i] - base[i];
            }
            let applied = if matches!(kind, BuffKind::WolfBlessing(_)) {
                BuffKind::WolfBlessing(gain)
            } else { BuffKind::DeityBlessing(gain) };
            self.buffs.apply(applied, f32::MAX, 0);
        }
        let old_body = self.body;
        [self.mind, self.body, self.spirit] = values;
        if self.body != old_body {
            self.move_speed = crate::embark::RosterMember::move_speed_for_body(self.body);
        }
    }
}

impl GameWorld {
    //三国共用神明路线，只有北方联盟的勇武路线提供苍狼祝福。
    pub fn shrine_blessing(&self, owner: u8) -> Option<BuffKind> {
        if let Some(shrine) = self.custom_shrine(owner) {
            return (shrine.attributes != [0; 3]).then_some(BuffKind::DeityBlessing(shrine.attributes));
        }
        match self.town(owner).town_progression.tier3_shrine {
            Some(0) => Some(BuffKind::DeityBlessing(self.resources.town_bonuses().deity.attributes)),
            Some(2) if self.player_kingdom(owner) == KingdomKind::NorthernAlliance =>
                self.resources.town_bonuses().wolf.as_ref().map(|wolf| BuffKind::WolfBlessing(wolf.attributes)),
            _ => None,
        }
    }

    //只在晋升、载入和内容包变动时刷新全城，平时由居民入城事件处理。
    pub(crate) fn sync_town_shrine(&mut self, owner: u8) {
        let blessing = self.shrine_blessing(owner);
        for i in 0..self.citizens.len() {
            if self.citizens[i].owner != owner { continue; }
            let stamina = self.job_benefits(&self.citizens[i]).battle.stamina;
            self.citizens[i].sync_shrine(blessing, &self.resources, stamina);
        }
    }
}
