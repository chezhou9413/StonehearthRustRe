use crate::i18n as lang;
use std::{collections::BTreeMap, num::{NonZeroU16, NonZeroU32}};

use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result},
    manifest::ModRegistry, vanilla::hydrology::MAX_WATER_MASS, vfs::ModVfs};

//端口指向另一家具的锚点，两侧都指向对方时才连通。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Device {
    item: String,
    ports: Vec<[i16; 3]>,
    #[serde(default)] output: u16,
    water: Option<Water>,
    wheel: Option<Wheel>,
    storage: Option<Storage>,
    process: Option<Recipe>,
    processes: Option<Vec<Recipe>>,
}

//水轮可要求下游水位更低，静水条件只需配置取样格。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Water {
    pub cell: [i16; 3],
    pub minimum: u8,
    pub downstream: Option<[i16; 3]>,
}

//底部浸水提供基础动力，两侧穿过采样格的落水量互相抵消。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Wheel {
    pub bottom: Vec<[i16; 3]>,
    pub bottom_percent: u8,
    pub left: Vec<[i16; 3]>,
    pub right: Vec<[i16; 3]>,
    pub flow_at_full: NonZeroU16,
}

//同网设备共享接入的公开箱柜，仓储仍由原有物品实体负责。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Storage { Input, Output, Shared }

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Recipe {
    power: NonZeroU16,
    min_power: Option<NonZeroU16>,
    ticks: NonZeroU32,
    #[serde(default)] priority: i16,
    inputs: Vec<Item>,
    product: Item,
    maintain: Option<NonZeroU32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Item {
    item: String,
    count: NonZeroU16,
}

//模拟端按设备类型取已解析的物品和动力成本。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Rule {
    pub ports: Vec<[i16; 3]>,
    pub output: u16,
    pub water: Option<Water>,
    pub wheel: Option<Wheel>,
    pub storage: Option<Storage>,
    pub processes: Vec<Process>,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct Process {
    pub power: u16,
    pub min_power: u16,
    pub ticks: u32,
    pub priority: i16,
    pub inputs: Vec<(ResourceId, u16)>,
    pub product: (ResourceId, u16),
    pub maintain: Option<u32>,
}

pub type Catalog = BTreeMap<ResourceId, Rule>;

//载入阶段拒绝无效端口、私有仓储、未登记原料及冲突的设备角色。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Catalog> {
    let mut catalog = Catalog::new();
    for package in registry.summaries() {
        let Some(path) = &package.mechanical_defs else { continue };
        let rows: Vec<Device> = registry.definition(vfs, path)?;
        for mut d in rows {
            let err = |why: &str| AssetError::Definition(lang::trf("assets.mechanical.mechanical_equipment", &[format_args!("{path}"), format_args!("{}", d.item), format_args!("{why}")]));
            let kind = resources.find(&d.item).ok_or_else(|| err(lang::tr("assets.mechanical.objects_found_2")))?;
            let meta = &resources.get(kind).meta;
            if meta.furniture.is_none() || meta.open_loot || meta.player_market_stall || resources.fuels.contains_key(&kind) {
                return Err(err(lang::tr("assets.mechanical.mechanical_equipment_shall_so_furnished")));
            }
            if d.storage.is_some() && !meta.storage.as_ref().is_some_and(|s| s.public && s.capacity > 0) {
                return Err(err(lang::tr("assets.mechanical.public_cabinet_capacity_required_storage")));
            }
            d.ports.sort_unstable();
            if d.ports.is_empty() || d.ports.contains(&[0; 3]) || d.ports.windows(2).any(|p| p[0] == p[1]) {
                return Err(err(lang::tr("assets.mechanical.ports_must_non_zero_interoperable")));
            }
            if let Some(w) = &d.water && (d.output == 0 || !(1..=MAX_WATER_MASS).contains(&w.minimum)
                || w.downstream == Some(w.cell)) {
                return Err(err(lang::tr("assets.mechanical.water_tankers_required_declare_positive")));
            }
            if let Some(w) = &d.wheel {
                if d.water.is_some() || d.output == 0 || w.bottom_percent > 100 || w.bottom.is_empty()
                    || w.left.is_empty() || w.right.is_empty() {
                    return Err(err(lang::tr("assets.mechanical.wheel_requires_percentage_current_output")));
                }
                let mut columns = std::collections::BTreeSet::new();
                if w.left.iter().chain(&w.right).any(|&[x, _, z]| !columns.insert((x, z)))
                    || w.bottom.iter().collect::<std::collections::BTreeSet<_>>().len() != w.bottom.len() {
                    return Err(err(lang::tr("assets.mechanical.duplicate_bottom_sampling_point_water")));
                }
            }
            let resolve = |row: Item| resources.find(&row.item).map(|id| (id, row.count.get()))
                .ok_or_else(|| err(&lang::trf("assets.mechanical.objects_found", &[format_args!("{}", row.item)])));
            let rows = match (d.process, d.processes) {
                (None, None) => Vec::new(),
                (Some(p), None) => vec![p],
                (None, Some(rows)) if !rows.is_empty() && rows.len() <= usize::from(u16::MAX) => rows,
                _ => return Err(err(lang::tr("assets.mechanical.please_use_process_processes_containing"))),
            };
            let mut processes = Vec::with_capacity(rows.len());
            for p in rows {
                if d.output != 0 || d.storage.is_some() || p.inputs.is_empty() {
                    return Err(err(lang::tr("assets.mechanical.processing_equipment_must_have_raw")));
                }
                let min_power = p.min_power.unwrap_or(p.power).get();
                if min_power > p.power.get() { return Err(err(lang::tr("assets.mechanical.min_power_cannot_exceed_rated"))); }
                let mut inputs = p.inputs.into_iter().map(resolve).collect::<Result<Vec<_>>>()?;
                inputs.sort_unstable();
                if inputs.windows(2).any(|a| a[0].0 == a[1].0) { return Err(err(lang::tr("assets.mechanical.please_consolidate_same_raw_materials"))); }
                processes.push(Process { power: p.power.get(), min_power, ticks: p.ticks.get(), priority: p.priority,
                    inputs, product: resolve(p.product)?, maintain: p.maintain.map(NonZeroU32::get) });
            }
            let rule = Rule { ports: d.ports, output: d.output, water: d.water, wheel: d.wheel, storage: d.storage, processes };
            if catalog.insert(kind, rule).is_some() { return Err(err(lang::tr("assets.mechanical.re_registration_equipment"))); }
        }
    }
    Ok(catalog)
}
