use crate::i18n as lang;
use std::collections::HashMap;

use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use super::materials::MaterialRegistry;
use super::treasure::{LootTable, TableReader};

mod creatures;
mod difficulty;
mod mod_units;
pub use creatures::{BodyVariants, Creatures, SpawnDef, SpawnRig};
pub use difficulty::MonsterModifiers;
pub use mod_units::{ModCritterDef, ModMonsterDef, ModUnitDef};

//任务引用可能指向文件或目录，统一解析为怪物索引使用的相对路径。
pub(super) fn template_key(registry: &ModRegistry, vfs: &ModVfs, uri: &str) -> crate::error::Result<String> {
    let path = registry.resolve_uri(uri, "")?;
    let file = registry.entity_json_path_in(vfs, &path);
    file.strip_prefix("stonehearth/data/monster_tuning/").and_then(|p| p.strip_suffix(".json"))
        .map(str::to_owned).ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.monster_template_path_invalid", &[format_args!("{uri}"), format_args!("{file}")])))
}

//怪物出场时按发起遭遇的城镇净值或军力确定的属性。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ScaledNumber {
    pub base: f32,
    pub increase_by: f32,
    pub interval: f32,
    pub max_val: f32,
}

impl ScaledNumber {
    //每跨过一档增加一次，固定属性直接使用基础值。
    pub fn evaluate(&self, score: u32) -> f32 {
        if self.interval <= 0.0 || self.increase_by == 0.0 {
            return self.base;
        }
        let steps = (score as f32 / self.interval).floor();
        (self.base + steps * self.increase_by).min(self.max_val)
    }
}

//怪物模板和直接出场的实体共用战斗属性、动作与掉落。
#[derive(Debug, Clone)]
pub struct MonsterTuningDef {
    pub key: String,
    pub population: String,
    pub display_name: String,
    pub max_health: ScaledNumber,
    pub muscle: ScaledNumber,
    pub exp_reward: ScaledNumber,
    pub menace: f32,
    pub courage: ScaledNumber,
    pub target_armor: f32,
    pub difficulty: [MonsterModifiers; 3],
    pub speed: f32,
    pub armor: f32,
    pub military: Option<(ScaledNumber, ScaledNumber)>,
    pub armor_multiplier: f32,
    pub scale: Option<f32>,
    pub moves: super::enemy_moves::EnemyMoves,
    pub loot_drops: Option<LootTable>,
}

//商队选货池按货单顺序匹配，联机校验保留货单内部顺序。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ShopOfferRule {
    pub items: Vec<ResourceId>,
    pub price_multiplier: f32,
    pub min_qty: u32,
    pub max_qty: u32,
    pub fine_percent: Option<u8>,
}

#[derive(Debug, Clone)]
pub struct ShopEncounterDef {
    pub campaign: String,
    pub key: String,
    pub name: String,
    pub title: String,
    pub shopkeeper_level: u8,
    pub shopkeeper_gold: u32,
    pub entries: Vec<ShopOfferRule>,
}

// Game Master 有向图战役节点定义
#[derive(Debug, Clone)]
pub struct GmEncounterDef {
    pub arc_key: String,
    pub key: String,
    pub encounter_type: String,
    pub in_edge: String,
    pub raw: Value,
}

#[derive(Debug, Clone)]
pub struct GmArcDef {
    pub phase: String,
    pub key: String,
    pub encounters: Vec<GmEncounterDef>,
}

#[derive(Debug, Clone)]
pub struct GmCampaignDef {
    pub category: String,
    pub key: String,
    pub can_start: Option<Value>,
    pub arcs: Vec<GmArcDef>,
}

//全量怪物模板、36 家商队与 GM 有向图战役索引
#[derive(Debug, Clone, Default)]
pub struct MonstersAndGmCatalog {
    pub monsters: HashMap<String, MonsterTuningDef>,
    pub body_variants: HashMap<String, BodyVariants>,
    pub spawn_models: HashMap<String, Vec<String>>,
    pub spawn_outfits: HashMap<String, Vec<String>>,
    pub spawn_rigs: HashMap<String, SpawnRig>,
    //模组单位目录：怪物另行写入 monsters/spawn_models，客户端与创造栏从这里取外观信息。
    pub mod_monsters: Vec<ModMonsterDef>,
    pub mod_critters: Vec<ModCritterDef>,
    pub shops: Vec<ShopEncounterDef>,
    pub campaigns: Vec<GmCampaignDef>,
    pub raids: [Option<super::raids::AmbientRaids>; 2],
}

impl MonstersAndGmCatalog {
    //先登记战斗形态，再解析引用这些单位的遭遇和袭击。
    pub(super) fn load(reader: &TableReader<'_>, materials: &MaterialRegistry) -> crate::error::Result<Self> {
        let (vfs, registry, resources) = (reader.vfs, reader.registry, reader.resources);
        let mut out = Self::default();
        let creatures = &resources.creatures;
        let modes = [
            difficulty::Difficulty::load(vfs, registry, "peaceful")?,
            difficulty::Difficulty::load(vfs, registry, "normal")?,
            difficulty::Difficulty::load(vfs, registry, "hard")?,
        ];
        out.load_monsters(reader, &creatures.templates, &modes)?;
        creatures.load_entities(reader, &mut out)?;
        out.load_mod_units(reader, &modes)?;
        let raids = resources.modifiers.raids;
        for monster in out.monsters.values_mut() {
            for (stats, rule) in monster.difficulty.iter_mut().zip([raids.peaceful, raids.normal, raids.hard]) {
                if let Some(n) = rule.health { stats.health = n; }
                if let Some(n) = rule.armor { stats.armor = n; }
            }
        }
        for template in creatures.templates.keys() {
            if !out.monsters.contains_key(template) {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.sh_core_creature_combat_unmounted", &[format_args!("{template}")])));
            }
        }
        out.load_gm_campaigns(vfs, registry, resources, materials);
        for (index, hard) in [false, true].into_iter().enumerate() {
            out.raids[index] = Some(super::raids::AmbientRaids::load(vfs, registry, hard)
                .map_err(|err| crate::error::AssetError::InvalidEvent(lang::trf(
                    "assets.vanilla.failed_load_environmental_attack_rules", &[format_args!("{hard}"), format_args!("{err}")])))?);
        }
        Ok(out)
    }

    //同一物种的不同任务模板从核心包取得对应的实体。
    fn load_monsters(&mut self, reader: &TableReader<'_>, rigs: &HashMap<String, String>,
        modes: &[difficulty::Difficulty; 3]) -> crate::error::Result<()> {
        let (vfs, registry) = (reader.vfs, reader.registry);
        let files = vfs.list_files("stonehearth", "data/monster_tuning", "json");
        let extra = reader.resources.creatures.spawns.iter().map(|(uri, def)| (def.tuning.as_str(), Some(uri.as_str())));
        for (path, spawn) in files.iter().map(|p| (p.as_str(), None)).chain(extra) {
            let doc = registry.load_merged_json(vfs, path)?;
            if let Some(uri) = spawn && (doc["type"] != "monster_tuning" || !doc["attributes"].is_object()) {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.monster_calibration_invalid", &[format_args!("{uri}"), format_args!("{path}")])));
            }
            if doc.get("type").and_then(|v| v.as_str()) != Some("monster_tuning") {
                continue;
            }
            let Some(attrs) = doc.get("attributes") else {
                continue;
            };
            let key = spawn.unwrap_or_else(|| path
                .strip_prefix("stonehearth/data/monster_tuning/")
                .unwrap_or(path)
                .trim_end_matches(".json"))
                .to_string();
            let entity = spawn.or_else(|| rigs.get(&key).map(String::as_str));
            let base = entity.map(|uri| registry.load_merged_json(vfs, uri)).transpose()?;
            let body = spawn.and(base.as_ref());
            let display_name = body.and_then(|v| v.pointer("/entity_data/stonehearth:catalog/display_name"))
                .or_else(|| doc.pointer("/unit_info/display_name"))
                .and_then(|v| v.as_str())
                .map(resolve_text)
                .unwrap_or_else(|| key.rsplit('/').next().unwrap_or(&key).to_string());

            //同一批现场敌人的属性只选一种计分方式，避免把军力按净值放大。
            let scaled_by = |field: &str| attrs.as_object().is_some_and(|map| map.values().any(|v| v.get(field).is_some()));
            let by_army = scaled_by("military_strength_effect");
            if by_army && scaled_by("net_worth_effect") {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.we_t_grow_net_military", &[format_args!("{key}")])));
            }
            //原版先生成物种，再覆盖遭遇模板里明确指定的属性。零值也必须保留。
            let intrinsic = |id: &str| base.as_ref()?["components"]["stonehearth:attributes"][id]["value"].as_f64();
            let number = |id: &str, default| attrs[id].as_f64().or_else(|| intrinsic(id)).unwrap_or(default) as f32;
            let scaled = |id: &str, default| parse_scaled(attrs.get(id), intrinsic(id).unwrap_or(default) as f32, by_army);
            let military = by_army.then(|| (scaled("menace", 10.0), scaled("additive_armor_modifier", 0.0)));
            let max_health = scaled("max_health", 100.0);
            let muscle = scaled("muscle", 10.0);
            let exp_reward = scaled("exp_reward", 0.0);
            let menace = number("menace", 10.0);
            let courage = scaled("courage", 100.0);
            let target_armor = attrs.get("multiplicative_target_armor_modifier").map(|v| {
                v.as_f64().map(|n| n as f32).filter(|n| n.is_finite() && *n >= 0.0)
                    .ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.target_s_ax_rate_working", &[format_args!("{key}")])))
            }).transpose()?.unwrap_or_else(|| intrinsic("multiplicative_target_armor_modifier").unwrap_or(1.0) as f32);
            let difficulty = std::array::from_fn(|i| modes[i].for_template(&key));
            let speed = number("speed", 80.0);
            let armor = number("additive_armor_modifier", 0.0);
            let armor_multiplier = number("multiplicative_armor_modifier", 1.0);
            let scale = doc["scale"].as_f64().or_else(|| body?["components"]["render_info"]["scale"].as_f64()).map(|n| n as f32);
            //战役和普通战斗都要保留空奖、分组、次数与嵌套战利品袋。
            let loot_drops = doc.get("loot_drops").or_else(|| body?["components"].get("stonehearth:loot_drops"))
                .map(|table| reader.read(path, table)).transpose()?;

            let moves = super::enemy_moves::EnemyMoves::read(vfs, registry, &key, &doc, entity.zip(base.as_ref()))
                .map_err(|err| crate::error::AssetError::Definition(lang::trf("assets.vanilla.monster_template_invalid_action_definition", &[format_args!("{key}"), format_args!("{err}")])))?;
            if let (Some(uri), Some(body)) = (spawn, body)
                && reader.resources.creatures.spawns[uri].entity_model {
                self.read_spawn_model(reader, uri, body, moves.rig_table.as_deref())?;
            }
            self.monsters.insert(
                key.clone(),
                MonsterTuningDef {
                    population: doc["sh_core:population"].as_str().or_else(|| key.split_once('/').map(|(name, _)| name))
                        .unwrap_or_default().to_owned(),
                    key,
                    display_name,
                    max_health,
                    muscle,
                    exp_reward,
                    menace,
                    courage,
                    target_armor,
                    difficulty,
                    military,
                    speed,
                    armor,
                    armor_multiplier,
                    scale,
                    moves,
                    loot_drops,
                },
            );
        }
        Ok(())
    }

    fn load_gm_campaigns(&mut self, vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog, materials: &MaterialRegistry) {
        //加载基础战役及拉亚之子、北方联盟阵营专属 GM 战役索引（共 15 套完整战役）
        let gm_indices = [
            ("stonehearth:data:gm_index", "stonehearth/data/gm/gm_index.json"),
            ("rayyas_children:data:gm_index", "rayyas_children/data/gm/gm_index.json"),
            ("northern_alliance:data:gm_index", "northern_alliance/data/gm/gm_index.json"),
        ];
        let mut seen_campaigns: std::collections::HashSet<String> = std::collections::HashSet::new();
        for (idx_uri, idx_base) in gm_indices {
            let Ok(index_doc) = registry.load_merged_json(vfs, idx_uri) else {
                continue;
            };
            let Some(cats) = index_doc.get("campaigns").and_then(|v| v.as_object()) else {
                continue;
            };
            for (cat_name, camp_map) in cats {
                let Some(cmap) = camp_map.as_object() else {
                    continue;
                };
                for (ckey, cpath_val) in cmap {
                    let Some(cpath) = cpath_val.as_str() else {
                        continue;
                    };
                    let Ok(resolved_cp) = registry.resolve_uri(cpath, idx_base) else {
                        continue;
                    };
                    if !seen_campaigns.insert(resolved_cp.clone()) {
                        continue;
                    }
                    let Ok(cdoc) = registry.load_merged_json(vfs, &resolved_cp) else {
                        continue;
                    };
                    let can_start = cdoc.get("can_start").cloned();
                    let mut arcs = Vec::new();
                    if let Some(arcs_obj) = cdoc.get("arcs").and_then(|v| v.as_object()) {
                        for (phase_name, phase_map) in arcs_obj {
                            let Some(pmap) = phase_map.as_object() else {
                                continue;
                            };
                            for (akey, apath_val) in pmap {
                                let Some(apath) = apath_val.as_str() else {
                                    continue;
                                };
                                let Ok(resolved_ap) = registry.resolve_uri(apath, &resolved_cp) else {
                                    continue;
                                };
                                let Ok(adoc) = registry.load_merged_json(vfs, &resolved_ap) else {
                                    continue;
                                };
                                let mut encounters = Vec::new();
                                if let Some(emap) = adoc.get("encounters").and_then(|v| v.as_object()) {
                                    for (ekey, epath_val) in emap {
                                        let Some(epath) = epath_val.as_str() else {
                                            continue;
                                        };
                                        let Ok(resolved_ep) = registry.resolve_uri(epath, &resolved_ap) else {
                                            continue;
                                        };
                                        let Ok(edoc) = registry.load_merged_json(vfs, &resolved_ep) else {
                                            continue;
                                        };
                                        let etype = edoc
                                            .get("encounter_type")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or("")
                                            .to_string();
                                        let in_edge = edoc
                                            .get("in_edge")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or(ekey.as_str())
                                            .to_string();
                                        if etype == "shop"
                                            && let Some(shop) = parse_shop_encounter(ckey, &in_edge, &edoc, resources, materials)
                                        {
                                            self.shops.push(shop);
                                        }
                                        encounters.push(GmEncounterDef {
                                            arc_key: akey.clone(),
                                            key: ekey.clone(),
                                            encounter_type: etype,
                                            in_edge,
                                            raw: edoc,
                                        });
                                    }
                                }
                                arcs.push(GmArcDef {
                                    phase: phase_name.clone(),
                                    key: akey.clone(),
                                    encounters,
                                });
                            }
                        }
                    }
                    self.campaigns.push(GmCampaignDef {
                        category: cat_name.clone(),
                        key: ckey.clone(),
                        can_start,
                        arcs,
                    });
                }
            }
        }
    }
}

fn parse_scaled(val: Option<&Value>, default_base: f32, by_army: bool) -> ScaledNumber {
    let Some(v) = val else {
        return ScaledNumber {
            base: default_base,
            increase_by: 0.0,
            interval: 0.0,
            max_val: default_base,
        };
    };
    if let Some(n) = v.as_f64() {
        let f = n as f32;
        return ScaledNumber {
            base: f,
            increase_by: 0.0,
            interval: 0.0,
            max_val: f,
        };
    }
    let base = v.get("base").and_then(|x| x.as_f64()).unwrap_or(default_base as f64) as f32;
    let steps = &v[if by_army { "military_strength_effect" } else { "net_worth_effect" }];
    let increase_by = steps["increase_by"].as_f64().unwrap_or(0.0) as f32;
    let interval = steps["per"].as_f64().unwrap_or(0.0) as f32;
    let max_val = v.get("max").and_then(|x| x.as_f64()).unwrap_or(base as f64) as f32;
    ScaledNumber {
        base,
        increase_by,
        interval,
        max_val,
    }
}

//逐项对照可售目录，预先解析每条货单的匹配列表，来访时只掷库存和品质。
pub(crate) fn parse_shop_encounter(
    campaign: &str,
    key: &str,
    doc: &Value,
    resources: &ResourceCatalog,
    materials: &MaterialRegistry,
) -> Option<ShopEncounterDef> {
    let info = doc.get("shop_info")?;
    let name = info
        .get("name")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_else(|| key.to_string());
    let title = info
        .get("title")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let inv = info.get("inventory")?;
    let shopkeeper_level = inv.get("shopkeeper_level").and_then(|v| v.as_u64()).unwrap_or(1) as u8;
    let shopkeeper_gold = inv.get("shopkeeper_gold").and_then(|v| v.as_u64()).unwrap_or(700) as u32;
    let overall = inv["overall_price_multiplier"].as_f64().unwrap_or(1.0);
    let eligible: Vec<_> = resources.ids().filter(|&id| {
        let m = &resources.get(id).meta;
        m.shop_buyable && m.shopkeeper_level <= shopkeeper_level && match &inv["rarity"] {
            Value::String(s) => s == &m.rarity,
            Value::Array(values) => values.iter().any(|v| v.as_str() == Some(m.rarity.as_str())),
            _ => matches!(m.rarity.as_str(), "junk" | "common" | "uncommon" | "rare"),
        }
    }).collect();

    let mut entries = Vec::new();
    if let Some(arr) = inv.get("entries").and_then(|v| v.as_array()) {
        for e in arr {
            let min_qty = e.pointer("/quantity/min").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
            let max_qty = e.pointer("/quantity/max").and_then(|v| v.as_u64()).unwrap_or(3) as u32;
            let explicit: Vec<_> = e["items"].as_array().into_iter().flatten()
                .filter_map(|val| resources.find(val.as_str()?)).collect();
            let items = eligible.iter().copied().filter(|id| {
                explicit.contains(id) || e["items_matching"].as_object().is_some_and(|map| {
                    map.values().any(|rule| super::items::matches_shop_filter(rule, &resources.get(*id).meta, materials))
                })
            }).collect();
            entries.push(ShopOfferRule {
                items,
                price_multiplier: e["price_multiplier"].as_f64().unwrap_or(overall) as f32,
                min_qty,
                max_qty: max_qty.max(min_qty),
                fine_percent: None,
            });
        }
    }
    Some(ShopEncounterDef {
        campaign: campaign.to_owned(),
        key: key.to_string(),
        name,
        title,
        shopkeeper_level,
        shopkeeper_gold,
        entries,
    })
}
