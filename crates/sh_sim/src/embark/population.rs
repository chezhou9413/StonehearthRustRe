use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use sh_assets::vanilla::{VanillaData, VanillaTraitDef, crops_ecology::AttrDistribution};

use super::{CitizenGender, EmbarkConfig, KingdomKind, TraitId};

//开局名册和世界内的居民生成都以同一份王国配置为准。
pub(crate) fn distribution(kingdom: KingdomKind, vanilla: Option<&VanillaData>) -> AttrDistribution {
    if let Some(data) = vanilla {
        return data.ecology.kingdoms[kingdom as usize].attr_dist;
    }
    let mut d = AttrDistribution::default();
    match kingdom {
        KingdomKind::Ascendancy => d.spirit_min = 2,
        KingdomKind::RayyasChildren => d.mind_min = 2,
        KingdomKind::NorthernAlliance => d.body_min = 2,
    }
    d
}

//先给各属性保底，再完整分配额外点数，达到上限的属性立刻退出候选。
pub(crate) fn roll_attributes(d: AttrDistribution, mut random: impl FnMut() -> u32) -> (u8, u8, u8) {
    let mut points = [d.mind_min, d.body_min, d.spirit_min];
    let caps = [d.mind_max, d.body_max, d.spirit_max];
    let pool = u32::from(d.allocated_min)
        + random() % (u32::from(d.allocated_max.saturating_sub(d.allocated_min)) + 1);
    let mut available = [0usize; 3];
    let mut len = 0;
    for i in 0..3 {
        if points[i] < caps[i] {
            available[len] = i;
            len += 1;
        }
    }
    for _ in 0..pool {
        if len == 0 { break; }
        let position = random() as usize % len;
        let choice = available[position];
        points[choice] += 1;
        if points[choice] == caps[choice] {
            len -= 1;
            available[position] = available[len];
        }
    }
    (points[0], points[1], points[2])
}

//同组特质只取一个。显式互斥表在任一方向命中都要排除。
pub(super) fn compatible(first: &VanillaTraitDef, next: &VanillaTraitDef) -> bool {
    first.uri != next.uri
        && (first.group.is_empty() || first.group != next.group)
        && !first.excludes.contains(&next.uri)
        && !next.excludes.contains(&first.uri)
}

impl crate::Citizen {
    //手动添加特性时，与随机生成共用同组和双向互斥规则。
    pub fn trait_conflict(&self, data: &VanillaData, next: &VanillaTraitDef) -> Option<&'static str> {
        if self.race == crate::CitizenRace::Construct { return Some(lang::tr("sim.embark.stone_assistant_doesn_t_have")); }
        if self.has_trait_uri(&next.uri) { return Some(lang::tr("sim.embark.possessed")); }
        let gender = if self.gender == CitizenGender::Female { "female" } else { "male" };
        if next.gender.as_deref().is_some_and(|g| g != gender) { return Some(lang::tr("sim.embark.gender_mismatch")); }
        let mut current = self.traits.iter().map(|t| t.uri()).chain(self.extra_traits.iter().map(String::as_str));
        if current.any(|uri| data.traits_thoughts.get_trait(uri).is_some_and(|old| !compatible(old, next))) {
            return Some(lang::tr("sim.embark.s_against_existing_features"));
        }
        None
    }
}

//先抽特质组再抽成员。不符合性别和互斥条件时移除该候选，重新参与组间抽取。
fn pick_trait<'a>(
    all: &'a [VanillaTraitDef], gender: &str, embarking: bool, first: Option<&VanillaTraitDef>,
    used: Option<&std::collections::HashSet<String>>, random: &mut impl FnMut() -> u32,
) -> Option<&'a VanillaTraitDef> {
    let mut groups: BTreeMap<&str, Vec<&VanillaTraitDef>> = BTreeMap::new();
    for t in all {
        if t.assignment_only || used.is_some_and(|s| s.contains(&t.uri)) { continue; }
        let key = if t.group.is_empty() { &t.uri } else { &t.group };
        if first.is_some_and(|a| a.uri == t.uri || (!a.group.is_empty() && a.group == t.group)) { continue; }
        groups.entry(key).or_default().push(t);
    }
    while !groups.is_empty() {
        let i = (random() >> 8) as usize % groups.len();
        let (&key, group) = groups.iter_mut().nth(i)?;
        let item = group.swap_remove((random() >> 8) as usize % group.len());
        if !(embarking && item.immigration_only)
            && item.gender.as_deref().is_none_or(|req| req == gender)
            && first.is_none_or(|t| compatible(t, item)) {
            return Some(item);
        }
        if group.is_empty() { groups.remove(key); }
    }
    None
}

//区间 1 到 2 的整数高斯分布关于 1.5 对称，两个结果等概率。
pub(crate) fn roll_traits(
    gender: CitizenGender, vanilla: Option<&VanillaData>, primes: Option<&mut std::collections::HashSet<String>>,
    mut random: impl FnMut() -> u32,
) -> (Vec<TraitId>, Vec<String>) {
    let two = (random() >> 16) & 1 != 0;
    let Some(data) = vanilla else {
        let first = (random() >> 8) as usize % TraitId::ALL.len();
        let mut traits = vec![TraitId::ALL[first]];
        if two {
            let offset = 1 + (random() >> 8) as usize % (TraitId::ALL.len() - 1);
            traits.push(TraitId::ALL[(first + offset) % TraitId::ALL.len()]);
        }
        return (traits, Vec::new());
    };
    let gender = if gender == CitizenGender::Female { "female" } else { "male" };
    let all = &data.traits_thoughts.traits;
    let embarking = primes.is_some();
    let mut first = pick_trait(all, gender, embarking, None, primes.as_deref(), &mut random);
    if let Some(used) = primes {
        if first.is_none() && !used.is_empty() {
            used.clear();
            first = pick_trait(all, gender, true, None, None, &mut random);
        }
        if let Some(t) = first { used.insert(t.uri.clone()); }
    }
    let Some(first) = first else {
        log::warn!("{}", lang::trf("sim.embark.quality_table_applicable_candidates_population", &[format_args!("{gender}")]));
        return (Vec::new(), Vec::new());
    };
    let second = if two { pick_trait(all, gender, embarking, Some(first), None, &mut random) } else { None };
    let mut traits = Vec::new();
    let mut extra = Vec::new();
    for t in std::iter::once(first).chain(second) {
        if let Some(id) = TraitId::ALL.into_iter().find(|id| id.uri() == t.uri) {
            traits.push(id);
        } else {
            extra.push(t.uri.clone());
        }
    }
    (traits, extra)
}

//同类职业偏好只保留一项，原有特质全部被移除时使用王国指定的保底特质。
pub(crate) fn adapt_traits(data: &VanillaData, origin: u8, traits: &mut Vec<TraitId>, extra: &mut Vec<String>) {
    let Some(rules) = &data.kingdoms[origin as usize].customs else { return };
    let mut kept = Vec::new();
    for uri in traits.iter().map(|t| t.uri()).chain(extra.iter().map(String::as_str)) {
        if rules.remove.contains(uri) { continue; }
        let key = rules.replace.get(uri).map_or(uri, String::as_str);
        if !kept.iter().any(|s| s == key) { kept.push(key.to_owned()); }
    }
    if kept.is_empty() { kept.push(rules.if_empty.clone()); }
    traits.clear();
    extra.clear();
    for key in kept {
        if let Some(id) = TraitId::ALL.into_iter().find(|t| t.uri() == key) { traits.push(id); }
        else { extra.push(key); }
    }
}

impl EmbarkConfig {
    //开拓者的第一项特质在当前名册中尽量不重复。
    pub(super) fn starting_traits(
        &mut self, gender: CitizenGender, vanilla: Option<&VanillaData>,
    ) -> (Vec<TraitId>, Vec<String>) {
        let mut primes = std::mem::take(&mut self.prime_traits);
        let mut result = roll_traits(gender, vanilla, Some(&mut primes), || self.next_u32());
        if let (Some(data), Some(origin)) = (vanilla, self.kingdom_profile) {
            adapt_traits(data, origin, &mut result.0, &mut result.1);
        }
        self.prime_traits = primes;
        result
    }
}
