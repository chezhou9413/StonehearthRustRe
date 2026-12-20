use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use super::constants::parse_duration_hours;

mod conditions;
mod attacks;
pub use attacks::Strikes;
pub use conditions::{Ailment, CompelledPanic, Modifier, Pulse};

//药品与职业共用分类顺序。诊治时直接比较等级数组，不在模拟循环里解析字符串。
pub const DIAGNOSES: [&str; 11] = [
    "infection", "poison", "toxin", "undead_infection", "vampire_bite",
    "wound_cold", "wound_corrupt", "wound_cut", "wound_fire", "wound_impact", "wound_pierce",
];
pub const UNDEAD: usize = 3;
pub const COLD: usize = 5;
pub type Ranks = [u8; DIAGNOSES.len()];

//未声明的治疗类别不具备净化能力。
pub(super) fn cures(value: &Value) -> Result<Ranks> {
    let mut ranks = [0; DIAGNOSES.len()];
    if value.is_null() { return Ok(ranks); }
    for (name, rank) in value.as_object().ok_or_else(|| AssetError::Definition("治疗类别必须是对象".into()))? {
        let i = DIAGNOSES.iter().position(|&key| key == name)
            .ok_or_else(|| AssetError::Definition(format!("未知的治疗类别 {name}")))?;
        ranks[i] = rank.as_u64().and_then(|n| u8::try_from(n).ok())
            .ok_or_else(|| AssetError::Definition(format!("{name} 的净化等级须为 0 至 255 的整数")))?;
    }
    Ok(ranks)
}

//床边法术不占用战斗法术冷却，治疗次数与每次可降低的伤势等级分别定义。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct Magic {
    pub count: u8,
    pub cures: Ranks,
    pub hp: f32,
    pub guts: f32,
    pub cooldown: f32,
}

impl Magic {
    //同一职业的下一档技能替换上一档。
    pub(super) fn read(data: &Value) -> Result<Self> {
        let invalid = || AssetError::Definition("床旁治疗需要有效的治疗次数、恢复量和冷却时间".into());
        let amount = |key: &str| data[key].as_f64().map(|n| n as f32)
            .filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(invalid);
        Ok(Self {
            count: data["num_conditions_to_cure"].as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(invalid)?,
            cures: cures(&data["cure_conditions"])?,
            hp: amount("health_healed")?,
            guts: amount("guts_healed")?,
            cooldown: data["cooldown"].as_str().and_then(parse_duration_hours)
                .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(invalid)?,
        })
    }
}

//每档品质独立保留选药权重和使用后的附带状态。
#[derive(Clone, Debug, Default, Serialize)]
pub struct Dose {
    pub priority: Option<f32>,
    pub effects: BTreeMap<String, f32>,
}

impl Dose {
    //品质条目仅覆盖同名效果，其余继承药品原始定义。
    pub(super) fn read(base: &Value, row: &Value) -> Result<Self> {
        let mut dose = Self::default();
        for data in [base, row] {
            if let Some(priority) = data.get("special_priority") {
                dose.priority = Some(priority.as_f64().ok_or_else(|| AssetError::Definition("用药优先级必须是数值".into()))?
                    .clamp(-1.0, 1.0) as f32);
            }
            if let Some(effects) = data["applies_effects"].as_object() {
                for (uri, probability) in effects {
                    let p = probability.as_f64().filter(|v| (0.0..=1.0).contains(v))
                        .ok_or_else(|| AssetError::Definition(format!("用药后 {uri} 的概率必须在 0 至 1 之间")))?;
                    dose.effects.insert(uri.clone(), p as f32);
                }
            }
        }
        Ok(dose)
    }
}

//伤者恢复缺口、对症程度、额外优先级与再次给药的权重。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Factors {
    pub condition: f32,
    pub full_heal: f32,
    pub percent_heal: f32,
    pub special_priority: f32,
    pub avoids_recently_treated: f32,
}

//医疗配置引用各包已有的病症、优先级和病床冷却定义。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sources {
    attacks: String,
    constants: String,
    magic_treated: String,
    treated: String,
    remover: String,
    conditions: BTreeMap<String, String>,
    modes: [String; 3],
}

//疾病目录按稳定标识排序，保存病症下标时联机双方采用同一份目录。
#[derive(Clone, Debug, Serialize)]
pub struct Rules {
    pub priorities: [f32; DIAGNOSES.len()],
    pub divisors: [f32; 2],
    pub max_diff: [f32; 2],
    pub factors: Factors,
    pub magic_hours: f32,
    pub rest_hours: f32,
    pub treated_hours: f32,
    pub hp_limits: [f32; 3],
    pub remover: String,
    pub undead_rank: f32,
    pub conditions: Vec<Ailment>,
}

impl Rules {
    //读取原始医疗常量和不同难度的生命上限损失封顶。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, source: &Sources) -> Result<Self> {
        let load = |uri: &str| registry.load_merged_json(vfs, uri);
        let data = load(&source.constants)?;
        let health = &data["constants"]["health"];
        let healing = &data["constants"]["healing"];
        let time = |v: &Value| v.as_str().and_then(parse_duration_hours).filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| AssetError::Definition(format!("医疗间隔 {v} 无效")));
        let positive = |doc: &Value, key: &str| doc[key].as_f64().map(|n| n as f32)
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| AssetError::Definition(format!("医疗常量 {key} 必须为正数")));
        let mut priorities = [0.0; DIAGNOSES.len()];
        for (i, key) in DIAGNOSES.iter().enumerate() {
            priorities[i] = positive(&healing["SPECIAL_ATTENTION_CONDITIONS"], key)?;
        }
        let mut hp_limits = [0.0; 3];
        for (i, uri) in source.modes.iter().enumerate() {
            hp_limits[i] = positive(&load(uri)?, "max_percent_health_redux")? / 100.0;
            if hp_limits[i] > 1.0 { return Err(AssetError::Definition(format!("{uri} 的生命上限损失超过 100%"))); }
        }
        let factors = serde_json::from_value(healing["healing_item_factors"].clone())
            .map_err(|e| AssetError::Definition(format!("医疗选药权重无效，{e}")))?;
        let conditions = source.conditions.iter().map(|(uri, name)| {
            let mut ailment = Ailment::read(uri, name, &load(uri)?, source)?;
            ailment.icon = registry.resolve_uri(&ailment.icon, "")?;
            if let Some(a) = &ailment.appearance {
                for path in a.human.iter().chain([&a.rabbit, &a.orc]) {
                    if !vfs.contains_file(path) { return Err(AssetError::Definition(format!("{uri} 缺少材质 {path}"))); }
                }
            }
            if ailment.category == UNDEAD && ailment.duration.is_none() {
                return Err(AssetError::Definition(format!("{uri} 需要配置感染时间")));
            }
            Ok(ailment)
        }).collect::<Result<Vec<_>>>()?;
        let undead_rank = conditions.iter().find(|r| r.category == UNDEAD).map_or(0.0, |d| f32::from(d.rank));
        Ok(Self {
            priorities, factors, hp_limits, conditions, undead_rank,
            divisors: [positive(healing, "FILTER_HEALTH_DIVISOR")?, positive(healing, "FILTER_GUTS_DIVISOR")?],
            max_diff: [positive(healing, "FILTER_HEALTH_MAX_DIFF")?, positive(healing, "FILTER_GUTS_MAX_DIFF")?],
            magic_hours: time(&load(&source.magic_treated)?["duration"])?,
            treated_hours: time(&load(&source.treated)?["duration"])?,
            rest_hours: time(&health["STOP_RESTING_STATUS_UNCHANGED_DURATION"])?,
            remover: source.remover.clone(),
        })
    }

    //从药物附带效果或伤口的感染定义找出病症。
    pub fn condition(&self, uri: &str) -> Option<usize> {
        self.conditions.binary_search_by(|e| e.uri.as_str().cmp(uri)).ok()
    }
}
