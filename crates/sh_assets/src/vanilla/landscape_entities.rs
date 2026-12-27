use crate::i18n as lang;
use crate::{
    defs::ResourceId,
    i18n::resolve_text,
    palette::{BiomeKind, Season},
    vanilla::constants::{extract_material_tags, parse_duration_hours},
    vanilla::treasure::{LootTable, Reward, TableReader},
};
use serde_json::Value;

//季节过渡长度和刷新间隔均为游戏内小时。
#[derive(Clone, Copy, Debug)]
pub struct Transition {
    pub duration: f32,
    pub interval: f32,
}

impl Transition {
    //时间来自季节服务，客户端按同一时钟重建每株的换季进度。
    pub(super) fn read(data: &Value) -> crate::error::Result<Self> {
        let hours = |key: &str| data[key].as_str().and_then(parse_duration_hours)
            .filter(|h| h.is_finite() && *h > 0.0)
            .ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.seasons_real_time", &[format_args!("{key}")])));
        Ok(Self { duration: hours("TRANSITION_LENGTH")?, interval: hours("TRANSITION_UPDATE_INTERVAL")? })
    }
}

//生物光位置相对植株底面，以格表示高度和半径。
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Glow {
    pub color: [f32; 3],
    pub height: f32,
    pub radius: f32,
}

//同一种地图实体的季节外观、采空状态、耐久产量、再生时长与种子掉落。
#[derive(Clone, Debug, serde::Serialize)]
pub struct LandscapeEntity {
    pub uri: String,
    pub appeal: f32,
    pub glow: Option<Glow>,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub model: Option<String>,
    #[serde(skip)]
    seasonal: Vec<(BiomeKind, [Option<String>; 4])>,
    #[serde(skip)]
    pub depleted: Option<String>,
    pub harvest: Option<ResourceId>,
    //果树的树干单独产木材，采摘只结算可再生节点。
    pub timber: Option<ResourceId>,
    pub felling_product: Option<ResourceId>,
    pub pollinatable: bool,
    pub stump: Option<String>,
    pub shovel: bool,
    pub transplant: Option<ResourceId>,
    pub guaranteed: Vec<ResourceId>,
    pub durability: usize,
    pub renewal_hours: Option<f32>,
    pub renewal_spread: f32,
    pub berry_sound: bool,
    pub loot: Option<LootTable>,
    #[serde(skip)]
    pub extra_items: Vec<ResourceId>,
    #[serde(skip)]
    pub extra_gold: bool,
}

impl LandscapeEntity {
    //采空外观只在有独立模型时替换本体。果实单独挂载的树仍保留当季树冠。
    pub fn appearance(&self, biome: BiomeKind, season: Season, depleted: bool) -> Option<&str> {
        if depleted && let Some(model) = &self.depleted { return Some(model); }
        self.seasonal.iter().find(|(b, _)| *b == biome)
            .and_then(|(_, models)| models[season as usize].as_deref()).or(self.model.as_deref())
    }
}

//加载时汇总可见产物，嵌套奖励去重，零次抽取和空项不出现在提示中。
fn collect_rewards(table: &LootTable, items: &mut Vec<ResourceId>, gold: &mut bool) {
    for group in table.0.iter().filter(|g| g.rolls[1] > 0) {
        for item in group.items.iter().filter(|i| i.rolls[1] > 0) {
            match &item.reward {
                Reward::Item(id) if !items.contains(id) => items.push(*id),
                Reward::Gold => *gold = true,
                Reward::Bag(bag) => collect_rewards(bag, items, gold),
                _ => {}
            }
        }
    }
}

//工坊找料只考虑必出组，随机种子仍由采收时的掉落表单独结算。
fn collect_guaranteed(table: &LootTable, items: &mut Vec<ResourceId>) {
    for group in &table.0 {
        if group.rolls[0] == 0 || (!group.each && group.items.len() != 1) { continue; }
        for row in group.items.iter().filter(|row| row.rolls[0] > 0) {
            match &row.reward {
                Reward::Item(id) if !items.contains(id) => items.push(*id),
                Reward::Bag(bag) => collect_guaranteed(bag, items),
                _ => {}
            }
        }
    }
}

//剧情和营地放置的树木与可再生植物从群系表选用实体。
pub(super) fn load(reader: &TableReader<'_>, biome: &crate::biomes::Biome, doc: &Value) -> Vec<Option<LandscapeEntity>> {
    let (registry, vfs) = (reader.registry, reader.vfs);
    let path = &biome.generation;
    let table = &doc["landscape"]["placement_table"];
    let trees = match biome.kind.climate {
        crate::palette::Climate::Temperate => ["oak:large", "juniper:medium", "pine:large"],
        crate::palette::Climate::Desert => ["acacia:large", "cactus:large", "acacia:small"],
        crate::palette::Climate::Arctic => ["snowy:pine:large", "snowy:juniper:medium", "silver:pine:medium"],
    };
    let berry = if table.get("stonehearth:plants:pear_cactus").is_some() { "stonehearth:plants:pear_cactus" }
        else { doc.pointer("/landscape/berries/placement/uri").and_then(Value::as_str).unwrap_or("stonehearth:plants:berry_bush") };
    let uris = trees.map(|t| format!("stonehearth:trees:{t}")).into_iter()
        .chain([berry.into(), "stonehearth:plants:silkweed".into()])
        .chain(["stonehearth:plants:sugarbell".into(), "stonehearth:plants:berry_bush".into()]);
    uris.map(|uri| {
        let root = registry.resolve_uri(&uri, path).ok()?;
        let base = registry.entity_json_path(&root);
        let entity = registry.load_merged_json(vfs, &uri).ok()?;
        from_entity(reader, &uri, &base, &entity)
    }).collect()
}

//地标可以跨群系生成植株，始终从被选中的实体读取外观与收获参数。
pub(super) fn from_entity(reader: &TableReader<'_>,
    uri: &str, base: &str, entity: &Value) -> Option<LandscapeEntity> {
    let (registry, resources) = (reader.registry, reader.resources);
    let variants = entity.pointer("/components/model_variants")?;
    let model = |variant: &str| {
        let raw = &variants[variant]["models"];
        let first = raw.as_array().and_then(|a| a.first()).unwrap_or(raw);
        let file = first.as_str().or_else(|| first["items"].get(0)?.as_str()).or_else(|| first["value"].as_str())?;
        registry.resolve_uri(file, base).ok()
    };
    let switch = &entity["components"]["stonehearth:seasonal_model_switcher"];
    let seasonal = reader.resources.biomes.iter().filter_map(|b| {
        let biome = b.kind;
        let key = &b.id;
        let variants = switch.get(key).or_else(|| switch.get("*"))?;
        Some((biome, Season::ALL.map(|season| model(variants[season.key()].as_str()?))))
    }).collect();
    let renew = &entity["components"]["stonehearth:renewable_resource_node"];
    let res_node = &entity["components"]["stonehearth:resource_node"];
    let source = if renew.is_null() { res_node } else { renew };
    let product = |node: &Value| node["resource"].as_str().and_then(|r| resources.find(r));
    let harvest = product(source);
    let timber = if !renew.is_null() && res_node["harvester_effect"] == "chop" { product(res_node) } else { None };
    //采摘类花草和菌菇也能收起，仍遵守实体的放置与收起限制。
    let transplant = resources.find(uri).filter(|&id| {
        matches!(source["category"].as_str(), Some("harvest" | "plucking")) && res_node["harvester_effect"] != "chop"
            && source["harvester_effect"] != "chop"
            && resources.get(id).meta.furniture.as_ref().is_some_and(|f| f.placeable_on_ground && !f.hide_undeploy_ui)
    });
    let durability = res_node["durability"]
        .as_u64()
        .or_else(|| renew["durability"].as_u64())
        .unwrap_or(1) as usize;
    let period = renew["renewal_time"].as_str();
    let renewal_hours = period.and_then(parse_duration_hours);
    let renewal_spread = period.and_then(|s| s.split_once('+')).and_then(|(_, extra)| parse_duration_hours(extra)).unwrap_or(0.0);
    let berry_sound = renew["resource_spawn_effect"] == "stonehearth:effects:harvest_berry_effect";
    //抽取次数、空项和嵌套组使用同一套掉落定义，固定产物独立结算。
    let loot = source.get("resource_loot_table").and_then(|table| {
        match reader.read(uri, table) {
            Ok(loot) => Some(loot),
            Err(err) => {
                log::warn!("{}", lang::trf("assets.vanilla.plant_definition_additional_product_invalid", &[format_args!("{uri}"), format_args!("{err}")]));
                None
            }
        }
    });
    let mut guaranteed: Vec<_> = harvest.into_iter().collect();
    let mut extra_items = Vec::new();
    let mut extra_gold = false;
    if let Some(table) = &loot {
        collect_rewards(table, &mut extra_items, &mut extra_gold);
        collect_guaranteed(table, &mut guaranteed);
    }
    let catalog = &entity["entity_data"]["stonehearth:catalog"];
    let pollinatable = catalog["category"] == "plants"
        && !extract_material_tags(catalog.get("material_tags")).iter().any(|tag| tag == "no_pollination");
    let name = catalog["display_name"].as_str()
        .map(resolve_text).unwrap_or_else(|| uri.to_owned());
    let glow = if let Some(value) = entity["entity_data"].get("sh_core:glow") {
        let source: Glow = serde_json::from_value(value.clone()).ok()?;
        if !(0.0..=32.0).contains(&source.radius) || !source.height.is_finite()
            || !source.color.iter().all(|v| (0.0..=4.0).contains(v)) { return None; }
        Some(source)
    } else { None };
    let stump = &entity["entity_data"]["stonehearth:stump_data"];
    Some(LandscapeEntity {
        glow,
        stump: if source["harvester_effect"] == "chop" && stump["ignore_listener"] != true {
            stump["stump_alias"].as_str().map(str::to_owned)
        } else { None },
        shovel: source["harvester_effect"] == "shovel",
        uri: uri.to_owned(),
        appeal: super::appeal::entity_value(entity),
        name,
        model: model("default"),
        seasonal,
        depleted: model("depleted"),
        harvest,
        timber,
        felling_product: entity["entity_data"]["sh_core:felling_product"].as_str().and_then(|id| resources.find(id)),
        pollinatable,
        transplant,
        guaranteed,
        durability: durability.max(1),
        renewal_hours,
        renewal_spread,
        berry_sound,
        loot,
        extra_items,
        extra_gold,
    })
}
