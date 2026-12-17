use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//核心包只指定各类补剂对应的物品，时长和倍率随物品的增益定义加载。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Bindings {
    stamina: String,
    courage: String,
    energy: String,
    strength: String,
}

//编号与客户端已有的四种补剂粒子一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[repr(u8)]
pub enum TonicKind {
    Stamina,
    Courage,
    Energy,
    Strength,
}

//按资源编号查找需要消耗的整瓶药剂。
#[derive(Clone, Copy, Debug, Serialize)]
pub struct Tonic {
    pub kind: TonicKind,
    pub item: ResourceId,
    pub hours: f32,
}

//居民属性计算只读取编译好的倍率，无需在派工或移动时查询物品。
#[derive(Clone, Debug, Serialize)]
pub struct Tonics {
    pub items: [Tonic; 4],
    pub stamina: f32,
    pub courage: f32,
    pub muscle: f32,
    pub sleepiness: f32,
    pub diligence: f32,
    pub speed: f32,
}

impl Tonics {
    //验证物品可用于全城，且重复使用只续期。同一实物不能同时配给两种效果。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Self> {
        let bindings: Bindings = registry.definition(vfs, "sh_core:tonics")?;
        let read = |kind, uri: &str| -> Result<(Tonic, Value)> {
            let item = resources.find(uri).ok_or_else(|| AssetError::Definition(format!("找不到全城补剂 {uri}")))?;
            let doc = registry.load_merged_json(vfs, uri)?;
            let use_data = &doc["entity_data"]["stonehearth:consumable"];
            if use_data["script"] != "stonehearth:consumables:scripts:buff_town" {
                return Err(AssetError::Definition(format!("{uri} 未指定全城补剂用途")));
            }
            let buff = use_data["buff"].as_str().ok_or_else(|| AssetError::Definition(format!("{uri} 缺少增益引用")))?;
            let data = registry.load_merged_json(vfs, buff)?;
            if data["repeat_add_action"] != "renew_duration" {
                return Err(AssetError::Definition(format!("全城补剂 {buff} 应当以续期方式生效")));
            }
            let hours = data["duration"].as_str().and_then(super::constants::parse_duration_hours)
                .filter(|n| n.is_finite() && *n > 0.0)
                .ok_or_else(|| AssetError::Definition(format!("{buff} 持续时间无效")))?;
            Ok((Tonic { kind, item, hours }, data))
        };
        let (stamina, s) = read(TonicKind::Stamina, &bindings.stamina)?;
        let (courage, c) = read(TonicKind::Courage, &bindings.courage)?;
        let (energy, e) = read(TonicKind::Energy, &bindings.energy)?;
        let (strength, m) = read(TonicKind::Strength, &bindings.strength)?;
        let items = [stamina, courage, energy, strength];
        for (i, tonic) in items.iter().enumerate() {
            if items[..i].iter().any(|other| other.item == tonic.item) {
                return Err(AssetError::Definition(format!("全城补剂 {} 重复指定", resources.get(tonic.item).uri)));
            }
        }
        Ok(Self {
            items,
            stamina: multiplier(&s, "stamina", &bindings.stamina)?,
            courage: multiplier(&c, "courage", &bindings.courage)?,
            muscle: multiplier(&m, "muscle", &bindings.strength)?,
            sleepiness: multiplier(&e, "sleepiness", &bindings.energy)?,
            diligence: multiplier(&e, "diligence", &bindings.energy)?,
            speed: multiplier(&e, "speed", &bindings.energy)?,
        })
    }

    //库存、地面和服务端执行命令时按同一份清单识别物品。
    pub fn find(&self, item: ResourceId) -> Option<&Tonic> {
        self.items.iter().find(|t| t.item == item)
    }
}

//补剂必须提供对应属性的有效倍率，缺项时直接指出物品和属性名。
fn multiplier(doc: &Value, key: &str, uri: &str) -> Result<f32> {
    doc["modifiers"][key]["multiply"].as_f64().map(|n| n as f32)
        .filter(|n| n.is_finite() && *n > 0.0)
        .ok_or_else(|| AssetError::Definition(format!("补剂 {uri} 的 modifiers.{key}.multiply 必须为正数")))
}

impl ResourceCatalog {
    //全城补剂与医护药品使用不同规则。
    pub fn tonics(&self) -> &Tonics {
        &self.vanilla.as_ref().expect("尚未加载全城补剂").tonics
    }
}
