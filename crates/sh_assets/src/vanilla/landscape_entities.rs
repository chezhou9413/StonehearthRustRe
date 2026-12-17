use crate::{
    defs::ResourceId,
    i18n::resolve_text,
    palette::{BiomeKind, Season},
    vanilla::constants::parse_duration_hours,
    vanilla::treasure::{LootTable, Reward, TableReader},
};
use serde_json::Value;

//同一种地图实体的季节外观、采空状态、耐久产量、再生时长与种子掉落。
#[derive(Clone, Debug, serde::Serialize)]
pub struct LandscapeEntity {
    pub uri: String,
    pub appeal: f32,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub models: [Option<String>; 4],
    #[serde(skip)]
    pub depleted: Option<String>,
    pub harvest: Option<ResourceId>,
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

//树木、可再生植物和石堆从群系放置表选用各自的实体定义。
pub(super) fn load(reader: &TableReader<'_>, biome: BiomeKind) -> Vec<Option<LandscapeEntity>> {
    let (registry, vfs) = (reader.registry, reader.vfs);
    let path = format!("stonehearth/data/biome/{}_generation_data.json", biome.key());
    let Ok(doc) = registry.load_merged_json(vfs, &path) else { return Vec::new(); };
    let table = &doc["landscape"]["placement_table"];
    let trees = match biome {
        BiomeKind::Temperate => ["oak:large", "juniper:medium", "pine:large"],
        BiomeKind::Desert => ["acacia:large", "cactus:large", "acacia:small"],
        BiomeKind::Arctic => ["snowy:pine:large", "snowy:juniper:medium", "silver:pine:medium"],
    };
    let berry = if table.get("stonehearth:plants:pear_cactus").is_some() { "stonehearth:plants:pear_cactus" }
        else { doc.pointer("/landscape/berries/placement/uri").and_then(Value::as_str).unwrap_or("stonehearth:plants:berry_bush") };
    let rocks = doc.pointer("/landscape/scattered/boulders/namespace").and_then(Value::as_str).unwrap_or("stonehearth:boulder");
    let uris = trees.map(|t| format!("stonehearth:trees:{t}")).into_iter()
        .chain([berry.into(), "stonehearth:plants:silkweed".into()])
        .chain(["medium_1", "medium_2", "large_1"].map(|size| format!("{rocks}:{size}")))
        .chain(["stonehearth:plants:sugarbell".into(), "stonehearth:plants:berry_bush".into()]);
    uris.map(|uri| {
        let root = registry.resolve_uri(&uri, &path).ok()?;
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
    let default = model("default");
    let models = Season::ALL.map(|s| model(s.key()).or_else(|| default.clone()));
    let renew = &entity["components"]["stonehearth:renewable_resource_node"];
    let res_node = &entity["components"]["stonehearth:resource_node"];
    let harvest = [renew, res_node].iter().find_map(|c| {
        c["resource"].as_str().and_then(|r| resources.find(r))
    });
    //整株物品只来自允许收起的地面植株，种子、树木和岩石不能替代植株交料。
    let source = if renew.is_null() { res_node } else { renew };
    let transplant = resources.find(uri).filter(|&id| {
        !source.is_null() && source["harvester_effect"] != "chop" && source["category"] == "harvest"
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
                log::warn!("植株 {uri} 的额外产物定义无效，{err}");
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
    let name = entity.pointer("/entity_data/stonehearth:catalog/display_name").and_then(Value::as_str)
        .map(resolve_text).unwrap_or_else(|| uri.to_owned());
    Some(LandscapeEntity {
        uri: uri.to_owned(),
        appeal: super::appeal::entity_value(entity),
        name,
        models,
        depleted: model("depleted"),
        harvest,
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
