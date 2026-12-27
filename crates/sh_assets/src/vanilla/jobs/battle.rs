use crate::i18n as lang;
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use super::{JobAura, parse_modifier};

//同一件法典可同时用于近战和治疗，二者的作用距离独立。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HealingItem {
    pub amount: f32,
    pub range: f32,
}

//职业未指定姿态时沿用被动状态。
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CombatStance {
    #[default]
    Passive,
    Defensive,
    Aggressive,
}

//暴脾气受击时先发怒，状态自然结束后再进入疲惫期。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct HotheadRules {
    pub furious_hours: f32,
    pub furious_damage: f32,
    pub keep_furious: bool,
    pub winded_hours: f32,
    pub winded_damage: f32,
    pub keep_winded: bool,
}

impl HotheadRules {
    pub const TRAIT: &str = "stonehearth:traits:hothead";

    //沿特质的受击效果和冷却引用读取时长及武器基础伤害修正。
    fn read(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let definition = registry.load_merged_json(vfs, Self::TRAIT)?;
        let on_hit = definition["data"]["on_hit_buff"].as_str()
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_impact_hit_buff", &[format_args!("{}", Self::TRAIT)])))?;
        let furious = registry.load_merged_json(vfs, on_hit)?;
        let cooldown = furious["cooldown_buff"].as_str()
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_cooling_effect", &[format_args!("{on_hit}")])))?;
        let winded = registry.load_merged_json(vfs, cooldown)?;
        let values = |uri: &str, effect: &Value| -> Result<(f32, f32)> {
            let hours = effect["duration"].as_str().and_then(crate::vanilla::constants::parse_duration_hours)
                .filter(|h| h.is_finite() && *h > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.invalid_duration", &[format_args!("{uri}")])))?;
            let damage = parse_modifier(&effect["modifiers"], uri, "multiplicative_dmg_modifier", "add")?
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.amendments_injuries_due_lack_weapons", &[format_args!("{uri}")])))?;
            Ok((hours, damage))
        };
        let (furious_hours, furious_damage) = values(on_hit, &furious)?;
        let (winded_hours, winded_damage) = values(cooldown, &winded)?;
        //仅移除明确标为不持久的状态，不触发自然到期的冷却。
        Ok(Self {
            furious_hours, furious_damage, keep_furious: furious["persistent"] != false,
            winded_hours, winded_damage, keep_winded: winded["persistent"] != false,
        })
    }
}

//职业自带装备和仓库领用物从同一实体字段读取，近战距离与治疗法术的范围分开。
#[derive(Debug, Default, Clone, Copy, Serialize)]
pub struct BattleItem {
    pub damage: f32,
    pub armor: f32,
    pub range: f32,
    pub healing: Option<HealingItem>,
}

impl BattleItem {
    //职业书籍同时提供施法距离和近战距离，只有飞行实体使用远程数值。
    pub(crate) fn read(doc: &Value) -> Result<Self> {
        let data = &doc["entity_data"];
        let weapon = &data["stonehearth:combat:weapon_data"];
        let healing = if let Some(info) = data.get("stonehearth:combat:healing_data") {
            let positive = |field: &Value, key: &str| field[key].as_f64().map(|n| n as f32)
                .filter(|n| n.is_finite() && *n > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.therapeutic_equipment_positive", &[format_args!("{key}")])));
            Some(HealingItem { amount: positive(info, "base_healing")?, range: positive(weapon, "range")? })
        } else { None };
        let ranged = weapon.get("projectile_speed").is_some();
        let damage = if ranged { weapon.get("base_ranged_damage").or_else(|| weapon.get("base_damage")) }
            else { weapon.get("base_damage") };
        let range = &weapon[if ranged { "range" } else { "reach" }];
        let armor = &data["stonehearth:combat:armor_data"]["base_damage_reduction"];
        Ok(Self {
            damage: damage.and_then(Value::as_f64).unwrap_or_default() as f32,
            armor: armor.as_f64().unwrap_or_default() as f32,
            range: range.as_f64().unwrap_or_default() as f32,
            healing,
        })
    }
}

//共享的角色属性与基础距离，职业加成在各王国的等级表上单独编译。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct BattleRules {
    pub panic: super::PanicRules,
    pub alert: super::AlertRules,
    pub hothead: HotheadRules,
    pub muscle_factor: f32,
    pub muscle_base: f32,
    pub human_reach: f32,
    pub sight_sq: f32,
    //地面探索按天气缩放，个人战斗感知仍使用实体的 sight 传感器。
    pub terrain_sight: f32,
    pub camp_vision_padding: u16,
    pub visibility_step: u16,
    pub visibility_minutes: u16,
    pub monster_sight: f32,
    pub defense_radius: i32,
    pub formation_spacing: i32,
    pub arrival_sq: f32,
    pub join_combat_sq: f32,
    pub join_stop_sq: f32,
    pub min_menace: f32,
    pub town_threat_threshold: f32,
    pub threat_escaped_seconds: f32,
    pub retaliation_seconds: f32,
    pub attack_recovery: f32,
    pub melee_margin: f32,
    pub kite_margin: f32,
}

impl BattleRules {
    //肌力先按属性常量计算，再与职业对基础伤害的加成合并。
    pub(crate) fn read(vfs: &ModVfs, registry: &ModRegistry, constants: &Value, human: &Value, monster: &Value) -> Result<Self> {
        let number = |data: &Value, key: &str| data[key].as_f64().map(|v| v as f32)
            .filter(|v| v.is_finite()).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_effective_combat_parameters", &[format_args!("{key}")])));
        let distance_sq = |key: &str| {
            let n = number(&constants["combat"], key)?;
            if n <= 0.0 || !(n * n).is_finite() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.valid_straight_distance", &[format_args!("{key}")])));
            }
            Ok(n * n)
        };
        let join_combat_sq = distance_sq("JOIN_COMBAT_DISTANCE")?;
        let join_stop_sq = distance_sq("JOIN_COMBAT_STOP_DISTANCE")?;
        if join_stop_sq > join_combat_sq {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.support_stop_distance_cannot_greater").into()));
        }
        let attack_recovery = number(&constants["combat"], "GLOBAL_ATTACK_RECOVERY_MS")? / 1000.0;
        let town_threat_threshold = number(&constants["combat"], "TOWN_THREAT_THRESHOLD")?;
        let threat_escaped_seconds = number(&constants["combat"], "THREAT_ESCAPED_MS")? / 1000.0;
        if town_threat_threshold < 0.0 || threat_escaped_seconds < 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.urban_engagement_threat_threshold_waiting").into()));
        }
        let melee_margin = number(&constants["combat"], "MELEE_RANGE_MARGIN")?;
        let kite_margin = number(&constants["combat"], "KITE_RANGE_MARGIN")?;
        if attack_recovery < 0.0 || melee_margin < 0.0 || kite_margin < 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.time_recovery_attack_distance_reserved").into()));
        }
        let visibility = |key: &str| constants["terrain"][key].as_u64().and_then(|n| u16::try_from(n).ok())
            .filter(|&n| n > 0).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_landscape_view_positive", &[format_args!("{key}")])));
        Ok(Self {
            panic: super::PanicRules::read(vfs, registry, &constants["combat"], human)?,
            alert: super::AlertRules::read(vfs, registry, &constants["combat"])?,
            hothead: HotheadRules::read(vfs, registry)?,
            attack_recovery, melee_margin, kite_margin, town_threat_threshold, threat_escaped_seconds,
            muscle_factor: number(&constants["attribute_effects"], "MUSCLE_MELEE_MULTIPLIER")?,
            muscle_base: number(&constants["attribute_effects"], "MUSCLE_MELEE_MULTIPLIER_BASE")?,
            human_reach: number(&human["entity_data"], "stonehearth:entity_reach")?,
            sight_sq: Self::sight(human, lang::tr("assets.vanilla.citizens"))?.powi(2),
            terrain_sight: f32::from(visibility("SIGHT_RADIUS")?),
            camp_vision_padding: visibility("CAMP_VISION_PADDING")?,
            visibility_step: visibility("VISIBILITY_STEP")?,
            visibility_minutes: visibility("VISIBILITY_REFRESH_MINUTES")?,
            monster_sight: Self::sight(monster, lang::tr("assets.vanilla.monster"))?,
            defense_radius: constants["combat"]["PARTY_DEFENSE_RADIUS"].as_u64()
                .and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.party_defense_radius_must_positive").into()))?,
            formation_spacing: constants["patrolling"]["SPACING"].as_u64()
                .and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.must_positive_integer").into()))?,
            arrival_sq: distance_sq("PARTY_ARRIVAL_DISTANCE")?,
            join_combat_sq,
            join_stop_sq,
            min_menace: number(&constants["combat"], "MIN_MENACE_FOR_COMBAT")?,
            retaliation_seconds: constants["combat"]["RETALIATION_WINDOW_MS"].as_u64()
                .filter(|n| *n > 0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.retaliation_window_ms_must_positive").into()))? as f32 / 1000.0,
        })
    }

    //普通远程战斗包允许在恢复期后撤，禁用后撤的职业用独立的行为包。
    pub(crate) fn can_kite(abilities: &Value) -> bool {
        abilities.pointer("/components/stonehearth:equipment_piece/injected_ai/ai_packs")
            .and_then(Value::as_array).is_some_and(|packs| packs.iter().any(|s| s == "stonehearth:ai_pack:ranged_combat"))
    }

    //读取实体合并后的感知半径，物种自己的范围优先于基础模板。
    pub(crate) fn sight(entity: &Value, name: &str) -> Result<f32> {
        entity.pointer("/components/sensor_list/sensors/sight/radius")
            .and_then(Value::as_f64).map(|n| n as f32).filter(|n| *n > 0.0 && (n * n).is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_valid_field_view_radius", &[format_args!("{name}")])))
    }
}

//静态加值按职业等级展开。高阶效果撤销对应低阶效果，其他系继续保留。
#[derive(Debug, Clone, Copy, Default, Serialize)]
pub struct BattleBenefits {
    pub muscle: f32,
    pub willpower: f32,
    pub collapse_loss: f32,
    pub debuff_resistance: f32,
    pub stamina: f32,
    pub courage: f32,
    pub menace: f32,
    pub dodge: f32,
    pub damage: f32,
    pub armor: f32,
    pub target_armor: f32,
    pub range: f32,
    pub speed: f32,
    pub aura: Option<JobAura>,
}

impl BattleBenefits {
    pub const NONE: Self = Self {
        muscle: 0.0, willpower: 0.0, collapse_loss: 0.0, debuff_resistance: 0.0,
        stamina: 0.0, courage: 0.0, menace: 0.0, dodge: 0.0, damage: 0.0, armor: 0.0,
        target_armor: 0.0, range: 0.0, speed: 0.0, aura: None,
    };

    //只累计本级仍然生效的增益，光环的作用对象和半径来自同一份定义。
    pub(super) fn apply(&mut self, registry: &ModRegistry, vfs: &ModVfs, name: &str, doc: &Value, chained: bool) -> Result<()> {
        self.apply_stats(doc, name)?;
        if doc["script"] == "stonehearth:buff_scripts:aura" {
            let info = &doc["script_info"];
            let effect = info["aura_buff"].as_str().ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.courage_missing_aura_buff", &[format_args!("{name}")])))?;
            let buff = registry.load_merged_json(vfs, effect)?;
            let amount = parse_modifier(&buff["modifiers"], effect, "courage", "add")?
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.courage_missing_source_add", &[format_args!("{effect}")])))?;
            self.aura = Some(JobAura::read(name, info, effect, &buff, amount, chained)?);
        }
        Ok(())
    }

    //累加历史职业授予的常驻属性，光环只按现职生效。
    pub fn add_training(&mut self, other: &Self) {
        self.muscle += other.muscle;
        self.willpower += other.willpower;
        self.collapse_loss += other.collapse_loss;
        self.debuff_resistance += other.debuff_resistance;
        self.stamina += other.stamina;
        self.courage += other.courage;
        self.menace += other.menace;
        self.dodge += other.dodge;
        self.damage += other.damage;
        self.armor += other.armor;
        self.target_armor += other.target_armor;
        self.range += other.range;
        self.speed += other.speed;
    }

    //每个被动效果只影响定义声明的属性。
    pub(super) fn apply_stats(&mut self, doc: &Value, uri: &str) -> Result<()> {
        for (name, value) in [
            ("muscle", &mut self.muscle), ("willpower", &mut self.willpower),
            ("additive_guts_subtraction_modifier", &mut self.collapse_loss),
            ("debuff_resistance", &mut self.debuff_resistance),
            ("stamina", &mut self.stamina), ("courage", &mut self.courage),
            ("menace", &mut self.menace), ("dodge_chance", &mut self.dodge), ("speed", &mut self.speed),
            ("multiplicative_dmg_modifier", &mut self.damage),
            ("multiplicative_armor_modifier", &mut self.armor),
            ("multiplicative_target_armor_modifier", &mut self.target_armor),
            ("additive_weapon_range_modifier", &mut self.range),
        ] {
            if let Some(delta) = parse_modifier(&doc["modifiers"], uri, name, "add")? {
                *value += delta;
            }
        }
        Ok(())
    }
}
