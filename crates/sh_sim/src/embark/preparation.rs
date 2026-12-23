use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use sh_assets::defs::{EmbarkEditor, ResourceCatalog};
use sh_assets::i18n as lang;
use sh_assets::vanilla::{LoadoutPackDef, VanillaData, VanillaTraitDef};

use super::{CitizenGender, RosterMember, TraitId, population};

//只替代选中的物资包，王国起始工具与远征队行李仍由各自的规则发放。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Supplies {
    pub items: BTreeMap<String, u32>,
    pub gold: u32,
}

impl Supplies {
    //同种物品合并显示，存档和联机使用物品目录里的稳定标识。
    pub fn from_pack(pack: &LoadoutPackDef, resources: &ResourceCatalog) -> Self {
        let mut items = BTreeMap::new();
        for entry in &pack.items {
            if let Some(id) = entry.resource {
                *items.entry(resources.get(id).key.clone()).or_default() += entry.amount as u32;
            }
        }
        Self { items, gold: pack.starting_gold() }
    }

    //确认物资前核对房主启用的额度和目录，禁止用别名重复申报。
    pub fn valid(&self, resources: &ResourceCatalog) -> bool {
        let Some(rules) = resources.embark_editor else { return false };
        self.gold <= rules.max_gold && self.items.len() <= rules.max_items as usize
            && self.items.values().map(|&n| u64::from(n)).sum::<u64>() <= u64::from(rules.max_items)
            && self.items.iter().all(|(key, &n)| n > 0 && resources.find(key).is_some_and(|id| resources.get(id).key == *key))
    }
}

//客机只传可编辑的基础属性和特性标识，职业与装备仍由房主决定。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct MemberChoices {
    stats: [u8; 3],
    traits: Vec<String>,
}

impl RosterMember {
    //内置特性与模组特性共用稳定标识。
    pub fn trait_keys(&self) -> impl Iterator<Item = &str> {
        self.traits.iter().map(|t| t.uri()).chain(self.extra_traits.iter().map(String::as_str))
    }

    //开局不提供移民专属、指定分配或与当前性别冲突的特性。
    pub fn can_choose(&self, entry: &VanillaTraitDef) -> bool {
        let gender = if self.gender == CitizenGender::Female { "female" } else { "male" };
        !entry.immigration_only && !entry.assignment_only && entry.gender.as_deref().is_none_or(|s| s == gender)
    }

    //编辑器与客机落营共用同组及双向互斥规则。
    pub fn can_add_trait(&self, data: &VanillaData, entry: &VanillaTraitDef, rules: EmbarkEditor) -> bool {
        self.traits.len() + self.extra_traits.len() < rules.max_traits as usize
            && self.can_choose(entry)
            && self.trait_keys().all(|uri| data.traits_thoughts.get_trait(uri)
                .is_some_and(|other| population::compatible(other, entry)))
    }

    //特性保持原有两类存储，基础特性继续参与职业与行为判断。
    pub fn toggle_trait(&mut self, key: &str) {
        if let Some(id) = TraitId::ALL.into_iter().find(|t| t.uri() == key) {
            if let Some(i) = self.traits.iter().position(|&t| t == id) { self.traits.remove(i); }
            else { self.traits.push(id); }
        } else if let Some(i) = self.extra_traits.iter().position(|t| t == key) {
            self.extra_traits.remove(i);
        } else {
            self.extra_traits.push(key.to_owned());
        }
    }

    //切换性别或种族后重新检查已有特性，避免提交与新造型不相容的组合。
    pub fn valid_choices(&self, data: &VanillaData, rules: EmbarkEditor) -> bool {
        let stats = [self.mind, self.body, self.spirit];
        stats.iter().all(|n| (1..=6).contains(n))
            && self.trait_keys().count() <= rules.max_traits as usize
            && self.trait_keys().enumerate().all(|(i, key)| {
                let Some(entry) = data.traits_thoughts.get_trait(key) else { return false };
                self.can_choose(entry) && self.trait_keys().take(i).all(|other|
                    data.traits_thoughts.get_trait(other).is_some_and(|t| population::compatible(t, entry)))
            })
    }

    //仅对手动确认过的成员覆盖重掷结果。
    pub(super) fn choices(&self) -> Option<MemberChoices> {
        self.prepared.then(|| MemberChoices {
            stats: [self.mind, self.body, self.spirit],
            traits: self.trait_keys().map(str::to_owned).collect(),
        })
    }

    //先验证完整选择再让队伍进入地图。
    pub(super) fn apply_choices(&mut self, choices: MemberChoices, data: &VanillaData, rules: Option<EmbarkEditor>) -> Result<(), &'static str> {
        let error = lang::tr("sim.embark.s_match_opening_quality");
        let rules = rules.ok_or(error)?;
        if !choices.stats.iter().all(|n| (1..=6).contains(n)) || choices.traits.len() > rules.max_traits as usize {
            return Err(error);
        }
        self.traits.clear();
        self.extra_traits.clear();
        for key in choices.traits {
            let entry = data.traits_thoughts.get_trait(&key).ok_or(error)?;
            if !self.can_add_trait(data, entry, rules) { return Err(error); }
            self.toggle_trait(&key);
        }
        [self.mind, self.body, self.spirit] = choices.stats;
        Ok(())
    }
}
