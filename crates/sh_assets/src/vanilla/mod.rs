use crate::i18n as lang;
pub mod amberstone;
pub mod constants;
pub mod health;
pub mod medicine;
pub mod shop;
pub mod construction;
pub mod conversation;
pub mod animal_products;
pub mod trapping;
pub mod pasture;
pub mod crops_ecology;
pub mod farming;
pub mod items;
pub mod fixtures;
pub mod geomancy;
pub mod hydrology;
pub mod jobs;
pub mod kingdoms;
pub mod races;
pub mod labor;
pub mod journal;
pub mod proclamation;
pub mod materials;
pub mod meals;
pub mod firepit;
pub mod goblin_tribute;
pub mod hestia;
pub mod visits;
pub mod crypt;
pub mod decay;
pub mod sleep;
pub mod social;
pub mod terrain;
pub mod landscape_entities;
pub mod landmarks;
pub mod monsters_gm;
pub mod enemy_moves;
pub mod tentacles;
pub mod mood;
pub mod appeal;
pub mod orc_war;
pub mod raids;
pub mod recipes;
pub mod traits_thoughts;
pub mod tonics;
pub mod town_bonuses;
pub mod town_trials;
pub mod treasure;
pub mod workshop;
pub mod weather;

use crate::defs::{CropCatalog, ResourceCatalog, ResourceId};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//将个人需求和工作效用映射到核心包指定的优先级区间。
#[derive(Clone, Copy, Debug, serde::Deserialize, serde::Serialize)]
#[serde(try_from = "[f32; 2]")]
pub struct NeedPriority([f32; 2]);

impl TryFrom<[f32; 2]> for NeedPriority {
    type Error = &'static str;

    //只允许归一化的升序区间，两个端点相等时优先级固定。
    fn try_from([min, max]: [f32; 2]) -> Result<Self, Self::Error> {
        if !(0.0..=1.0).contains(&min) || !(min..=1.0).contains(&max) {
            return Err(lang::tr("assets.vanilla.task_priority_should_between_ascending"));
        }
        Ok(Self([min, max]))
    }
}

impl NeedPriority {
    //按当前需求强度在区间内线性插值。
    pub fn score(&self, severity: f32) -> f32 {
        let [min, max] = self.0;
        min + (max - min) * severity.clamp(0.0, 1.0)
    }
}

//男女角色分别按动作轨道的速度和骨骼帧数计算时长。
fn human_effect_seconds(vfs: &ModVfs, registry: &ModRegistry, effect: &str) -> crate::error::Result<[f32; 2]> {
    use crate::error::AssetError;
    let path = format!("stonehearth/data/rigs/entities/humans/effects/{effect}.json");
    let doc = registry.load_merged_json(vfs, &path)?;
    let track = &doc["tracks"]["animation"];
    let file = track["animation"].as_str()
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_animated_tracks_2", &[format_args!("{path}")])))?;
    let speed = track["speed"].as_f64().unwrap_or(1.0) as f32;
    let mut seconds = [0.0; 2];
    for (gender, dir) in ["male", "female"].into_iter().enumerate() {
        let uri = format!("stonehearth/data/rigs/entities/humans/animations/{dir}/{file}");
        let duration = crate::rig::load_animation(vfs, registry, file, &uri)?.duration_sec() / speed;
        if !duration.is_finite() || duration <= 0.0 {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.invalid_time_speed_play", &[format_args!("{uri}")])));
        }
        seconds[gender] = duration;
    }
    Ok(seconds)
}

pub use constants::VanillaConstants;
pub use crops_ecology::{
    BiomeEcologyConfig, BiomeSeasonConfig, EcologyCatalog, KingdomStartConfig, LoadoutPackDef,
    PastureAnimalDef, PastureFeed,
};
pub use trapping::TrappingConfigDef;
pub use items::{
    ConsumableHealSpec, DrinkSpec, EquipmentSpec, FoodSpec, FurnitureSpec, ItemMeta, SiegeGizmoSpec,
    StorageSpec,
};
pub use jobs::{JobCatalog, JobPerkDef, TaskGroupMask, VanillaJobDef};
pub use materials::{MaterialMask, MaterialRegistry, StockpileFilterCategory, StockpileFilterGroup};
pub use monsters_gm::{
    GmArcDef, GmCampaignDef, GmEncounterDef, ModCritterDef, ModMonsterDef, ModUnitDef,
    MonsterTuningDef, MonstersAndGmCatalog, ShopEncounterDef,
};
pub use recipes::{RecipeCatalog, RecipeId, RecipeIngredientMatcher, VanillaIngredient, VanillaRecipeDef};
pub use traits_thoughts::{ThoughtId, TraitsAndThoughtsCatalog, VanillaThoughtDef, VanillaTraitDef};

//由核心定义和模组补丁编译的玩法数据。
#[derive(Debug, Clone)]
pub struct VanillaData {
    pub constants: VanillaConstants,
    pub firepit: firepit::FirepitRules,
    pub tribute: goblin_tribute::Rules,
    pub hestia: hestia::Rules,
    pub visits: visits::Visits,
    pub crypt: crypt::CryptRules,
    pub amberstone: amberstone::Rules,
    pub orc_war: orc_war::Rules,
    pub raid_parties: raids::Parties,
    pub tentacles: tentacles::TentacleRules,
    pub embark: crate::gameplay::EmbarkRules,
    pub tutorial_bench: ResourceId,
    pub construction: construction::BuildingMaterials,
    pub conversation: conversation::ConversationCatalog,
    pub terrain: Vec<terrain::TerrainProfile>,
    pub vegetation: Vec<landmarks::vegetation::Vegetation>,
    pub landmarks: landmarks::Landmarks,
    pub treasure: treasure::TreasureRules,
    pub animal_products: animal_products::AnimalProducts,
    pub landscape_entities: Vec<Vec<Option<landscape_entities::LandscapeEntity>>>,
    pub materials: MaterialRegistry,
    pub jobs: JobCatalog,
    pub promotion: jobs::PromotionClips,
    pub geomancer_cast: geomancy::CastClips,
    pub labor: labor::LaborRules,
    pub tonics: tonics::Tonics,
    pub recipes: RecipeCatalog,
    pub ecology: EcologyCatalog,
    pub races: races::Catalog,
    pub kingdoms: Vec<kingdoms::Kingdom>,
    pub traits_thoughts: TraitsAndThoughtsCatalog,
    pub meal_thoughts: meals::MealThoughts,
    pub journal: journal::JournalCatalog,
    pub monsters_gm: MonstersAndGmCatalog,
    pub caravans: shop::CaravanRules,
    pub town_bonuses: town_bonuses::TownBonuses,
    pub town_trials: Vec<town_trials::TownTrials>,
    pub celebrations: town_trials::Celebrations,
}

impl VanillaData {
    //扩展王国声明开局作物时使用自己的清单，其余王国沿用基础派系。
    pub fn initial_crops(&self, base: u8, profile: Option<u8>) -> &std::collections::BTreeSet<String> {
        profile.and_then(|id| self.kingdoms[id as usize].initial_crops.as_ref())
            .unwrap_or(&self.ecology.kingdoms[base as usize].initial_crops)
    }

    //从资源包建立客户端与服务端共用的玩法数据。
    pub fn load(
        vfs: &std::sync::Arc<ModVfs>,
        registry: &ModRegistry,
        resources: &ResourceCatalog,
        crops: &CropCatalog,
        materials: MaterialRegistry,
        constants: VanillaConstants,
        treasure: treasure::TreasureRules,
    ) -> crate::error::Result<Self> {
        let (embark, tutorial_bench) = crate::gameplay::EmbarkRules::load(vfs, registry, resources)?;
        let firepit = firepit::FirepitRules::load(vfs, registry, resources, &materials)?;
        let labor: labor::LaborRules = registry.definition(vfs, "sh_core:labor")?;
        let [min, max] = labor.wander_radius;
        if min == 0 || min > max || !(0.0 < labor.wander_speed && labor.wander_speed <= 1.0) {
            return Err(crate::error::AssetError::Definition(lang::tr("assets.vanilla.walk_radius_shall_positive_more").into()));
        }
        let construction = construction::BuildingMaterials::load(&constants, resources, &materials)?;
        let jobs = JobCatalog::load(vfs, registry, resources, &materials)?;
        let recipes = RecipeCatalog::load(vfs, registry, resources, &materials, &jobs, &treasure.currency)?;
        recipes.validate_experience(&jobs)?;
        let reader = treasure::TableReader { vfs, registry, resources, currency: &treasure.currency };
        let mut seeds = kingdoms::initial_crops(&reader, crops)?;
        let ecology = EcologyCatalog::load(&reader, &mut seeds, &materials)?;
        ecology.validate_loadouts()?;
        ecology.validate_animal_zones(&constants.social)?;
        let traits_thoughts = TraitsAndThoughtsCatalog::load(vfs, registry, &jobs, resources)?;
        let meal_thoughts = meals::MealThoughts::load(vfs, registry, &constants.meals, &traits_thoughts)?;
        constants.mood.appeal.validate(&traits_thoughts)?;
        constants.sleep.health.validate_thoughts(&traits_thoughts)?;
        let mut monsters_gm = MonstersAndGmCatalog::load(&reader, &materials)?;
        if let Some(rules) = &constants.sleep.health.special {
            rules.load_attacks(vfs, registry, constants.sleep.health.behavior.special_care.as_ref().unwrap(),
                resources, &mut monsters_gm)?;
        }
        let caravans = shop::CaravanRules::load(&monsters_gm, &reader)?;
        let animal_products = animal_products::AnimalProducts::load(&reader, &materials)?;
        let (town_trials, celebrations) = town_trials::load(&monsters_gm, &ecology, &reader, &jobs, &constants, crops)?;
        let races = races::load(vfs, registry, &jobs)?;
        let kingdoms = kingdoms::load(vfs, registry, resources, &ecology, &jobs, &town_trials, &materials, &traits_thoughts, &mut seeds, &races)?;
        //配方目录比自定义王国先编译，此时再核对王国标识及其基础职业表。
        for recipe in &recipes.recipes {
            let Some(id) = &recipe.required_kingdom else { continue };
            let slot = kingdoms.iter().find(|k| k.id == *id).map(|k| k.base)
                .or_else(|| ecology.kingdoms.iter().find(|k| k.kingdom_uri == *id).map(|k| k.kingdom_idx));
            if slot.is_none_or(|n| recipe.kingdom_mask & (1 << n) == 0) {
                return Err(crate::error::AssetError::Definition(format!("配方 {} 不在王国 {id} 的职业表中", recipe.full_id)));
            }
        }
        let tribute = goblin_tribute::Rules::load(&monsters_gm, &reader, &materials)?;
        let hestia = hestia::Rules::load(&reader)?;
        let visits = visits::Visits::load(&reader)?;
        let amberstone = amberstone::Rules::load(&reader, &materials, &monsters_gm, &jobs, &traits_thoughts)?;
        let orc_war = orc_war::Rules::load(&monsters_gm, &reader, &recipes, &jobs)?;
        let raid_parties = raids::Parties::load(&reader, &monsters_gm, &orc_war, &materials)?;
        let crypt = crypt::CryptRules::load(&reader, &monsters_gm)?;
        let tentacles = tentacles::TentacleRules::load(vfs, registry)?;

        let mut landmarks = landmarks::Landmarks::load(vfs, &reader)?;
        for mineral in &landmarks.minerals {
            if !ecology.biomes.iter().any(|b| b.mining_loot_by_kind.contains_key(&mineral.kind)) {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.layer_mining_drop_sheet_available", &[format_args!("{}", mineral.tag), format_args!("{}", mineral.kind)])));
            }
        }
        landmarks.compile_saplings(crops, &reader)?;
        let mut terrain = Vec::new();
        let mut vegetation = Vec::new();
        let mut landscape_entities = Vec::new();
        for biome in &resources.biomes {
            let doc = registry.load_merged_json(vfs, &biome.generation)?;
            let profile = terrain::TerrainProfile::load(&doc, &biome.generation)?;
            terrain.push(profile);
            vegetation.push(landmarks::vegetation::Vegetation::load(&reader, &mut landmarks, &doc, profile)?);
            landscape_entities.push(landscape_entities::load(&reader, biome, &doc));
        }
        //按别名排序后一次性编译所有树桩，保证两端的采集点编号相同。
        let stumps: std::collections::BTreeSet<_> = landmarks.flora.iter().map(|f| &f.node)
            .chain(landscape_entities.iter().flatten().flatten()).filter_map(|e| e.stump.clone()).collect();
        for uri in stumps {
            let doc = registry.load_merged_json(vfs, &uri)?;
            let invalid = || crate::error::AssetError::Definition(format!("无效的树桩定义 {uri}"));
            let flora = landmarks::LandmarkFlora::read(&uri, &doc, &reader).filter(|f| f.harvestable).ok_or_else(invalid)?;
            let species = u16::try_from(landmarks.flora.len()).map_err(|_| invalid())?;
            landmarks.stumps.insert(uri, species);
            landmarks.flora.push(flora);
        }
        //野生植株不一定有独立的种子或农田配方，整株重栽仍应生成同一种可采集实体。
        for (index, plant) in landmarks.flora.iter().enumerate() {
            if let Some(item) = plant.node.transplant {
                landmarks.saplings.insert(item, index as u16);
            }
        }

        log::info!(
            "{}", lang::trf("assets.vanilla.original_data_pre_compilation_completed", &[format_args!("{}", resources.len()),
                format_args!("{}", crops.len()),
                format_args!("{}", recipes.recipes.len()),
                format_args!("{}", traits_thoughts.traits.len()),
                format_args!("{}", traits_thoughts.thoughts.len()),
                format_args!("{}", monsters_gm.monsters.len()),
                format_args!("{}", monsters_gm.shops.len()),
                format_args!("{}", monsters_gm.campaigns.len())]));

        let data = Self {
            embark,
            tutorial_bench,
            conversation: conversation::ConversationCatalog::load(vfs)?,
            landmarks,
            landscape_entities,
            treasure,
            animal_products,
            terrain,
            vegetation,
            constants,
            firepit,
            tribute,
            hestia,
            visits,
            crypt,
            amberstone,
            orc_war,
            construction,
            materials,
            jobs,
            promotion: jobs::PromotionClips::load(vfs, registry)?,
            geomancer_cast: geomancy::CastClips::load(vfs, registry)?,
            labor,
            tonics: tonics::Tonics::load(vfs, registry, resources, &traits_thoughts)?,
            recipes,
            ecology,
            races,
            kingdoms,
            traits_thoughts,
            meal_thoughts,
            journal: journal::JournalCatalog::load(vfs, registry),
            monsters_gm,
            caravans,
            raid_parties,
            tentacles,
            town_bonuses: town_bonuses::TownBonuses::load(vfs, registry)?,
            town_trials,
            celebrations,
        };
        data.validate_recipe_grants()?;
        Ok(data)
    }
}
