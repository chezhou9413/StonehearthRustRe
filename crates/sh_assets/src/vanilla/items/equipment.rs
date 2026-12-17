use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::{constants::parse_duration_minutes, jobs::parse_modifier};
use crate::vfs::ModVfs;
use serde_json::Value;

//职业配装和仓库装备共用实体声明的外观。没有专属变体时沿用标准模型。
#[derive(Debug, Clone, Default)]
pub struct EquipmentModels {
    pub standard: Option<String>,
    pub female: Option<String>,
    pub rabbit_male: Option<String>,
    pub rabbit_female: Option<String>,
    pub orc_male: Option<String>,
    pub orc_female: Option<String>,
    pub covers_hair: bool,
}

impl EquipmentModels {
    //原包有些头饰用字符串标注透明层。头盔遮发，头环和工程师护目镜保留发型。
    pub(in crate::vanilla) fn read(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, path: &str) -> Self {
        let model = |variant| super::variant_qb_path(vfs, registry, doc, path, variant);
        let layer = &doc["components"]["model_variants"]["default"];
        Self {
            standard: model("default"), female: model("female"),
            rabbit_male: model("rabbit_male"), rabbit_female: model("rabbit_female"),
            orc_male: model("orc_male"), orc_female: model("orc_female"),
            covers_hair: layer["layer"] == "hat" && (layer["transparent"] == false || layer["transparent"] == "false"),
        }
    }
}

//同职业专长共用属性修正的定义。装备发生变动时才重新合计。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GearBonuses {
    pub speed: f32,
    pub courage_add: f32,
    pub courage: f32,
    pub willpower: f32,
    pub compassion: f32,
    pub cold_resist: bool,
}

impl Default for GearBonuses {
    //未穿戴时加值为零，倍率为一。
    fn default() -> Self {
        Self { speed: 0.0, courage_add: 0.0, courage: 1.0, willpower: 1.0, compassion: 1.0, cold_resist: false }
    }
}

impl GearBonuses {
    //先累计加值，倍率在角色属性结算时统一应用。
    pub fn combine(&mut self, other: Self) {
        self.speed += other.speed;
        self.courage_add += other.courage_add;
        self.courage *= other.courage;
        self.willpower *= other.willpower;
        self.compassion *= other.compassion;
        self.cold_resist |= other.cold_resist;
    }
}

//装备的周期恢复以游戏分钟为单位，首次穿戴是否立即生效由状态定义决定。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct GearRecovery {
    pub amount: f32,
    pub minutes: f32,
    pub immediate: bool,
    pub percentage: bool,
    pub duration_minutes: Option<f32>,
    pub on_expiry: bool,
}

//只读取装备实际注入的状态，原包的被动属性无需运行脚本。
pub(in crate::vanilla) fn bonuses(vfs: &ModVfs, registry: &ModRegistry, piece: &Value) -> Result<(GearBonuses, Option<GearRecovery>)> {
    let mut result = GearBonuses::default();
    let mut recovery = None;
    for uri in piece["injected_buffs"].as_array().into_iter().flatten().filter_map(Value::as_str) {
        let buff = registry.load_merged_json(vfs, uri)?;
        let mods = &buff["modifiers"];
        result.cold_resist |= uri == "stonehearth:buffs:weather:cold_resist";
        result.speed += parse_modifier(mods, uri, "speed", "add")?.unwrap_or_default();
        result.courage_add += parse_modifier(mods, uri, "courage", "add")?.unwrap_or_default();
        result.courage *= parse_modifier(mods, uri, "courage", "multiply")?.unwrap_or(1.0);
        result.willpower *= parse_modifier(mods, uri, "willpower", "multiply")?.unwrap_or(1.0);
        result.compassion *= parse_modifier(mods, uri, "compassion", "multiply")?.unwrap_or(1.0);
        if buff["script"] == "stonehearth:buff_scripts:periodic_health_modification" {
            let data = &buff["script_info"];
            let minutes = data["pulse"].as_str().and_then(parse_duration_minutes).filter(|t| *t > 0.0)
                .ok_or_else(|| AssetError::Definition(format!("装备状态 {uri} 的 pulse 无效")))?;
            let amount = data["health_change"].as_f64().filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(format!("装备状态 {uri} 缺少有效的生命恢复量")))?;
            if recovery.is_some() {
                return Err(AssetError::Definition(format!("同一件装备重复指定周期恢复 {uri}")));
            }
            let duration_minutes = buff.get("duration").map(|duration| {
                duration.as_str().and_then(parse_duration_minutes).filter(|t| *t > 0.0)
                    .ok_or_else(|| AssetError::Definition(format!("装备状态 {uri} 的 duration 无效")))
            }).transpose()?;
            recovery = Some(GearRecovery {
                amount: amount as f32, minutes, immediate: data["pulse_immediately"] == true,
                percentage: data["is_percentage"] == true, duration_minutes,
                on_expiry: data["pulse_on_destroy"] == true,
            });
        }
    }
    Ok((result, recovery))
}

//原版双手装备通过负装等的附属件占用副手，该占位件没有可掉落的实物。
pub(super) fn blocks_offhand(vfs: &ModVfs, registry: &ModRegistry, piece: &Value) -> Result<bool> {
    for (uri, enabled) in piece["additional_equipment"].as_object().into_iter().flatten() {
        if enabled != true { continue; }
        let linked = registry.load_merged_json(vfs, uri)?;
        let slot = &linked["components"]["stonehearth:equipment_piece"]["slot"];
        if (slot == "leftArm" || slot == "offhand") && super::equipment_level(&linked) < 0.0 {
            return Ok(true);
        }
    }
    Ok(false)
}
