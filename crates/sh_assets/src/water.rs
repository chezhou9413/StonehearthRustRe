use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::{
    defs::{CropCatalog, CropId, ResourceCatalog, ResourceId}, error::{AssetError, Result},
    manifest::ModRegistry, vanilla::hydrology::MAX_WATER_MASS, vfs::ModVfs,
};

//水口坐标相对家具锚点，安装后跟随家具旋转。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Device {
    Pump { intake: [i32; 3], outlet: [i32; 3], flow: u8 },
    Gate { cell: [i32; 3] },
}

//水量按实际质量计，生长速度以千分比表示。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Irrigation {
    pub radius: u8,
    pub minimum: u32,
    pub dry: u16,
    pub irrigated: u16,
    pub flooded: u16,
}

//设备归属由声明它的包决定，即使该家具来自其他包也能区分操作权限。
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub devices: BTreeMap<ResourceId, (String, Device)>,
    pub crops: BTreeMap<CropId, Irrigation>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definitions {
    #[serde(default)] devices: BTreeMap<String, Device>,
    #[serde(default)] crops: BTreeMap<String, Irrigation>,
}

//加载期解析家具和作物别名，阻止多个包同时控制同一台设备。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, items: &ResourceCatalog, crops: &CropCatalog) -> Result<Catalog> {
    let mut catalog = Catalog::default();
    for package in registry.summaries() {
        let Some(path) = &package.water_defs else { continue };
        let defs: Definitions = registry.definition(vfs, path)?;
        for (name, device) in defs.devices {
            let error = |reason: &str| AssetError::Definition(format!("{path} 的水利设备 {name} {reason}"));
            let id = items.find(&name).filter(|id| items.get(*id).meta.furniture.is_some())
                .ok_or_else(|| error("必须是可部署家具"))?;
            let valid = |offset: [i32; 3]| offset.into_iter().all(|x| (-16..=16).contains(&x));
            match device {
                Device::Gate { cell } if !valid(cell) => return Err(error("闸格偏移必须在 -16 到 16 内")),
                Device::Pump { intake, outlet, flow } => {
                    if !valid(intake) || !valid(outlet) || intake == outlet {
                        return Err(error("水口必须不同且各轴偏移在 -16 到 16 内"));
                    }
                    if !(1..=MAX_WATER_MASS).contains(&flow) { return Err(error("流量必须大于零且不超过一格水量")); }
                }
                _ => {}
            }
            if catalog.devices.insert(id, (package.namespace.clone(), device)).is_some() {
                return Err(error("重复配置"));
            }
        }
        for (name, rule) in defs.crops {
            let error = |reason: &str| AssetError::Definition(format!("{path} 的灌溉作物 {name} {reason}"));
            let id = crops.items.iter().find(|c| c.uri == name || c.key == name)
                .ok_or_else(|| error("不存在"))?.id;
            if rule.radius > 8 || rule.minimum == 0 || [rule.dry, rule.irrigated, rule.flooded]
                .into_iter().any(|rate| !(1..=10000).contains(&rate)) {
                return Err(error("半径不能超过 8，最低水量必须大于零，倍率必须在 1 到 10000 之间"));
            }
            if catalog.crops.insert(id, rule).is_some() { return Err(error("重复配置")); }
        }
    }
    Ok(catalog)
}
