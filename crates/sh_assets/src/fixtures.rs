use std::collections::{BTreeMap, BTreeSet};
use glam::IVec3;
use serde::{Deserialize, Serialize};
mod extensions;
pub use extensions::{Extension, ExtensionAxis, ExtensionKind};
use crate::{
    defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    vanilla::{geomancy::TerrainShape, hydrology::MAX_WATER_MASS}, vfs::ModVfs,
};

//安装格的附加限制也参与蓝图和施工检查。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Requirement {
    Support { offset: [i32; 3] },
    Air { offset: [i32; 3] },
    Water { offset: [i32; 3], minimum: u8 },
}

impl Requirement {
    //与建筑配件的旋转约定一致。
    pub fn offset(self, degrees: i32) -> IVec3 {
        let xyz = match self {
            Self::Support { offset } | Self::Air { offset } | Self::Water { offset, .. } => offset,
        };
        TerrainShape::turn(IVec3::from_array(xyz), degrees)
    }
}

//切换表现不会替换实体或碰撞体。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Visual {
    pub name: String,
    pub model: Option<String>,
    pub effect: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    item: String,
    extension: Option<Extension>,
    floating_mm: Option<i16>,
    #[serde(default)] requires: Vec<Requirement>,
    #[serde(default)] states: Vec<Visual>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub extension: Option<Extension>,
    pub floating_mm: Option<i16>,
    pub package: String,
    pub requires: Vec<Requirement>,
    pub states: BTreeMap<String, u16>,
}

//状态只在改变时解析一次，渲染帧按索引读取。
#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub rules: BTreeMap<ResourceId, Rule>,
    pub visuals: Vec<Visual>,
}

//资源只在加载时解析路径，客户端在可见时上传模型，服务端不依赖渲染器。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, items: &ResourceCatalog) -> Result<Catalog> {
    let mut catalog = Catalog::default();
    for package in registry.summaries() {
        let Some(path) = &package.fixture_defs else { continue };
        let defs: Vec<Definition> = registry.definition(vfs, path)?;
        for def in defs {
            let error = |why: &str| AssetError::Definition(format!("{path} 的配件 {} {why}", def.item));
            let id = items.find(&def.item).filter(|id| items.get(*id).meta.furniture.is_some())
                .ok_or_else(|| error("不是可安装的家具"))?;
            if def.requires.is_empty() && def.states.is_empty() && def.extension.is_none() && def.floating_mm.is_none() {
                return Err(error("没有安装条件或表现状态"));
            }
            if let Some(extension) = &def.extension && !extension.valid(vfs) {
                return Err(error("伸缩长度、方向、碰撞范围或分段模型无效"));
            }
            if def.floating_mm.is_some_and(|mm| !(-1000..=1000).contains(&mm)) {
                return Err(error("水面偏移须在一格以内"));
            }
            let mut cells = BTreeSet::new();
            for req in &def.requires {
                let offset = req.offset(0).to_array();
                if offset.iter().any(|x| !(-16..=16).contains(x)) || !cells.insert(offset) {
                    return Err(error("检查格重复或偏移超出 -16 至 16"));
                }
                if let Requirement::Water { minimum, .. } = req && !(1..=MAX_WATER_MASS).contains(minimum) {
                    return Err(error("水量要求须在 1 到 16 之间"));
                }
            }
            let mut states = BTreeMap::new();
            for mut v in def.states {
                let index = u16::try_from(catalog.visuals.len()).map_err(|_| error("配件表现目录超出容量"))?;
                if v.name.trim().is_empty() || v.name.trim() != v.name || v.name.contains([':', '/'])
                    || states.insert(v.name.clone(), index).is_some() {
                    return Err(error("表现状态名为空、重复或含非法字符"));
                }
                if v.model.is_none() && v.effect.is_none() { return Err(error("每个状态至少声明一个模型或特效")); }
                for (asset, ext) in [(&mut v.model, ".qb"), (&mut v.effect, ".json")] {
                    if let Some(uri) = asset {
                        let file = registry.resolve_uri(uri, path)?;
                        if !file.to_ascii_lowercase().ends_with(ext) || !vfs.contains_file(&file) {
                            return Err(error(&format!("{} 的 {file} 缺失或格式错误，要求 {ext}", v.name)));
                        }
                        *uri = file;
                    }
                }
                catalog.visuals.push(v);
            }
            let rule = Rule { package: package.namespace.clone(), requires: def.requires, states,
                extension: def.extension, floating_mm: def.floating_mm };
            if catalog.rules.insert(id, rule).is_some() { return Err(error("重复声明了安装条件或表现状态")); }
        }
    }
    Ok(catalog)
}
