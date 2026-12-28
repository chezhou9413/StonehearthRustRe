use crate::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::{constants::parse_duration_hours, jobs, pasture::Model, treasure::TableReader};
use crate::error::{AssetError, Result};
use crate::manifest::merge_json;
use crate::palette::BiomeKind;

pub(super) const GROUNDS: &str = "stonehearth:trapper:trapping_grounds";
pub(super) const TARGETS: [&str; 5] = ["critters", "bugs", "medium", "big_game", "exotic"];

//扩展猎物的捕获、动作和避险规则来自同一份合并后的实体定义。
#[derive(Debug, Clone, Serialize)]
pub struct GameAnimal {
    #[serde(skip)]
    pub name: String,
    pub animal: Animal,
    pub hunt: super::animal_products::HuntSpecies,
}

#[derive(Debug, Clone, Copy, Serialize)]
pub enum Prey {
    Native(Species),
    Game(u16),
}

//伴宠和猎场共同使用核心包中登记的物种。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Species {
    Rabbit, Fox, Raccoon, Squirrel, Beetle, BitsyAnt, Doodles, Deer, Caribou,
}

//按实体的动作时长推进张望和进食，外观不影响联机结算。
#[derive(Debug, Clone, Serialize)]
pub struct Animal {
    pub catch_chance: f32,
    pub trigger_on_failure: f32,
    pub look_seconds: f32,
    pub eat_seconds: f32,
    #[serde(skip)]
    pub scale: f32,
    #[serde(skip)]
    model: Model,
    #[serde(skip)]
    pub motion: super::monsters_gm::SpawnRig,
}

impl Animal {
    //骨架可以借用另一种动物的动画目录，例如红狐沿用狼的动作。
    fn load(reader: &TableReader<'_>, uri: &str, doc: &Value, overrides: &Value) -> Result<Self> {
        let (registry, vfs) = (reader.registry, reader.vfs);
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.hunting_field_animals_s_invalid", &[format_args!("{uri}"), format_args!("{key}")]));
        let bait = &doc["entity_data"]["stonehearth:bait_trap"];
        let chance = |key: &str| bait[key].as_f64().filter(|p| (0.0..=1.0).contains(p))
            .map(|p| p as f32).ok_or_else(|| invalid(key));
        let info = &doc["components"]["render_info"];
        let rig = registry.resolve_uri(info["animation_table"].as_str().ok_or_else(|| invalid("animation_table"))?, "")?;
        let table = registry.load_merged_json(vfs, &rig)?;
        let root = registry.resolve_uri(table["animation_root"].as_str().ok_or_else(|| invalid("animation_root"))?, "")?;
        let duration = |name: &str| -> Result<f32> {
            let effect = registry.load_merged_json(vfs, &format!("{rig}/effects/{name}.json"))?;
            let track = &effect["tracks"]["animation"];
            let clip = track["animation"].as_str().ok_or_else(|| invalid(name))?;
            let speed = track["speed"].as_f64().unwrap_or(1.0) as f32;
            let seconds = jobs::animation_seconds(vfs, registry, &format!("{root}/{clip}"))? / speed;
            if !seconds.is_finite() || seconds <= 0.0 { return Err(invalid(name)); }
            Ok(seconds)
        };
        let model = &doc["components"]["model_variants"]["default"]["models"][0];
        let model = if model["type"] == "one_of" { &model["items"][0] } else { model };
        let model = model.as_str().ok_or_else(|| invalid("model_variants"))?;
        let path = registry.resolve_uri(model, "")?;
        if !vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
        let scale = info["scale"].as_f64().unwrap_or(0.10) as f32;
        if !scale.is_finite() || scale <= 0.0 { return Err(invalid("scale")); }
        Ok(Self {
            catch_chance: chance("catch_chance")?,
            trigger_on_failure: chance("trigger_trap_on_failure_chance")?,
            look_seconds: duration("idle_look_around")?,
            eat_seconds: duration("eat")?,
            motion: super::monsters_gm::SpawnRig {
                rig: registry.entity_json_path_in(vfs, &rig).into_owned(),
                idle: format!("{root}/idle_breathe.json"),
                run: format!("{root}/run.json"),
            },
            model: Model::load(vfs, registry, path, overrides)?,
            scale,
        })
    }

    //野外、驯养后和猎场中使用同一组群系外观。
    pub fn model(&self, biome: BiomeKind) -> &str {
        self.model.path(biome)
    }
}

//按物种固定顺序累加权重，不受 JSON 键顺序影响。
#[derive(Debug, Clone, Serialize)]
pub struct SpawnTable {
    entries: Vec<(Prey, u32)>,
}

impl SpawnTable {
    //零权重表示群系移除了原有候选。
    fn load(node: &Value, sources: &[(Prey, &str, bool)], name: &str) -> Result<Self> {
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.hunting_grounds_species_weight_which", &[format_args!("{name}"), format_args!("{key}")]));
        let weights = node.as_object().ok_or_else(|| invalid("trappable_animal_weights"))?;
        let mut entries = Vec::new();
        let mut total = 0u32;
        for key in weights.keys() {
            if !sources.iter().any(|s| s.1 == key) { return Err(invalid(key)); }
        }
        for &(kind, uri, can_trap) in sources {
            let Some(raw) = weights.get(uri) else { continue };
            let weight = raw.as_u64().and_then(|v| u32::try_from(v).ok()).ok_or_else(|| invalid(uri))?;
            if weight == 0 { continue; }
            if !can_trap { return Err(invalid(uri)); }
            total = total.checked_add(weight).ok_or_else(|| invalid(uri))?;
            entries.push((kind, total));
        }
        if entries.is_empty() { return Err(invalid(lang::tr("assets.vanilla.least_take_weight"))); }
        Ok(Self { entries })
    }

    //用乘积高位映射累计权重，避开线性同余随机数的低位周期。
    pub fn choose(&self, roll: u32) -> Prey {
        let total = self.entries.last().expect_text("assets.vanilla.hunting_grounds_candidate_verified").1;
        let target = ((u64::from(roll) * u64::from(total)) >> 32) as u32;
        self.entries[self.entries.partition_point(|entry| entry.1 <= target)].0
    }

    //面板列出当前群系仍有机会出现的物种。
    pub fn species(&self) -> impl Iterator<Item = Prey> + '_ {
        self.entries.iter().map(|entry| entry.0)
    }
}

//一个群系内所有猎场共享的设置，时间统一用游戏小时表示。
#[derive(Debug, Clone, Serialize)]
pub struct TrappingConfigDef {
    pub allowed_pets: Option<Vec<Species>>,
    pub max_traps: usize,
    pub min_distance_between_traps: i32,
    pub placement_attempts: u8,
    pub clearance_radius: i32,
    pub forest_margin: i32,
    pub trees_per_hundred: [u8; 2],
    pub lure_speed_percent: [u16; 3],
    pub max_spawn_distance: i32,
    pub threat_distance: i32,
    pub check_interval_hours: f32,
    pub tables: Vec<SpawnTable>,
    regular: [f32; 2],
    rock: [f32; 2],
}

impl TrappingConfigDef {
    //校验容量、间距和时间，确保计数能写入存档并通过网络同步。
    fn load(doc: &Value, sources: &[(Prey, &str, bool)], biome: BiomeKind) -> Result<Self> {
        let data = &doc["components"]["stonehearth:trapping_grounds"];
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.hunting_area_invalid", &[format_args!("{}", biome.label()), format_args!("{key}")]));
        let positive = |key: &str| data[key].as_u64().and_then(|n| u8::try_from(n).ok())
            .filter(|n| *n > 0).ok_or_else(|| invalid(key));
        let hours = |node: &Value, key: &str| node[key].as_str().and_then(parse_duration_hours)
            .filter(|v| v.is_finite() && *v > 0.0).ok_or_else(|| invalid(key));
        let interval = |kind: &str| -> Result<[f32; 2]> {
            let node = &data["terrain_spawn_intervals"][kind];
            let lo = hours(node, "spawn_interval_min")?;
            let hi = hours(node, "spawn_interval_max")?;
            if hi < lo { return Err(invalid(kind)); }
            Ok([lo, hi])
        };
        let table = |key: &str| SpawnTable::load(&data["trappable_animal_weights"][key], sources,
            &format!("{} {key}", biome.label()));
        let allowed_pets = data.get("allowed_pets").map(|v| {
            let table = v.as_object().ok_or_else(|| invalid("allowed_pets"))?;
            if table.values().any(|enabled| !enabled.is_boolean()) { return Err(invalid("allowed_pets")); }
            Ok(sources.iter().filter_map(|&(kind, uri, _)| {
                let Prey::Native(species) = kind else { return None };
                table.get(uri)?.as_bool()?.then_some(species)
            }).collect())
        }).transpose()?;
        let trees_per_hundred: [u8; 2] = serde_json::from_value(data["trees_per_hundred"].clone())
            .map_err(|_| invalid("trees_per_hundred"))?;
        let lure_speed_percent: [u16; 3] = serde_json::from_value(data["lure_speed_percent"].clone())
            .map_err(|_| invalid("lure_speed_percent"))?;
        if trees_per_hundred[0] == 0 || trees_per_hundred[0] >= trees_per_hundred[1] {
            return Err(invalid("trees_per_hundred"));
        }
        if lure_speed_percent[0] == 0 || lure_speed_percent.windows(2).any(|p| p[0] >= p[1]) {
            return Err(invalid("lure_speed_percent"));
        }
        Ok(Self {
            allowed_pets, trees_per_hundred, lure_speed_percent,
            forest_margin: i32::from(positive("forest_margin")?),
            max_traps: usize::from(positive("max_traps")?),
            placement_attempts: positive("placement_attempts")?,
            clearance_radius: i32::from(positive("clearance_radius")?),
            max_spawn_distance: i32::from(positive("max_spawn_distance")?),
            threat_distance: i32::from(positive("threat_distance")?),
            min_distance_between_traps: data["min_distance_between_traps"].as_i64()
                .and_then(|n| i32::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(|| invalid("min_distance_between_traps"))?,
            check_interval_hours: hours(data, "check_traps_interval")?,
            regular: interval("default")?,
            rock: interval("rock")?,
            tables: TARGETS.iter().take_while(|&&key| matches!(key, "critters" | "bugs")
                || data["trappable_animals"].get(key).is_some()).map(|&key| table(key)).collect::<Result<_>>()?,
        })
    }

    //划区时保存占地最多的地表类型，不随每次诱饵位置改变。
    pub fn interval(&self, rocky: bool, level: usize) -> [f32; 2] {
        let hours = if rocky { self.rock } else { self.regular };
        hours.map(|h| h * 100.0 / f32::from(self.lure_speed_percent[level]))
    }
}

//群系清单仅作用于对应地图。
#[derive(Debug, Clone, Serialize)]
pub struct Catalog {
    grounds: [TrappingConfigDef; 3],
    animals: Vec<Animal>,
    pub game: Vec<GameAnimal>,
    pub snare_regions: Vec<(glam::IVec3, glam::IVec3)>,
    #[serde(skip)]
    pub models: [String; 2],
}

impl Catalog {
    //复用产物目录已经合并的物种定义，提前解析骨架、外观和概率。
    pub(super) fn load(reader: &TableReader<'_>, sources: &[(Species, &str, &Value)]) -> Result<Self> {
        let load = |uri: &str| reader.registry.load_merged_json(reader.vfs, uri);
        let base = load(GROUNDS)?;
        let desert = load("stonehearth/data/biome/desert/manifest.json")?;
        let arctic = load("stonehearth/data/biome/arctic/manifest.json")?;
        let mut animals = Vec::with_capacity(sources.len());
        let mut prey = Vec::new();
        for &(kind, uri, doc) in sources {
            assert_eq!(kind as usize, animals.len());
            animals.push(Animal::load(reader, uri, doc, &desert["overrides"])?);
            prey.push((Prey::Native(kind), uri, doc["entity_data"]["stonehearth:bait_trap"]["can_trap"] == true));
        }
        let mut game = Vec::new();
        //按完整标识排序，多个猎场共用的物种只编译一次。
        let weights = &base["components"]["stonehearth:trapping_grounds"]["trappable_animal_weights"];
        let extras: std::collections::BTreeSet<_> = TARGETS.iter()
            .filter_map(|&key| weights[key].as_object()).flat_map(|rows| rows.keys().map(String::as_str))
            .filter(|&uri| !sources.iter().any(|s| s.1 == uri)).collect();
        for uri in extras {
            let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.hunting_field_animals_s_invalid",
                &[format_args!("{uri}"), format_args!("{key}")]));
            let doc = load(uri)?;
            let animal = Animal::load(reader, uri, &doc, &desert["overrides"])?;
            let hunt = super::animal_products::HuntSpecies::read(reader, uri, &doc)?;
            let name = doc["entity_data"]["stonehearth:catalog"]["display_name"].as_str().ok_or_else(|| invalid("display_name"))?;
            let index = u16::try_from(game.len()).map_err(|_| invalid("trappable_animal_weights"))?;
            prey.push((Prey::Game(index), uri, doc["entity_data"]["stonehearth:bait_trap"]["can_trap"] == true));
            game.push(GameAnimal { name: lang::resolve_text(name), animal, hunt });
        }
        let overlay = |manifest: &Value, biome: BiomeKind| {
            let mut doc = base.clone();
            if let Some(key) = manifest["mixintos"].get(GROUNDS) {
                let path = key.as_str().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.smuggle_hunting_grounds_invalid", &[format_args!("{}", biome.label())])))?;
                merge_json(&mut doc, load(path)?);
            }
            TrappingConfigDef::load(&doc, &prey, biome)
        };
        let grounds = [
            TrappingConfigDef::load(&base, &prey, BiomeKind::TEMPERATE)?,
            overlay(&desert, BiomeKind::DESERT)?,
            overlay(&arctic, BiomeKind::ARCTIC)?,
        ];
        let snare = load("stonehearth:trapper:snare_trap")?;
        let snare_regions = super::items::collision_regions(snare.pointer("/components/region_collision_shape/region"));
        if snare_regions.is_empty() {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.hunting_traps_lack_available_impact").into()));
        }
        let model = |key: &str| -> Result<String> {
            let path = snare["components"]["model_variants"][key]["models"][0].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.game_model_missing_look", &[format_args!("{key}")])))?;
            let path = reader.registry.resolve_uri(path, "")?;
            if !reader.vfs.contains_file(&path) { return Err(AssetError::NotFound(path)); }
            Ok(path)
        };
        Ok(Self { grounds, animals, game, snare_regions, models: [model("default")?, model("sprung")?] })
    }

    //选址、派工与界面使用同一套群系参数。
    pub fn rules(&self, biome: BiomeKind) -> &TrappingConfigDef {
        &self.grounds[biome.climate as usize]
    }

    //按物种直接取得捕获率与动作参数。
    pub fn animal(&self, species: Species) -> &Animal {
        &self.animals[species as usize]
    }
}
