use crate::i18n as lang;
mod table;
mod quality;
pub use quality::LootQuality;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::defs::ResourceCatalog;
use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
pub(crate) use table::TableReader;
pub use table::{Encounter, LootTable, Reward};

//核心包只指向遭遇，奖励内容随遭遇与物品定义一起合并。
#[derive(Deserialize)]
struct Sources {
    currency: String,
    lucky_pot: String,
    scatter: [i32; 2],
    camps: BTreeMap<String, Source>,
}

#[derive(Deserialize)]
struct Source {
    encounter: String,
    #[serde(default)]
    on_clear: bool,
}

//存档只记录生成时选中的档位，所有宝箱共享编译好的掉落表。
#[derive(Debug, Clone, Serialize)]
pub struct TreasureRules {
    pub currency: String,
    pub lucky_pot: String,
    pub scatter: [i32; 2],
    pub objects: BTreeMap<String, Treasure>,
    pub camps: BTreeMap<String, CampLoot>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Treasure {
    #[serde(skip)]
    pub description: String,
    pub health: Option<f32>,
    pub destruction_effect: bool,
    pub drops: LootTable,
}

//营地坐标中的 y 对应世界的 z 轴。
#[derive(Debug, Clone, Serialize)]
pub struct CampLoot {
    pub on_clear: bool,
    pub kingdom: Option<String>,
    pub offset: [i32; 2],
    pub rotation: i32,
    pub radius: i32,
    pub tiers: BTreeMap<u32, ChestTier>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ChestTier {
    pub uri: String,
    pub drops: Option<LootTable>,
}

impl TreasureRules {
    //把开箱对象的表现信息和营地专属掉落分别编译。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<Self> {
        let config: Sources = registry.definition(vfs, "sh_core:treasure")?;
        let [near, far] = config.scatter;
        if near < 0 || far < near {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_treasure_drop_radius").into()));
        }
        let reader = TableReader { registry, vfs, resources, currency: &config.currency };
        let mut objects = BTreeMap::new();
        for item in resources.items.iter().filter(|item| item.meta.open_loot) {
            if item.meta.furniture.is_none() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.treasure_lack_scenario_models_collision", &[format_args!("{}", item.uri)])));
            }
            let doc = registry.load_merged_json(vfs, &item.uri)?;
            let components = &doc["components"];
            let catalog = &doc["entity_data"]["stonehearth:catalog"];
            objects.insert(item.uri.clone(), Treasure {
                description: catalog["description"].as_str().map(resolve_text).unwrap_or_default(),
                health: components["stonehearth:attributes"]["max_health"]["value"].as_f64().map(|n| n as f32),
                destruction_effect: doc["entity_data"]["stonehearth:on_destroy"]["effect"] == "stonehearth:effects:object_destroyed",
                drops: reader.read(&item.uri, &components["stonehearth:loot_drops"])?,
            });
        }
        if !objects.contains_key(&config.lucky_pot) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.lucky_gold_lack_open_box", &[format_args!("{}", config.lucky_pot)])));
        }
        let mut camps = BTreeMap::new();
        //荒野宝箱的部件名与其他营地不同，沿用同一套分档和物品校验。
        let mut sources = config.camps;
        sources.entry("zombie_chest".to_owned()).or_insert_with(|| Source {
            encounter: format!("{}/create_zombie_chest_camp.json", super::raids::ROOT), on_clear: false,
        });
        for (key, source) in sources {
            let camp = reader.camp(&source)?;
            for tier in camp.tiers.values() {
                if !objects.contains_key(&tier.uri) {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.unregistered_treasure_box_quoted", &[format_args!("{key}"), format_args!("{}", tier.uri)])));
                }
            }
            camps.insert(key, camp);
        }
        Ok(Self { currency: config.currency, lucky_pot: config.lucky_pot, scatter: config.scatter, objects, camps })
    }
}

impl TableReader<'_> {
    //建营时从部件文件取宝箱，清剿事件则自带位置和奖励档位。
    fn camp(&self, source: &Source) -> Result<CampLoot> {
        let uri = &source.encounter;
        let doc = self.registry.load_merged_json(self.vfs, uri)?;
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.box_parameters_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let info;
        let (piece, rules, ordinary) = if source.on_clear {
            let data = &doc["script_info"]["data"];
            (&data["piece"], data, None)
        } else {
            let pieces = &doc["create_camp_info"]["pieces"];
            let piece = pieces.get("loot_chest").or_else(|| pieces.get("zombie_chest")).ok_or_else(|| invalid("pieces"))?;
            let path = piece["info"].as_str().ok_or_else(|| invalid("info"))?;
            info = self.registry.load_merged_json(self.vfs, path)?;
            (piece, &info["script_info"], info["entities"]["loot_chest"]["uri"].as_str())
        };
        let mut tiers = BTreeMap::new();
        if let Some(choices) = rules["loot_chests"].as_object() {
            for (name, choice) in choices {
                let threshold = choice["net_worth_threshold"].as_u64().and_then(|n| n.try_into().ok())
                    .ok_or_else(|| invalid("net_worth_threshold"))?;
                let chest = choice["uri"].as_str().ok_or_else(|| invalid("uri"))?;
                let drops = self.read(&format!("{uri}.{name}"), &choice["loot_drops"])?;
                let tier = ChestTier { uri: chest.to_owned(), drops: Some(drops) };
                if tiers.insert(threshold, tier).is_some() { return Err(invalid(lang::tr("assets.vanilla.repetition_wealth_thresholds"))); }
            }
        } else if let Some(chest) = ordinary {
            tiers.insert(0, ChestTier { uri: chest.to_owned(), drops: None });
        }
        if tiers.is_empty() { return Err(invalid("loot_chests")); }
        let number = |v: &Value, key: &str| v[key].as_i64().and_then(|n| i32::try_from(n).ok())
            .ok_or_else(|| invalid(key));
        let position = &piece["position"];
        let radius = if rules.get("max_placement_range").is_some() {
            number(rules, "max_placement_range")?
        } else { 10 };
        if radius < 0 { return Err(invalid("max_placement_range")); }
        Ok(CampLoot {
            on_clear: source.on_clear,
            kingdom: doc.pointer("/can_start/test_1/kingdom_check/value").and_then(Value::as_str).map(str::to_owned),
            offset: [number(position, "x")?, number(position, "y")?],
            rotation: number(piece, "rotation")?,
            radius,
            tiers,
        })
    }
}
