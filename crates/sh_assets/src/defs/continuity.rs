use super::{CatalogKeys, ResourceCatalog, ResourceId};
use crate::error::AssetError;
use serde::{Deserialize, Serialize};

//只锁定实物身份、词条抽取和扩展单位编号所依赖的数据，名称和图标可单独汉化。
#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Identities {
    items: Vec<u64>,
    units: Vec<(String, u64)>,
}

//和联机摘要采用相同的确定性字节序列，不涉及进程内地址。
fn stamp(value: &impl Serialize) -> crate::error::Result<u64> {
    let bytes = serde_json::to_vec(value).map_err(|e| AssetError::Definition(format!("无法编码物品或单位标识，{e}")))?;
    Ok(crate::native::stamp(0xcbf29ce484222325, &bytes))
}

impl Identities {
    //所有目录绑定完成后仅计算一次，存档时直接复制摘要。
    pub(crate) fn compile(r: &ResourceCatalog) -> crate::error::Result<Self> {
        let mut out = Self::default();
        out.items.reserve(r.len());
        for item in &r.items {
            let m = &item.meta;
            let roll = r.modifiers.affixes.get(item.id).map(|p| (p.seed, p.counts, &p.entries));
            out.items.push(stamp(&(item.tracked_object, m.equipment.as_ref().map(|e| &e.slot),
                m.furniture.is_some(), m.storage.is_some(), m.food.is_some(), m.siege_gizmo.is_some(), roll))?);
        }
        if let Some(v) = &r.vanilla {
            for unit in &v.monsters_gm.mod_monsters {
                out.units.push((unit.entity.clone(), stamp(unit)?));
            }
            for unit in &v.monsters_gm.mod_critters {
                out.units.push((unit.entity.clone(), stamp(unit)?));
            }
        }
        Ok(out)
    }
}

impl CatalogKeys {
    //旧目录已经是新目录的前缀时直接使用现成资源，不重复解析资源包。
    pub fn saved_item_order(&self, r: &ResourceCatalog) -> Option<Vec<String>> {
        (!self.resources.iter().map(|(_, uri)| uri).eq(r.items.iter().take(self.resources.len()).map(|item| &item.uri)))
            .then(|| self.resources.iter().map(|(_, uri)| uri.clone()).collect())
    }

    //即使物品 URI 没变，也不能把已落地的装备解释为另一组词条。
    pub(super) fn check_identities(&self, r: &ResourceCatalog) -> Result<(), String> {
        let old = &self.identities;
        let new = &r.identities;
        if old.items.len() != self.resources.len() || new.items.len() != r.len() {
            return Err("物品身份记录与目录长度不一致".into());
        }
        for (index, (key, uri)) in self.resources.iter().enumerate() {
            let Some(item) = r.items.get(index) else { return Err(format!("物品已移除，{uri}")); };
            if &item.uri != uri || &item.key != key {
                return Err(format!("物品编号 {index} 原为 {uri}（{key}），现在为 {}（{}）", item.uri, item.key));
            }
            if old.items[index] != new.items[index] {
                return Err(format!("{uri} 的物品类型、实物身份或词条规则发生变化"));
            }
        }
        for (index, row) in old.units.iter().enumerate() {
            if new.units.get(index) != Some(row) {
                return Err(format!("扩展单位 {} 的顺序或战斗定义发生变化", row.0));
            }
        }
        Ok(())
    }

    //只在读档追加物品时剔除新编号再比较。既有交易条款、燃料用量和建筑材料必须完全匹配。
    pub(super) fn compatible_shops(&self, r: &ResourceCatalog) -> bool {
        let old = |id: &ResourceId| usize::from(id.0) < self.resources.len();
        let mut current = r.encounters.clone();
        current.scrolls.retain(|k, _| old(k));
        for shop in current.merchants.values_mut() {
            shop.offers.retain(|(id, _, _)| old(id));
            if let Some(buys) = &mut shop.buys { buys.retain(old); }
            for wanted in &mut shop.wanted { wanted.items.retain(old); }
            for offer in &mut shop.exclusive_offers {
                offer.items.retain(old);
                if let Ok(n) = u16::try_from(offer.items.len()) && let Some(limit) = std::num::NonZeroU16::new(n) {
                    offer.max_unique = offer.max_unique.min(limit);
                }
            }
        }
        self.encounters == current
    }

    pub(super) fn compatible_fuels(&self, r: &ResourceCatalog) -> bool {
        let mut current = r.fuels.clone();
        current.retain(|k, rule| {
            rule.units.retain(|id, _| usize::from(id.0) < self.resources.len());
            usize::from(k.0) < self.resources.len()
        });
        self.fuels == current
    }
}
