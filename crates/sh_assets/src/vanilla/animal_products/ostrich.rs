use crate::i18n as lang;
use super::{AssetError, Renewal, ResourceId, Result, Sources, TableReader, Value, renewal, renewal_hours};
use crate::vanilla::items;
use serde::Serialize;

//宠物产下的受精蛋按实体定义孵化，成年后使用普通鸵鸟的属性和产物。
#[derive(Debug, Clone, Serialize)]
pub struct OstrichFamily {
    pub pet: ResourceId,
    pub pet_eggs: Renewal,
    pub egg: ResourceId,
    pub hatch: (f32, u32),
    pub mature: (f32, u32),
    pub young_health: f32,
    pub young_speed: f32,
    #[serde(skip)]
    pub egg_model: String,
    #[serde(skip)]
    pub young_model: String,
    #[serde(skip)]
    pub young_name: String,
    #[serde(skip)]
    pub adult_model: String,
    #[serde(skip)]
    pub young_scale: f32,
    #[serde(skip)]
    pub adult_scale: f32,
}

//在加载时核对下一阶段的实体和时长，模拟只保留游戏小时与浮动秒数。
fn growth<'a>(doc: &'a Value, stage: &str, uri: &str) -> Result<(&'a str, (f32, u32))> {
    let data = &doc["entity_data"]["stonehearth:evolve_data"];
    let invalid = || AssetError::Definition(lang::trf("assets.vanilla.s_invalid_growth_definition", &[format_args!("{uri}"), format_args!("{stage}")]));
    if data["current_stage"] != stage { return Err(invalid()); }
    let next = data["next_stage"].as_str().ok_or_else(invalid)?;
    let duration = data["evolve_time"].as_str().and_then(renewal_hours).ok_or_else(invalid)?;
    Ok((next, duration))
}

impl OstrichFamily {
    //按蛋、幼鸟、成年顺序加载。宠物的额外产物与野生个体分开抽取。
    pub(super) fn load(reader: &TableReader<'_>, src: &Sources, adult: &Value) -> Result<Self> {
        let load = |uri: &str| reader.registry.load_merged_json(reader.vfs, uri);
        let egg = reader.resources.find(&src.ostrich_egg)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.infertilized_eggs_unregistered", &[format_args!("{}", src.ostrich_egg)])))?;
        let egg_model = reader.resources.get(egg).meta.furniture.as_ref().filter(|f| f.placeable_on_ground)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.infertilized_eggs_lack_ground_set", &[format_args!("{}", src.ostrich_egg)])))?.placed_qb.clone();
        let egg_doc = load(&src.ostrich_egg)?;
        let (young_uri, hatch) = growth(&egg_doc, "egg", &src.ostrich_egg)?;
        let young = load(young_uri)?;
        let (adult_uri, mature) = growth(&young, "young", young_uri)?;
        if adult_uri != src.ostrich {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.adult_entities_inconsistencies", &[format_args!("{young_uri}"), format_args!("{adult_uri}"), format_args!("{}", src.ostrich)])));
        }
        let model = |uri: &str, doc: &Value| -> Result<(String, f32)> {
            let base = reader.registry.resolve_uri(uri, "")?;
            let path = reader.registry.entity_json_path_in(reader.vfs, &base);
            let qb = items::extract_qb_path(reader.vfs, reader.registry, doc, &path)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_ostrich_model", &[format_args!("{uri}")])))?;
            let scale = doc["components"]["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32;
            Ok((qb, scale))
        };
        let stat = |uri: &str, doc: &Value, name: &str| {
            doc["components"]["stonehearth:attributes"][name]["value"].as_f64()
                .map(|v| v as f32).filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_properties_invalid", &[format_args!("{uri}"), format_args!("{name}")])))
        };
        let (young_model, young_scale) = model(young_uri, &young)?;
        let (adult_model, adult_scale) = model(adult_uri, adult)?;
        let young_name = young["entity_data"]["stonehearth:catalog"]["display_name"].as_str()
            .map(crate::i18n::resolve_text).ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_juvenile_names", &[format_args!("{young_uri}")])))?;
        let pet = reader.resources.find(&src.ostrich_pet).filter(|&id| reader.resources.get(id).meta.pet.is_some())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.unregistered_ostrich_pets", &[format_args!("{}", src.ostrich_pet)])))?;
        Ok(Self {
            pet, pet_eggs: renewal(reader, &src.ostrich_pet, &load(&src.ostrich_pet)?)?,
            egg, hatch, mature, egg_model, young_model, young_name, adult_model, young_scale, adult_scale,
            young_health: stat(young_uri, &young, "max_health")?,
            young_speed: stat(young_uri, &young, "speed")?,
        })
    }
}
