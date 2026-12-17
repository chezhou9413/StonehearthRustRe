use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

mod thoughts;
pub use thoughts::MealThoughts;

//每日进食、重复菜品、换菜与饥饿的营养分值取自同一套原版常量。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct Nutrition {
    pub eat_once_today: i8,
    pub simple_eating_score_cap: u8,
    #[serde(rename = "HOMOGENEITY_THRESHHOLD")]
    pub repeat_count: u8,
    pub eat_same_foods: i8,
    pub eat_different_foods: i8,
    pub no_food_today: i8,
    pub eat_nutritious_food: i8,
    #[serde(rename = "NUTRITION_THRESHHOLD")]
    pub hearty_threshold: f32,
    pub malnourishment_penalty: i8,
}

//原版进食动作和饮食组件中的行为参数由核心包提供。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct MealBehavior {
    pub calorie_interval_seconds: [u16; 2],
    pub priority: super::NeedPriority,
    pub hunger_step: f32,
    pub mealtime_threshold: f32,
    pub recent_meal_discount: f32,
    pub ground_radius: [i32; 2],
    pub default_effect_loops: u8,
    camp_food: std::collections::BTreeMap<String, String>,
}

//原版居民属性、热量常量和进食动画在加载时一次编译。
#[derive(Clone, Debug, Serialize)]
pub struct MealRules {
    pub behavior: MealBehavior,
    pub nutrition: Nutrition,
    food_thoughts: std::collections::BTreeMap<String, String>,
    pub camp_food: Vec<(String, ResourceId)>,
    pub initial: f32,
    pub minimum: f32,
    pub maximum: f32,
    pub hungry: f32,
    pub famished: f32,
    pub starving: f32,
    pub hourly_loss: f32,
    pub hourly_health_loss: f32,
    pub decay_per_hour: f32,
    pub chair_threshold: f32,
    pub hours: [f32; 2],
    pub recent_hours: f32,
    pub thought_hours: f32,
    pub preference_bonus: f32,
    pub glutton_max: f32,
    pub glutton_burn: f32,
    pub animation_seconds: [[f32; 2]; 2],
    pub serving_seconds: f32,
}

//标明缺失数据所在的原始字段，避免默认值掩盖错误补丁。
fn number(doc: &Value, path: &str) -> Result<f32> {
    doc.pointer(path).and_then(Value::as_f64).map(|n| n as f32).filter(|n| n.is_finite())
        .ok_or_else(|| AssetError::Definition(format!("进食定义缺少有效数值 {path}")))
}

impl MealRules {
    //居民实体可覆盖共用的饥饿阈值与热量消耗，动作时长按性别和姿势分别读取。
    pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value, human: &Value, resources: &ResourceCatalog) -> Result<Self> {
        let behavior: MealBehavior = registry.definition(vfs, "sh_core:meals")?;
        let nutrition: Nutrition = serde_json::from_value(constants["score"]["nutrition"].clone())
            .map_err(|source| AssetError::Json { uri: "stonehearth/data/constants.json#score.nutrition".into(), source })?;
        if nutrition.repeat_count == 0 || nutrition.simple_eating_score_cap > 100 || nutrition.hearty_threshold < 0.0 {
            return Err(AssetError::Definition("营养评分的重复次数、每日得分上限或饱腹阈值不合理".into()));
        }
        let food_thoughts = serde_json::from_value(constants["thoughts"]["food_quality"].clone())
            .map_err(|source| AssetError::Json { uri: "stonehearth/data/constants.json#thoughts.food_quality".into(), source })?;
        let [short, long] = behavior.calorie_interval_seconds;
        if short == 0 || short > long {
            return Err(AssetError::Definition("sh_core:meals 的热量消耗间隔需要按升序填写正整数秒数".into()));
        }
        for def in &resources.items {
            if let Some(food) = &def.meta.food && food.quality_tier > 6 {
                return Err(AssetError::Definition(format!("{} 的食物口味等级 {} 超出 0 至 6", def.uri, food.quality_tier)));
            }
        }
        let mut camp_food = Vec::new();
        for (key, uri) in &behavior.camp_food {
            let Some(id) = resources.find(uri).filter(|id| resources.get(*id).meta.food.is_some()) else {
                return Err(AssetError::Definition(format!("sh_core:meals 营地餐食 {key} 指向无效食物 {uri}")));
            };
            camp_food.push((key.clone(), id));
        }
        let [near, far] = behavior.ground_radius;
        if near < 0 || far < near || behavior.default_effect_loops == 0
            || !(0.0..=1.0).contains(&behavior.mealtime_threshold)
            || !(0.0..=1.0).contains(&behavior.recent_meal_discount)
            || !(0.0..=1.0 / 3.0).contains(&behavior.hunger_step) || behavior.hunger_step == 0.0 {
            return Err(AssetError::Definition("sh_core:meals 的饥饿评分、地面用餐范围或动作次数无效".into()));
        }
        let personal = &human["entity_data"]["stonehearth:calories"];
        let threshold = |path: &str, key: &str| {
            if personal.pointer(path).is_some() { number(personal, path) } else { number(constants, key) }
        };
        let glutton = registry.load_merged_json(vfs, "stonehearth:traits:glutton")?;
        for id in resources.ids() {
            let def = resources.get(id);
            if let Some(effect) = def.meta.food.as_ref().and_then(|food| food.serving_effect.as_deref())
                && effect != "fiddle"
            {
                return Err(AssetError::Definition(format!("{} 的食物容器分餐动作无效或不支持 {effect:?}", def.uri)));
            }
        }
        //分餐在动作的响应帧结束，循环动画的尾帧不参与等待。
        let serving = registry.load_merged_json(vfs, "stonehearth/data/rigs/entities/humans/effects/fiddle.json")?;
        let serving_seconds = number(&serving, "/tracks/animation/response_frame")? / 30.0;
        if serving_seconds <= 0.0 {
            return Err(AssetError::Definition("分餐动作的响应帧必须大于零".into()));
        }
        let animation_seconds = [
            super::human_effect_seconds(vfs, registry, "eat")?,
            super::human_effect_seconds(vfs, registry, "sitting_on_chair_eat")?,
        ];
        let rules = Self {
            behavior, nutrition, food_thoughts, animation_seconds, serving_seconds, camp_food,
            initial: number(human, "/components/stonehearth:expendable_resources/resources/calories/initial_value")?,
            minimum: number(human, "/components/stonehearth:attributes/min_calories/value")?,
            maximum: number(human, "/components/stonehearth:attributes/max_calories/value")?,
            hungry: threshold("/hungry_threshold", "/food/HUNGRY")?,
            famished: threshold("/famished_threshold", "/food/FAMISHED")?,
            starving: threshold("/malnourished_threshold", "/food/MALNOURISHED")?,
            hourly_loss: threshold("/hourly_calorie_loss", "/food/HOURLY_ENERGY_LOSS")?,
            hourly_health_loss: number(constants, "/food/HOURLY_HP_LOSS")?,
            decay_per_hour: number(constants, "/food_decay/DEFAULT_DECAY_PER_HOUR")?,
            chair_threshold: number(constants, "/food/TOO_STARVING_TO_FIND_CHAIR_ENERGY")?,
            hours: [number(personal, "/breakfast_hour")?, number(personal, "/dinner_hour")?],
            recent_hours: number(constants, "/food/EATEN_RECENTLY_WINDOW")? / 3600.0,
            thought_hours: constants["food"]["MEAL_TIME_WINDOW"].as_str()
                .and_then(super::constants::parse_duration_hours)
                .ok_or_else(|| AssetError::Definition("food.MEAL_TIME_WINDOW 用餐时长无效".into()))?,
            preference_bonus: number(constants, "/food/PREFERRED_FOOD_BONUS")?,
            glutton_max: number(&glutton, "/attribute_modifiers/max_calories/multiply")?,
            glutton_burn: number(&glutton, "/attribute_modifiers/calorie_burn_multiplier/multiply")?,
        };
        if !(rules.minimum <= rules.starving && rules.starving < rules.famished && rules.famished < rules.hungry
            && rules.hungry < rules.maximum && rules.maximum > 0.0 && rules.maximum * rules.glutton_max > rules.hungry
            && (rules.minimum..=rules.maximum).contains(&rules.initial))
            || rules.hourly_loss < 0.0 || rules.hourly_health_loss < 0.0 || rules.glutton_burn < 0.0 || rules.decay_per_hour < 0.0
            || rules.hours.iter().any(|h| !(0.0..24.0).contains(h)) || rules.recent_hours < 0.0
            || !rules.thought_hours.is_finite() || rules.thought_hours <= 0.0 || rules.preference_bonus <= 0.0 {
            return Err(AssetError::Definition("居民热量上限、饥饿阈值、进食时间或倍率不合理".into()));
        }
        Ok(rules)
    }
}

impl ResourceCatalog {
    //各城使用同一份编译后的进食规则。
    pub fn meal_rules(&self) -> &MealRules {
        &self.vanilla.as_ref().expect("进食规则尚未编译").constants.meals
    }
}
