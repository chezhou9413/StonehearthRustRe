use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    vanilla::materials::MaterialRegistry, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, num::NonZeroU16};

//一个工位使用独立的燃料仓，容量按实物件数计算。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Station {
    station: String,
    capacity: NonZeroU16,
    per_use: NonZeroU16,
    fuels: Vec<Source>,
}

//同一物品只能有一个燃值，材料和具体物品按相同规则校验。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Source {
    item: Option<String>,
    material: Option<String>,
    units: NonZeroU16,
}

//编译后的规则随目录一起校验，运行时只比较物品编号。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FuelRule {
    pub capacity: u16,
    pub per_use: u16,
    pub units: BTreeMap<ResourceId, u16>,
}

pub type Catalog = BTreeMap<ResourceId, FuelRule>;

//按最终合并后的物品表展开材料，保证任意一种允许的燃料装满时都能开工。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
    materials: &MaterialRegistry) -> Result<Catalog> {
    let mut out = Catalog::new();
    for package in registry.summaries() {
        let Some(path) = &package.fuel_defs else { continue };
        let defs: Vec<Station> = registry.definition(vfs, path)?;
        for d in defs {
            let invalid = |why: &str| AssetError::Definition(format!("{path} 的燃料工位 {}，{why}", d.station));
            let station = resources.find(&d.station).ok_or_else(|| invalid("找不到工位"))?;
            let meta = &resources.get(station).meta;
            if meta.furniture.is_none() || meta.open_loot || meta.player_market_stall
                || meta.storage.as_ref().is_some_and(|s| !s.is_input_bin) {
                return Err(invalid("需要可部署的家具，不能与普通箱柜、摊位或宝箱共用"));
            }
            if d.fuels.is_empty() { return Err(invalid("fuels 不能为空")); }
            let mut units = BTreeMap::new();
            for row in d.fuels {
                let value = row.units.get();
                if u32::from(value) * u32::from(d.capacity.get()) < u32::from(d.per_use.get()) {
                    return Err(invalid("容量不足以满足一次消耗"));
                }
                let mut add = |id| {
                    let item = resources.get(id);
                    if item.meta.food.is_some() || id == station {
                        return Err(invalid(&format!("不能以食物或自身充当燃料 {}", item.uri)));
                    }
                    if units.insert(id, value).is_some() {
                        return Err(invalid(&format!("燃料重复匹配 {}", item.uri)));
                    }
                    Ok(())
                };
                match (row.item, row.material) {
                    (Some(key), None) => add(resources.find(&key)
                        .ok_or_else(|| invalid(&format!("未知燃料 {key}")))?)?,
                    (None, Some(tags)) if !tags.trim().is_empty() => {
                        let (mask, extra) = materials.query_mask(&tags)
                            .ok_or_else(|| invalid(&format!("未知材料 {tags}")))?;
                        let mut matched = false;
                        for item in &resources.items {
                            if item.meta.material_mask.contains_all(mask)
                                && extra.iter().all(|tag| item.meta.extra_tags.contains(tag)) {
                                add(item.id)?;
                                matched = true;
                            }
                        }
                        if !matched { return Err(invalid(&format!("没有符合 {tags} 的物品"))); }
                    }
                    _ => return Err(invalid("每种燃料须指定 item 或 material 其中之一")),
                }
            }
            let rule = FuelRule { capacity: d.capacity.get(), per_use: d.per_use.get(), units };
            if out.insert(station, rule).is_some() { return Err(invalid("重复声明")); }
        }
    }
    Ok(out)
}
