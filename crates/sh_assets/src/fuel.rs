use crate::i18n as lang;
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    vanilla::materials::{MaterialRegistry, StockpileFilterGroup, load_filter_groups}, vfs::ModVfs};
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

//筛选位按炉具自己的分类顺序排列，联机只核对规则，名称和图标随本机语言显示。
#[derive(Debug, Clone, Serialize)]
pub struct FuelFilters {
    #[serde(skip)]
    pub groups: Vec<StockpileFilterGroup>,
    pub masks: BTreeMap<ResourceId, u64>,
    pub allowed: u64,
    pub default_mask: u64,
}

//从合并后的工位定义读取原版筛选表。设备燃料表限定可燃物，分类只在其中收窄补货范围。
pub(crate) fn load_filters(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
    materials: &mut MaterialRegistry) -> Result<BTreeMap<ResourceId, FuelFilters>> {
    let mut filters = BTreeMap::new();
    for (&station, rule) in &resources.fuels {
        let item = resources.get(station);
        if item.meta.storage.is_none() { continue; }
        let doc = registry.load_merged_json(vfs, &item.uri)?;
        let storage = &doc["components"]["stonehearth:storage"];
        let Some(path) = storage["filter_list"].as_str() else { continue };
        let mut groups = load_filter_groups(vfs, registry, materials, path)?;
        let mut masks = BTreeMap::new();
        let mut default_mask = 0;
        let mut count = 0;
        let defaults = storage["default_filter"].as_array();
        for group in &mut groups {
            group.categories.retain(|cat| rule.units.keys().any(|&id| {
                let meta = &resources.get(id).meta;
                cat.matches(meta.material_mask, &meta.extra_tags)
            }));
            for category in &group.categories {
                if count == 63 {
                    return Err(AssetError::Definition(format!("{} 的燃料筛选表 {path} 超过 63 类", item.uri)));
                }
                let bit = 1u64 << count;
                count += 1;
                if defaults.is_none_or(|tags| tags.iter().any(|s| s.as_str() == Some(&category.filter_tag))) {
                    default_mask |= bit;
                }
                for &id in rule.units.keys() {
                    let meta = &resources.get(id).meta;
                    if category.matches(meta.material_mask, &meta.extra_tags) {
                        *masks.entry(id).or_insert(0) |= bit;
                    }
                }
            }
        }
        if count == 0 {
            return Err(AssetError::Definition(format!("{} 的筛选表 {path} 未匹配到可用燃料", item.uri)));
        }
        let allowed = (1u64 << count) - 1;
        filters.insert(station, FuelFilters { groups, masks, allowed, default_mask });
    }
    Ok(filters)
}

//按最终合并后的物品表展开材料，保证任意一种允许的燃料装满时都能开工。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
    materials: &MaterialRegistry) -> Result<Catalog> {
    let mut out = Catalog::new();
    for package in registry.summaries() {
        let Some(path) = &package.fuel_defs else { continue };
        let defs: Vec<Station> = registry.definition(vfs, path)?;
        for d in defs {
            let invalid = |why: &str| AssetError::Definition(lang::trf("assets.fuel.fuel_positions", &[format_args!("{path}"), format_args!("{}", d.station), format_args!("{why}")]));
            let station = resources.find(&d.station).ok_or_else(|| invalid(lang::tr("assets.fuel.workspace_found")))?;
            let meta = &resources.get(station).meta;
            if meta.furniture.is_none() || meta.open_loot || meta.player_market_stall
                || meta.storage.as_ref().is_some_and(|s| !s.is_input_bin) {
                return Err(invalid(lang::tr("assets.fuel.requiring_deployable_furniture_shared_ordinary")));
            }
            if d.fuels.is_empty() { return Err(invalid(lang::tr("assets.fuel.fuels_cannot_empty"))); }
            let mut units = BTreeMap::new();
            for row in d.fuels {
                let value = row.units.get();
                if u32::from(value) * u32::from(d.capacity.get()) < u32::from(d.per_use.get()) {
                    return Err(invalid(lang::tr("assets.fuel.insufficient_capacity_cover_one_time")));
                }
                let mut add = |id| {
                    let item = resources.get(id);
                    if item.meta.food.is_some() || id == station {
                        return Err(invalid(&lang::trf("assets.fuel.we_t_use_food_ourselves", &[format_args!("{}", item.uri)])));
                    }
                    if units.insert(id, value).is_some() {
                        return Err(invalid(&lang::trf("assets.fuel.fuel_rematch", &[format_args!("{}", item.uri)])));
                    }
                    Ok(())
                };
                match (row.item, row.material) {
                    (Some(key), None) => add(resources.find(&key)
                        .ok_or_else(|| invalid(&lang::trf("assets.fuel.unknown_fuel", &[format_args!("{key}")])))?)?,
                    (None, Some(tags)) if !tags.trim().is_empty() => {
                        let (mask, extra) = materials.query_mask(&tags)
                            .ok_or_else(|| invalid(&lang::trf("assets.fuel.unknown_material", &[format_args!("{tags}")])))?;
                        let mut matched = false;
                        for item in &resources.items {
                            if item.meta.material_mask.contains_all(mask)
                                && extra.iter().all(|tag| item.meta.extra_tags.contains(tag)) {
                                add(item.id)?;
                                matched = true;
                            }
                        }
                        if !matched { return Err(invalid(&lang::trf("assets.fuel.match_items", &[format_args!("{tags}")]))); }
                    }
                    _ => return Err(invalid(lang::tr("assets.fuel.each_fuel_shall_specified_either"))),
                }
            }
            let rule = FuelRule { capacity: d.capacity.get(), per_use: d.per_use.get(), units };
            if out.insert(station, rule).is_some() { return Err(invalid(lang::tr("assets.fuel.repeat_declaration"))); }
        }
    }
    Ok(out)
}
