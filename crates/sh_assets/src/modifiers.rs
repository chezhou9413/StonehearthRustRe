pub mod affix;
pub mod habitats;
pub mod decorations;
pub mod companion;
mod shot;
pub use shot::{Shot, Trajectory};

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::native::{Point, abi::Call};
use crate::vfs::ModVfs;
use serde::{Deserialize, Serialize};

//所有改版规则都从合并后的核心定义读取，未声明的效果不改变原有计算。
#[derive(Debug, Clone, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Modifiers {
    pub quality: Quality,
    pub storage: Option<Storage>,
    pub map_ecology: Vec<habitats::Spawn>,
    pub decorations: std::collections::BTreeMap<String, decorations::Decoration>,
    pub affixes: affix::Pools,
    pub companions: std::collections::BTreeMap<String, companion::Companion>,
    pub growth: std::collections::BTreeMap<String, Growth>,
    pub affinity: Option<Affinity>,
    pub raids: RaidRules,
    pub melee_contact: std::collections::BTreeMap<crate::vanilla::jobs::MeleeMotion, u16>,
    pub shield_bash: Option<Slow>,
    pub body_work_rate: f32,
    pub title_notice_seconds: Option<u16>,
    #[serde(skip_deserializing)]
    item_quality: Vec<Quality>,
}

//只调整已注册的公共储物家具。内部槽、供料、产出和宠物食盆保留自己的容量规则。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Storage {
    pub factor: u16,
    pub include_tags: Vec<String>,
    #[serde(default)]
    pub exclude_tags: Vec<String>,
}

impl Storage {
    pub(crate) fn apply(&self, items: &mut [crate::defs::ResourceDef]) -> Result<()> {
        if self.factor == 0 || self.include_tags.is_empty() || self.include_tags.iter().chain(&self.exclude_tags).any(String::is_empty) {
            return Err(AssetError::Definition("储物倍率和包含标签不能为空".into()));
        }
        for item in items {
            let Some(s) = &mut item.meta.storage else { continue };
            if item.meta.furniture.is_none() || !s.public || s.is_input_bin || s.is_output_box || s.is_pet_bowl
                || !s.decay_tags.iter().any(|tag| self.include_tags.contains(tag))
                || s.decay_tags.iter().any(|tag| self.exclude_tags.contains(tag)) { continue; }
            s.capacity = s.capacity.checked_mul(usize::from(self.factor)).filter(|&n| n <= u16::MAX as usize)
                .ok_or_else(|| AssetError::Definition(format!("{} 的储物容量超过 65535", item.uri)))?;
        }
        Ok(())
    }
}

//偏好表依次为喜欢、挚爱和厌恶，效果为相对基础值的增量。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Affinity {
    pub hours: f32,
    pub radius: f32,
    pub work: [f32; 3],
    pub combat: [f32; 3],
    #[serde(default)]
    pub reveal_dislikes: bool,
    #[serde(default)]
    pub variants: bool,
}

//盾击触发概率由装备词条决定。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Slow {
    pub seconds: u16,
    pub fraction: f32,
}

//普通、和平和困难模式分别控制来袭队伍。
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct RaidRules {
    pub normal: Raid,
    pub peaceful: Raid,
    pub hard: Raid,
}

//等待时间除以频率，人数和落位范围分别缩放。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Raid {
    pub count: u32,
    pub pace: f32,
    pub radius: i32,
    pub padding: i32,
    pub health: Option<f32>,
    pub armor: Option<f32>,
}

impl Default for Raid {
    //默认使用遭遇定义的队伍和间隔。
    fn default() -> Self { Self { count: 1, pace: 1.0, radius: 1, padding: 0, health: None, armor: None } }
}

//超过指定级别后，每级提升的伤害、生命、速度和射程比例。
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Growth {
    pub after: u8,
    pub damage: f32,
    pub health: f32,
    pub speed: f32,
    pub range: f32,
}

//四档按普通、优良、精良、杰作排列，值为最终倍率。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct Quality {
    pub food_shelf_life: [f32; 4],
    pub food_satiety: [f32; 4],
    pub food_buff_duration: [f32; 4],
    pub gizmo_ammo: [f32; 4],
    pub gizmo_damage: [f32; 4],
    pub gizmo_range: [f32; 4],
    pub fixture_durability: [f32; 4],
}

impl Default for Quality {
    //普通内容包在四档下沿用本体基础数值。
    fn default() -> Self {
        Self {
            food_shelf_life: [1.0; 4], food_satiety: [1.0; 4], food_buff_duration: [1.0; 4],
            gizmo_ammo: [1.0; 4], gizmo_damage: [1.0; 4], gizmo_range: [1.0; 4],
            fixture_durability: [1.0; 4],
        }
    }
}

impl Modifiers {
    //面板和模拟按同一件物品读已编译倍率，热路径不再调用模组。
    pub fn for_item(&self, kind: ResourceId) -> &Quality {
        if self.item_quality.is_empty() { &self.quality } else { &self.item_quality[kind.0 as usize] }
    }
}

const CURVES: [(Point, fn(&mut Quality) -> &mut [f32; 4]); 6] = [
    (Point::FoodShelfLife, |q| &mut q.food_shelf_life),
    (Point::FoodSatiety, |q| &mut q.food_satiety),
    (Point::FoodBuffDuration, |q| &mut q.food_buff_duration),
    (Point::GizmoAmmo, |q| &mut q.gizmo_ammo),
    (Point::GizmoDamage, |q| &mut q.gizmo_damage),
    (Point::GizmoRange, |q| &mut q.gizmo_range),
];

//物品及品质已经固定的数值补丁只在目录构建时执行一次。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Modifiers> {
    let mut rules: Modifiers = registry.definition(vfs, "sh_core:modifiers")?;
    for (uri, decoration) in &mut rules.decorations {
        decoration.bind(uri, resources, vfs, registry)?;
    }
    if rules.title_notice_seconds.is_some_and(|n| !(1..=3600).contains(&n)) {
        return Err(AssetError::Definition("称号提醒时长须为 1 到 3600 秒".into()));
    }
    if !rules.body_work_rate.is_finite() || rules.body_work_rate < 0.0 {
        return Err(AssetError::Definition("sh_core:modifiers.body_work_rate 必须是非负数".into()));
    }
    for raid in [rules.raids.normal, rules.raids.peaceful, rules.raids.hard] {
        if !(1..=16).contains(&raid.count) || !(0.05..=100.0).contains(&raid.pace)
            || !(1..=8).contains(&raid.radius) || !(0..=32).contains(&raid.padding)
            || raid.health.is_some_and(|v| !(0.01..=100.0).contains(&v))
            || raid.armor.is_some_and(|v| !(0.0..=100.0).contains(&v)) {
            return Err(AssetError::Definition("sh_core:modifiers.raids 的人数、频率或落位范围无效".into()));
        }
    }
    if let Some(cfg) = rules.affinity
        && (!(0.1..=64.0).contains(&cfg.radius) || !(0.01..=8760.0).contains(&cfg.hours)
            || cfg.work.iter().chain(&cfg.combat).any(|v| !v.is_finite())) {
        return Err(AssetError::Definition("sh_core:modifiers.affinity 的距离、时长或属性无效".into()));
    }
    if rules.shield_bash.is_some_and(|s| s.seconds == 0 || !(0.0..=0.9).contains(&s.fraction)) {
        return Err(AssetError::Definition("sh_core:modifiers 的盾击减速无效".into()));
    }
    for (job, g) in &rules.growth {
        if [g.damage, g.health, g.speed, g.range].iter().any(|v| !v.is_finite() || *v < 0.0) {
            return Err(AssetError::Definition(format!("{job} 的逐级成长必须是非负数")));
        }
    }
    let valid = |value: f32| value.is_finite() && value >= 0.0;
    if rules.quality.fixture_durability.iter().any(|&v| !valid(v) || v == 0.0) {
        return Err(AssetError::Definition("fixture_durability 必须提供四个正倍率".into()));
    }
    for (point, curve) in CURVES {
        let defaults = *curve(&mut rules.quality);
        if !defaults.into_iter().all(valid) {
            return Err(AssetError::Definition(format!("{point:?} 的品质倍率必须是非负数")));
        }
        if resources.native.hooks(point).is_empty() { continue; }
        if rules.item_quality.is_empty() { rules.item_quality.resize(resources.items.len(), rules.quality); }
        for (def, row) in resources.items.iter().zip(&mut rules.item_quality) {
            let relevant = match point {
                Point::FoodShelfLife => def.meta.decay.is_some(),
                Point::FoodSatiety | Point::FoodBuffDuration => def.meta.food.is_some(),
                _ => def.meta.siege_gizmo.is_some(),
            };
            if !relevant { continue; }
            for (i, value) in curve(row).iter_mut().enumerate() {
                let uri = def.uri.as_str();
                let mut call = Call::new(uri, f64::from(*value));
                call.args[0] = (i + 1) as f64;
                *value = resources.native.numeric(point, call, uri, |v| v) as f32;
                if !valid(*value) {
                    return Err(AssetError::Definition(format!("{} 的 {point:?} 返回无效倍率 {value}", def.uri)));
                }
            }
        }
    }
    Ok(rules)
}
