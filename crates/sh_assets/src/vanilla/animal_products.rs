use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::constants::parse_duration_hours;
use super::trapping::{Catalog, Species};
use super::treasure::{LootTable, TableReader};
use crate::defs::ResourceId;
use crate::error::{AssetError, Result};

mod hunting;
pub use hunting::{Avoidance, HuntSpecies};
mod migration;
pub use migration::{HuntCampaign, Migrant, Migration};
mod ostrich;
pub use ostrich::OstrichFamily;
mod pasture;
pub use pasture::PastureProducts;

//核心包只选择物种，产物、权重和次数由合并后的实体定义提供。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Sources {
    sheep: String,
    poyo: String,
    rabbit: String,
    fox: String,
    raccoon: String,
    squirrel: String,
    beetle: String,
    bitsy_ant: String,
    doodles: String,
    deer: String,
    caribou: String,
    boar: String,
    duckduck: String,
    ostrich: String,
    ostrich_pet: String,
    ostrich_egg: String,
}

//特质候选在读包时解析成物种或宠物目录编号，重复条目保留原有抽取权重。
#[derive(Debug, Clone, Copy, Serialize)]
pub enum Companion {
    Wild(Species),
    Pet(ResourceId),
}

//驯养动物沿用核心包的物种对应关系，外来宠物使用已编译的食性和模型。
fn companions(reader: &TableReader<'_>, wild: &[(Species, &str, &Value)]) -> Result<Vec<Companion>> {
    use Companion::*;
    let doc = reader.registry.load_merged_json(reader.vfs, "stonehearth:traits:animal_companion")?;
    let list = doc["data"]["possible_companions"].as_array().filter(|a| !a.is_empty())
        .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.possible_companions_animal_friends_need").into()))?;
    list.iter().map(|entry| {
        let uri = entry.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.patronage_id_s_working_copy", &[format_args!("{entry}")])))?;
        if let Some(&(kind, _, _)) = wild.iter().find(|s| s.1 == uri) { return Ok(Wild(kind)); }
        reader.resources.find(uri).filter(|&id| reader.resources.get(id).meta.pet.is_some()).map(Pet)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.candidacy_animal_friend_registered_domesticated", &[format_args!("{uri}")])))
    }).collect()
}

//主产物固定发放，附加产物单独抽取，允许抽到空项。
#[derive(Debug, Clone, Serialize)]
pub struct Product {
    pub item: ResourceId,
    pub extra: Option<LootTable>,
}

//再生周期的随机部分按游戏秒取整，再按物种的基础倍率换算。
#[derive(Debug, Clone, Serialize)]
pub struct Renewal {
    pub product: Product,
    pub hours: f32,
    pub jitter_seconds: u32,
    pub rate: f32,
}

//驯养和交易获得的宠物都使用本身的物种、基础属性和进食阈值。
#[derive(Debug, Clone, Serialize)]
pub struct PetDiet {
    pub species: String,
    pub health: f32,
    pub speed: f32,
    pub hungry: f32,
    pub malnourished: f32,
    pub mask: u64,
    pub hourly_loss: f32,
    pub radius: f32,
}

//按物种直接访问，认主后的日常消耗无需查找实体路径。
#[derive(Debug, Clone, Serialize)]
pub struct PetDiets {
    pub rabbit: PetDiet,
    pub fox: PetDiet,
    pub raccoon: PetDiet,
    pub squirrel: PetDiet,
    pub beetle: PetDiet,
    pub bitsy_ant: PetDiet,
    pub doodles: PetDiet,
    pub deer: PetDiet,
    pub caribou: PetDiet,
    pub koda: PetDiet,
    pub jacko: PetDiet,
    pub copper_whelp: PetDiet,
}

//同一只兔子在野外和牧场使用不同的产物表。
#[derive(Debug, Clone, Serialize)]
pub struct AnimalProducts {
    pub companions: Vec<Companion>,
    pub hunting: HuntCampaign,
    pub release_hours: f32,
    pub trapping: Catalog,
    pub pet_diets: PetDiets,
    pub sheep: Product,
    pub poyo: Product,
    pub rabbit: Product,
    pub wool: Renewal,
    pub eggs: Renewal,
    pub large_eggs: Option<Renewal>,
    pub ostrich_family: OstrichFamily,
    pub wild_rabbit: LootTable,
    pub fox: LootTable,
    pub raccoon: LootTable,
    pub squirrel: LootTable,
    pub beetle: LootTable,
    pub bitsy_ant: LootTable,
    pub doodles: LootTable,
    pub hunted_rabbit: HuntSpecies,
    pub hunted_fox: HuntSpecies,
    pub hunted_raccoon: HuntSpecies,
    pub hunted_squirrel: HuntSpecies,
    pub hunted_beetle: HuntSpecies,
    pub hunted_bitsy_ant: HuntSpecies,
    pub hunted_doodles: HuntSpecies,
    pub deer: HuntSpecies,
    pub caribou: HuntSpecies,
    pub boar: HuntSpecies,
    pub duckduck: HuntSpecies,
    pub ostrich: HuntSpecies,
}

//在加载期核实主产物和附加掉落，避免作业结束后才发现缺少物品。
fn product(reader: &TableReader<'_>, uri: &str, node: &Value) -> Result<Product> {
    let id = node["resource"].as_str().and_then(|key| reader.resources.find(key))
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.unregistered_animal_products", &[format_args!("{uri}"), format_args!("{}", node["resource"])])))?;
    let extra = node.get("resource_loot_table").map(|table| reader.read(uri, table)).transpose()?;
    Ok(Product { item: id, extra })
}

//通用时长解析只读取首段，这里分别校验基础时长和可选的随机区间。
fn renewal_hours(raw: &str) -> Option<(f32, u32)> {
    let mut parts = raw.split('+');
    let hours = parse_duration_hours(parts.next()?).filter(|h| h.is_finite() && *h > 0.0)?;
    let Some(random) = parts.next() else { return Some((hours, 0)) };
    let seconds = (f64::from(parse_duration_hours(random)?) * 3600.0).round();
    if parts.next().is_some() || !(1.0..=f64::from(u32::MAX)).contains(&seconds) { return None; }
    Some((hours, seconds as u32))
}

//只有实体组件上的再生节点实际运行，普通实体数据中的同名字段不产蛋。
fn renewal(reader: &TableReader<'_>, uri: &str, doc: &Value) -> Result<Renewal> {
    let node = &doc["components"]["stonehearth:renewable_resource_node"];
    renewal_for(uri, doc, product(reader, uri, node)?)
}

//直接产物和可继续采集的资源节点共用个体周期与物种倍率。
fn renewal_for(uri: &str, doc: &Value, product: Product) -> Result<Renewal> {
    let node = &doc["components"]["stonehearth:renewable_resource_node"];
    let (hours, jitter_seconds) = node["renewal_time"].as_str().and_then(renewal_hours)
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.other_organiser", &[format_args!("{uri}"), format_args!("{}", node["renewal_time"])])))?;
    //再生组件读取倍率时明确指定默认值为一，与繁育的属性默认值不同。
    let rate = match doc["components"]["stonehearth:attributes"].get("renewable_resource_rate_multiplier") {
        Some(attr) => attr["value"].as_f64().map(|v| v as f32).filter(|v| v.is_finite() && *v >= 0.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.regenerative_rate_must_non_negative", &[format_args!("{uri}")])))?,
        None => 1.0,
    };
    Ok(Renewal { product, hours, jitter_seconds, rate })
}

//物种没有食性限制时接受全部餐食，声明的标签必须能与餐食定义匹配。
pub(super) fn pet_diet(uri: &str, doc: &Value, materials: &super::MaterialRegistry) -> Result<PetDiet> {
    let data = &doc["entity_data"];
    let mask = match data["stonehearth:diet"].get("food_material") {
        None => 0,
        Some(value) => value.as_str().and_then(|tag| materials.query_mask(tag))
            .filter(|(mask, extra)| extra.is_empty()
                && mask.0 & !(super::MaterialMask::MEAT | super::MaterialMask::VEGETARIAN) == 0)
            .map(|(mask, _)| mask.0)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.pet_s_edible_effective", &[format_args!("{uri}"), format_args!("{value}")])))?,
    };
    let species = data["stonehearth:species"]["id"].as_str().filter(|s| !s.is_empty())
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_pet_species_identification", &[format_args!("{uri}")])))?;
    let attributes = &doc["components"]["stonehearth:attributes"];
    let calories = &data["stonehearth:calories"];
    let number = |v: &Value, key: &str| v.as_f64().map(|n| n as f32).filter(|v| v.is_finite())
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.pet_properties_invalid", &[format_args!("{uri}"), format_args!("{key}")])));
    let speed = number(&attributes["speed"]["value"], "speed")?;
    let health = number(&attributes["max_health"]["value"], "max_health")?;
    let hourly_loss = number(&calories["hourly_calorie_loss"], "hourly_calorie_loss")?;
    let hungry = number(&calories["hungry_threshold"], "hungry_threshold")?;
    let malnourished = number(&calories["malnourished_threshold"], "malnourished_threshold")?;
    if health <= 0.0 || speed <= 0.0 || hourly_loss < 0.0 || malnourished > hungry {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.pet_s_life_velocity_feeding", &[format_args!("{uri}")])));
    }
    Ok(PetDiet { species: species.to_owned(), speed, health, hungry, malnourished, mask,
        hourly_loss, radius: super::social::entity_radius(doc) })
}

impl AnimalProducts {
    //捕兽、狩猎和牧场共用合并后的动物实体，各自解析对应的收获组件。
    pub(super) fn load(reader: &TableReader<'_>, materials: &super::MaterialRegistry) -> Result<Self> {
        let src: Sources = reader.registry.definition(reader.vfs, "sh_core:animal_products")?;
        let load = |uri: &str| reader.registry.load_merged_json(reader.vfs, uri);
        let pasture = |uri: &str, doc: &Value| product(reader, uri, &doc["components"]["stonehearth:resource_node"]);
        let small = |uri: &str, doc: &Value| reader.read(uri, &doc["entity_data"]["stonehearth:harvest_beast_loot_table"]);
        let hunt = |uri: &str, doc: &Value| HuntSpecies::read(reader, uri, doc);
        let sheep = load(&src.sheep)?;
        let poyo = load(&src.poyo)?;
        let rabbit = load(&src.rabbit)?;
        let ostrich = load(&src.ostrich)?;
        let fox = load(&src.fox)?;
        let raccoon = load(&src.raccoon)?;
        let squirrel = load(&src.squirrel)?;
        let beetle = load(&src.beetle)?;
        let bitsy_ant = load(&src.bitsy_ant)?;
        let doodles = load(&src.doodles)?;
        let deer = load(&src.deer)?;
        let caribou = load(&src.caribou)?;
        let visitor = |uri: &str| pet_diet(uri, &load(uri)?, materials);
        //按物种顺序让伴宠、诱饵和收获共用同一份实体。
        let wild: [(Species, &str, &Value); 9] = [
            (Species::Rabbit, &src.rabbit, &rabbit),
            (Species::Fox, &src.fox, &fox),
            (Species::Raccoon, &src.raccoon, &raccoon),
            (Species::Squirrel, &src.squirrel, &squirrel),
            (Species::Beetle, &src.beetle, &beetle),
            (Species::BitsyAnt, &src.bitsy_ant, &bitsy_ant),
            (Species::Doodles, &src.doodles, &doodles),
            (Species::Deer, &src.deer, &deer),
            (Species::Caribou, &src.caribou, &caribou),
        ];
        Ok(Self {
            companions: companions(reader, &wild)?,
            hunting: HuntCampaign::load(reader, &src, &wild)?,
            release_hours: load("stonehearth:buffs:despawn:after_day")?["duration"].as_str()
                .and_then(parse_duration_hours).filter(|v| v.is_finite() && *v > 0.0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.release_time_must_positive").into()))?,
            trapping: Catalog::load(reader, &wild)?,
            pet_diets: PetDiets {
                rabbit: pet_diet(&src.rabbit, &rabbit, materials)?,
                fox: pet_diet(&src.fox, &fox, materials)?,
                raccoon: pet_diet(&src.raccoon, &raccoon, materials)?,
                squirrel: pet_diet(&src.squirrel, &squirrel, materials)?,
                beetle: pet_diet(&src.beetle, &beetle, materials)?,
                bitsy_ant: pet_diet(&src.bitsy_ant, &bitsy_ant, materials)?,
                doodles: pet_diet(&src.doodles, &doodles, materials)?,
                deer: pet_diet(&src.deer, &deer, materials)?,
                caribou: pet_diet(&src.caribou, &caribou, materials)?,
                koda: visitor("stonehearth:pets:kitten:koda")?,
                jacko: visitor("stonehearth:pets:kitten:jacko")?,
                copper_whelp: visitor("stonehearth:pets:dragon_whelp_copper")?,
            },
            sheep: pasture(&src.sheep, &sheep)?,
            poyo: pasture(&src.poyo, &poyo)?,
            rabbit: pasture(&src.rabbit, &rabbit)?,
            wool: renewal(reader, &src.sheep, &sheep)?,
            eggs: renewal(reader, &src.poyo, &poyo)?,
            //ACE 将产蛋移到独立的牧场物种。野生个体保留组件时仍须校验产物和周期。
            large_eggs: ostrich["components"].get("stonehearth:renewable_resource_node")
                .map(|_| renewal(reader, &src.ostrich, &ostrich)).transpose()?,
            ostrich_family: OstrichFamily::load(reader, &src, &ostrich)?,
            wild_rabbit: small(&src.rabbit, &rabbit)?,
            fox: small(&src.fox, &fox)?,
            raccoon: small(&src.raccoon, &raccoon)?,
            squirrel: small(&src.squirrel, &squirrel)?,
            beetle: small(&src.beetle, &beetle)?,
            bitsy_ant: small(&src.bitsy_ant, &bitsy_ant)?,
            doodles: small(&src.doodles, &doodles)?,
            hunted_rabbit: hunt(&src.rabbit, &rabbit)?,
            hunted_fox: hunt(&src.fox, &fox)?,
            hunted_raccoon: hunt(&src.raccoon, &raccoon)?,
            hunted_squirrel: hunt(&src.squirrel, &squirrel)?,
            hunted_beetle: hunt(&src.beetle, &beetle)?,
            hunted_bitsy_ant: hunt(&src.bitsy_ant, &bitsy_ant)?,
            hunted_doodles: hunt(&src.doodles, &doodles)?,
            deer: hunt(&src.deer, &deer)?,
            caribou: hunt(&src.caribou, &caribou)?,
            boar: hunt(&src.boar, &load(&src.boar)?)?,
            duckduck: hunt(&src.duckduck, &load(&src.duckduck)?)?,
            ostrich: hunt(&src.ostrich, &ostrich)?,
        })
    }
}
