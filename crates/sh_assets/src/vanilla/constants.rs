use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

// 建材资源与堆叠汇率定义（来自 resource_constants.json）
#[derive(Debug, Clone)]
pub struct ResourceStackRule {
    pub tag: String,
    pub name: Option<String>,
    pub icon: Option<String>,
    pub stacks: u32,
    pub builder_icon: Option<String>,
    pub builder_icon_hover: Option<String>,
    pub builder_sound_uri: Option<String>,
    pub default_resource_uri: String,
    pub auto_queue_crafter_job: Option<String>,
}

//矿石与荒野沿用模组定义的采样范围、阈值和图标。
#[derive(Debug, Clone, serde::Deserialize)]
pub struct HeatLevel {
    pub max: f32,
    pub heatmap_color: [u8; 4],
    pub icon: String,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct OreMap {
    pub base_depth: i32,
    pub sample_radius: i32,
    pub levels: Vec<HeatLevel>,
}

#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub struct WildernessMap {
    pub sample_radius: i32,
    pub sample_denominator: f32,
    pub levels: Vec<HeatLevel>,
}

//从核心 JSON 编译的全局玩法常数表
#[derive(Debug, Clone)]
pub struct VanillaConstants {
    // 历法常数（ticks_per_second=9 => 1游戏小时=32.4s，每月7天，每年84天）
    pub ticks_per_second: f32,
    pub sim_secs_per_hour: f32,
    pub days_per_month: u8,
    pub months_per_year: u8,
    pub start_year: u32,
    pub encounter_day_offset: i32,
    pub start_hour: f32,
    pub sunrise_start: f32,
    pub sunrise_hour: f32,
    pub sunrise_end: f32,
    pub sunset_hour: f32,
    pub season_transition: super::landscape_entities::Transition,
    pub(super) default_gender: String,

    pub mood: super::mood::MoodRules,
    pub animal_care: crate::gameplay::AnimalCareRules,
    pub healing: super::jobs::HealingRules,
    pub battle: super::jobs::BattleRules,
    pub melee: super::jobs::MeleeRules,
    pub cleric_spell: super::jobs::ClericSpell,
    pub archery: super::jobs::Archery,
    pub engineer: super::jobs::EngineerRules,
    pub experience: super::jobs::ExperienceRules,
    pub job_text: super::jobs::JobText,
    pub shop: super::shop::ShopRules,

    // 居民基础生存与背包常数
    pub backpack_capacity: usize,
    pub heatmaps: Option<(OreMap, WildernessMap)>,
    pub meals: super::meals::MealRules,
    pub sleep: super::sleep::SleepRules,
    pub social: super::social::SocialRules,
    pub default_max_citizens: usize,
    pub default_inventory_capacity: usize,

    //施工规则和采矿常数。
    pub construction: super::construction::ConstructionRules,
    pub hydrology: super::hydrology::HydrologyRules,
    pub recent_template_count: usize,
    pub structure_worth: f64,
    pub restock_max_extra: usize,
    pub restock_failed_delay_mins: f32,
    pub restock_novel_max: u32,
    pub restock_plentiful_min: u32,
    pub restock_path_length: f32,

    //制作与品质常数
    pub workshop: super::workshop::WorkshopRules,
    pub fields: super::farming::FieldScoring,

    // 建材堆叠汇率（wood/stone/clay=60, clay_brick=120）
    pub stack_rules: HashMap<String, ResourceStackRule>,
}

impl VanillaConstants {
    //施工和工坊共用资源包常量与核心包定义。
    fn with_rules(mood: super::mood::MoodRules, fields: super::farming::FieldScoring, workshop: super::workshop::WorkshopRules, construction: super::construction::ConstructionRules,
                  hydrology: super::hydrology::HydrologyRules,
                  meals: super::meals::MealRules, sleep: super::sleep::SleepRules, social: super::social::SocialRules,
                  animal_care: crate::gameplay::AnimalCareRules, healing: super::jobs::HealingRules, battle: super::jobs::BattleRules,
                  melee: super::jobs::MeleeRules,
                  cleric_spell: super::jobs::ClericSpell, archery: super::jobs::Archery,
                  engineer: super::jobs::EngineerRules, experience: super::jobs::ExperienceRules, job_text: super::jobs::JobText,
                  shop: super::shop::ShopRules, season_transition: super::landscape_entities::Transition,
                  default_gender: &str, recent_template_count: usize) -> Self {
        Self {
            social,
            animal_care,
            healing,
            battle,
            melee,
            cleric_spell,
            archery,
            engineer,
            experience,
            job_text,
            shop,
            fields,
            ticks_per_second: 9.0,
            sim_secs_per_hour: 32.4,
            days_per_month: 7,
            months_per_year: 12,
            start_year: 1000,
            encounter_day_offset: 0,
            start_hour: 8.0,
            sunrise_start: 5.0,
            sunrise_hour: 6.0,
            sunrise_end: 7.0,
            sunset_hour: 22.0,
            season_transition,
            default_gender: default_gender.to_owned(),
            mood,
            backpack_capacity: 4,
            heatmaps: None,
            meals,
            sleep,
            default_max_citizens: 30,
            default_inventory_capacity: 3000,
            construction,
            hydrology,
            recent_template_count,
            structure_worth: 2.0,
            restock_max_extra: 3,
            restock_failed_delay_mins: 10.0,
            restock_novel_max: 0,
            restock_plentiful_min: 50,
            restock_path_length: 1000.0,
            workshop,
            stack_rules: HashMap::new(),
        }
    }

    //常量只读取一次，工作台和其他模拟系统共用同一份合并结果。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &crate::defs::ResourceCatalog) -> crate::error::Result<Self> {
        let doc = registry.load_merged_json(vfs, "stonehearth/data/constants.json")?;
        let c = &doc["constants"];
        let human = registry.load_merged_json(vfs, "stonehearth/mixins/base_human/base_human.json")?;
        let monster = registry.load_merged_json(vfs, "stonehearth:mixins:monster")?;
        let battle = super::jobs::BattleRules::read(vfs, registry, c, &human, &monster)?;
        let mut out = Self::with_rules(
            super::mood::MoodRules::load(vfs, registry, c)?,
            super::farming::FieldScoring::read(&c["farming"])?,
            super::workshop::WorkshopRules::load(vfs, registry, c)?,
            super::construction::ConstructionRules::load(vfs, registry, c)?,
            super::hydrology::HydrologyRules::read(&c["hydrology"])?,
            super::meals::MealRules::load(vfs, registry, c, &human, resources)?,
            super::sleep::SleepRules::load(vfs, registry, c, &human)?,
            super::social::SocialRules::load(vfs, registry, c, &human)?,
            crate::gameplay::AnimalCareRules::read(c)?,
            super::jobs::HealingRules::read(c, battle.sight_sq)?,
            battle,
            super::jobs::MeleeRules::load(vfs, registry, c)?,
            super::jobs::ClericSpell::load(vfs, registry, &c["effects"])?,
            super::jobs::Archery::load(vfs, registry, resources)?,
            super::jobs::EngineerRules::load(vfs, registry, c)?,
            super::jobs::ExperienceRules::read(vfs, registry, c)?,
            super::jobs::JobText::read(vfs, registry, &human)?,
            super::shop::ShopRules::load(vfs, registry, &c["shop"])?,
            super::landscape_entities::Transition::read(&c["seasons"])?,
            c["population"]["DEFAULT_GENDER"].as_str().filter(|s| !s.is_empty())
                .ok_or_else(|| crate::error::AssetError::Definition(lang::tr("assets.vanilla.population_default_gender_missing_default").into()))?,
            c["building"]["templates"]["RECENTLY_USED"].as_u64().and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| crate::error::AssetError::Definition(lang::tr("assets.vanilla.building_templates_recently_used_must").into()))?,
        );
        if registry.summaries().iter().any(|m| m.namespace == "stonehearth_ace") {
            let uri = "stonehearth_ace:data:constants";
            let data = registry.load_merged_json(vfs, uri)?;
            let values = &data["constants"];
            let (ore, wild): (OreMap, WildernessMap) = serde_json::from_value(serde_json::json!([
                values["heatmaps"]["ore"], values["wilderness"]
            ])).map_err(|source| crate::error::AssetError::Json { uri: uri.into(), source })?;
            if !(1..=32).contains(&ore.sample_radius) || !(1..=32).contains(&wild.sample_radius)
                || ore.base_depth <= 0 || wild.sample_denominator <= 0.0 || ore.levels.is_empty() || wild.levels.is_empty() {
                return Err(crate::error::AssetError::Definition(format!("{uri} 热力图采样参数无效")));
            }
            out.heatmaps = Some((ore, wild));
        }
        out.load_calendar(vfs, registry)?;
        out.load_constants(c);
        out.load_base_human(&human);
        out.load_resource_constants(vfs, registry)?;
        match registry.load_merged_json(vfs, "stonehearth:build2:entities:structure") {
            Ok(doc) => out.structure_worth = doc.pointer("/entity_data/stonehearth:net_worth/value_in_gold")
                .and_then(Value::as_f64).unwrap_or(1.0),
            Err(e) => log::error!("{}", lang::trf("assets.vanilla.failed_read_unit_price_original", &[format_args!("{e}")])),
        }
        Ok(out)
    }

    //原版选址从季节过渡结束时起算，遭遇的天数以日历定义中的起始月、日为零点。
    fn load_calendar(&mut self, vfs: &ModVfs, registry: &ModRegistry) -> crate::error::Result<()> {
        let doc = registry.load_merged_json(vfs, "stonehearth/data/calendar/calendar_constants.json")?;
        if let Some(tps) = doc.get("ticks_per_second").and_then(|v| v.as_f64()) {
            let tps = (tps as f32).max(1.0);
            self.ticks_per_second = tps;
            //按日历定义将作物生长用的游戏时间换算为模拟秒。
            let secs_per_min = doc.get("seconds_per_minute").and_then(|v| v.as_f64()).unwrap_or(60.0) as f32;
            let mins_per_hour = doc.get("minutes_per_hour").and_then(|v| v.as_f64()).unwrap_or(60.0) as f32;
            self.sim_secs_per_hour = (secs_per_min * mins_per_hour) / (tps * 12.345679);
            //默认时钟每个游戏小时使用 32.4 模拟秒。
            if (tps - 9.0).abs() < 0.01 {
                self.sim_secs_per_hour = 32.4;
            }
        }
        if let Some(d) = doc.get("days_per_month").and_then(|v| v.as_u64()) {
            self.days_per_month = d.max(1) as u8;
        }
        if let Some(m) = doc.get("months_per_year").and_then(|v| v.as_u64()) {
            self.months_per_year = m.max(1) as u8;
        }
        let start = |key: &str| doc["start"][key].as_u64().and_then(|v| i32::try_from(v).ok())
            .ok_or_else(|| crate::error::AssetError::Definition(format!("日历起点 start.{key} 必须是非负整数")));
        self.encounter_day_offset = (self.season_transition.duration / 24.0) as i32
            - (start("month")? * i32::from(self.days_per_month) + start("day")?);
        if let Some(y) = doc.pointer("/start/year").and_then(|v| v.as_u64()) {
            self.start_year = y as u32;
        }
        if let Some(h) = doc.pointer("/start/hour").and_then(|v| v.as_f64()) {
            self.start_hour = h as f32;
        }
        for (key, hour) in [
            ("sunrise_start", &mut self.sunrise_start), ("sunrise", &mut self.sunrise_hour),
            ("sunrise_end", &mut self.sunrise_end), ("sunset_end", &mut self.sunset_hour),
        ] {
            if let Some(v) = doc["event_times"][key].as_f64() { *hour = v as f32; }
        }
        Ok(())
    }

    //解析人口和仓储的共用数值。
    fn load_constants(&mut self, c: &Value) {
        if let Some(p) = c.pointer("/population/DEFAULT_MAX_CITIZENS").and_then(|v| v.as_u64()) {
            self.default_max_citizens = p.max(5) as usize;
        }
        if let Some(n) = c.pointer("/inventory/MAX_COUNT_FOR_NOVEL_ITEMS").and_then(|v| v.as_u64()) {
            self.restock_novel_max = n as u32;
        }
        if let Some(n) = c.pointer("/inventory/MIN_COUNT_FOR_PLENTIFUL_ITEMS").and_then(|v| v.as_u64()) {
            self.restock_plentiful_min = n as u32;
        }
        if let Some(n) = c.pointer("/inventory/MAX_SIGNIFICANT_PATH_LENGTH").and_then(|v| v.as_f64()) {
            self.restock_path_length = n as f32;
        }
        if let Some(extra) = c.pointer("/inventory/restock_director/MAX_EXTRA_ITEMS").and_then(|v| v.as_u64()) {
            self.restock_max_extra = extra as usize;
        }
        if let Some(delay) = c.pointer("/inventory/restock_director/FAILED_ITEM_REQUEUE_DELAY").and_then(|v| v.as_str()) {
            self.restock_failed_delay_mins = parse_duration_minutes(delay).unwrap_or(10.0);
        }
    }

    //居民属性与进食规则共用同一份已合并的人物数据。
    fn load_base_human(&mut self, doc: &Value) {
        if let Some(cap) = doc.pointer("/components/stonehearth:storage/capacity").and_then(|v| v.as_u64()) {
            self.backpack_capacity = cap.max(1) as usize;
        }
    }

    //配方和建筑共用资源表。无堆叠字段的普通物品按件计数。
    fn load_resource_constants(&mut self, vfs: &ModVfs, registry: &ModRegistry) -> crate::error::Result<()> {
        use crate::error::AssetError;
        let doc = registry.load_merged_json(vfs, "stonehearth/data/resource_constants.json")?;
        let map = doc.get("resources").and_then(Value::as_object)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.resources_contans_json_missing_resourcees").into()))?;
        for (tag, val) in map {
            let stacks = match val.get("stacks") {
                None => 1,
                Some(n) => n.as_u64().and_then(|n| u32::try_from(n).ok()).filter(|&n| n > 0)
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.stacks_should_positive", &[format_args!("{tag}")])))?,
            };
            let default_uri = val
                .get("default_resource")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string();
            let auto_job = val
                .get("auto_queue_crafter_job")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            self.stack_rules.insert(
                tag.clone(),
                ResourceStackRule {
                    tag: tag.clone(),
                    name: val.get("name").and_then(Value::as_str).map(crate::i18n::resolve_text),
                    icon: val.get("icon").and_then(Value::as_str).map(|path| path.trim_start_matches('/').to_owned()),
                    stacks,
                    builder_icon: val.get("builder_icon").and_then(Value::as_str).map(|s| s.trim_start_matches('/').to_owned()),
                    builder_icon_hover: val.get("builder_icon_hover").and_then(Value::as_str).map(|s| s.trim_start_matches('/').to_owned()),
                    builder_sound_uri: val.get("builder_sound_uri").and_then(Value::as_str).map(str::to_owned),
                    default_resource_uri: default_uri,
                    auto_queue_crafter_job: auto_job,
                },
            );
        }
        Ok(())
    }
}

//解析时长字符串（如 "10m", "2h", "30s", "1d", "45m+5m"）为游戏分钟数
pub fn parse_duration_minutes(raw: &str) -> Option<f32> {
    let head = raw.split('+').next()?.trim().to_ascii_lowercase();
    if let Some(v) = head.strip_suffix('d').and_then(|s| s.parse::<f32>().ok()) {
        return Some(v * 24.0 * 60.0);
    }
    if let Some(v) = head.strip_suffix('h').and_then(|s| s.parse::<f32>().ok()) {
        return Some(v * 60.0);
    }
    if let Some(part) = head.strip_suffix('m') {
        //城镇庆典把小时和分钟写在同一段，例如 1h15m。
        let (hours, minutes) = part.split_once('h').unwrap_or(("0", part));
        return Some(hours.parse::<f32>().ok()? * 60.0 + minutes.parse::<f32>().ok()?);
    }
    if let Some(v) = head.strip_suffix('s').and_then(|s| s.parse::<f32>().ok()) {
        return Some(v / 60.0);
    }
    None
}

//解析时长字符串为游戏小时数
pub fn parse_duration_hours(raw: &str) -> Option<f32> {
    parse_duration_minutes(raw).map(|m| m / 60.0)
}

//游戏内的等待周期保留分钟精度，分别返回固定时长和随机上限。
pub(crate) fn wait_hours(raw: &str) -> Option<[f32; 2]> {
    let (base, extra) = raw.split_once('+').unwrap_or((raw, "0h"));
    if extra.contains('+') { return None; }
    let base = parse_duration_hours(base).filter(|h| h.is_finite() && *h > 0.0)?;
    let extra = parse_duration_hours(extra).filter(|h| h.is_finite() && *h >= 0.0)?;
    Some([base, extra])
}

// 辅助从 JSON 提取材质标签数组或空格分隔字符串
pub fn extract_material_tags(val: Option<&Value>) -> Vec<String> {
    let mut out = Vec::new();
    let Some(v) = val else {
        return out;
    };
    match v {
        Value::Array(arr) => {
            for item in arr {
                if let Some(s) = item.as_str() {
                    let trimmed = s.trim();
                    if !trimmed.is_empty() {
                        out.push(trimmed.to_ascii_lowercase());
                    }
                }
            }
        }
        Value::String(s) => {
            for tok in s.split_whitespace() {
                let t = tok.trim();
                if !t.is_empty() {
                    out.push(t.to_ascii_lowercase());
                }
            }
        }
        _ => {}
    }
    out
}
