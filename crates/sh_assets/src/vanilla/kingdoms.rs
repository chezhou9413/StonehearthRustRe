use crate::i18n as lang;
pub mod encounters;
use encounters::{Nursery, Wave};
use std::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    palette::BiomeKind, vfs::ModVfs};
use super::{EcologyCatalog, jobs::JobCatalog};
use super::town_trials::{ChoiceCard, TownTrials, TrialNeed};

//扩展王国沿用基础王国的生产与战役，可指定独立的物资包。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    base: String,
    name: String,
    description: String,
    story: String,
    card: String,
    biome: String,
    race: String,
    #[serde(default)] residents: Vec<String>,
    names: Vec<String>,
    towns: Vec<String>,
    #[serde(default)] exclusive_jobs: BTreeSet<String>,
    #[serde(default)] job_names: BTreeMap<String, String>,
    #[serde(default)] supplies: BTreeMap<String, u32>,
    loadouts: Option<String>,
    progression: Option<String>,
    nursery: Option<String>,
    customs: Option<String>,
    guide: Option<String>,
    dragon_dialogue: Option<[String; 2]>,
    travel_stall: Option<(String, String)>,
    night_effect: Option<String>,
    #[serde(default)] minimum_founders: u8,
    glory_waves: Option<String>,
    #[serde(default)] disable_daily_immigration: bool,
    goblin_models: Option<GoblinModels>,
    camp_models: Option<CampModels>,
}

//营旗按未建城、活力、力量、巧思排序，已升级的火塘使用路线指定的实体。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct CampModels {
    pub banners: [Option<String>; 4],
    pub firepit: String,
}

//人形骨架上的哥布林身体、头饰与职业服装，部件在创建外观模板时装配。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct GoblinModels {
    pub body: String,
    pub hair: Vec<String>,
    pub tattoos: Vec<String>,
    pub outfits: BTreeMap<String, Outfit>,
}

//头盔替代头发，盔甲替代职业服装。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Outfit {
    pub body: String,
    pub female: Option<String>,
    pub helmet: Option<String>,
}

//出生王国的特质替换、定居心情、梯子与疾病抗性。
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Customs {
    pub replace: BTreeMap<String, String>,
    pub remove: BTreeSet<String>,
    pub if_empty: String,
    pub founding: [String; 2],
    pub wading: String,
    pub ladder: String,
    immunities: Vec<String>,
    #[serde(skip_deserializing)] pub immune: [bool; super::medicine::DIAGNOSES.len()],
}

use super::races::{Catalog as Races, CitizenRace as Race};

//放置书籍后开放的图文目录，使用原包词典中的标题和正文。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Guide {
    pub item: String,
    pub icon: String,
    pub title: String,
    pub pages: Vec<Article>,
}

//文章按目录顺序分组，段落标记区分小标题与正文。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Article {
    pub group: String,
    pub title: String,
    pub image: String,
    pub paragraphs: Vec<(bool, String)>,
}

//顺序由清单和载入顺序决定，物资在装载时转换为运行时编号。
#[derive(Debug, Clone, Serialize)]
pub struct Kingdom {
    pub id: String,
    pub base: u8,
    pub name: String,
    pub description: String,
    pub story: String,
    pub card: String,
    pub biome: BiomeKind,
    pub race: Race,
    pub residents: Vec<Race>,
    pub names: Vec<String>,
    pub towns: Vec<String>,
    pub exclusive_jobs: BTreeSet<String>,
    pub job_names: BTreeMap<String, String>,
    pub supplies: Vec<(ResourceId, u32)>,
    #[serde(skip)] pub loadouts: Option<Vec<super::LoadoutPackDef>>,
    pub initial_crops: Option<BTreeSet<String>>,
    pub progression: Option<Box<Progression>>,
    pub nursery: Option<Nursery>,
    pub customs: Option<Customs>,
    pub guide: Option<Guide>,
    pub dragon_dialogue: Option<[String; 2]>,
    pub travel_stall: Option<(String, String)>,
    pub night_effect: Option<String>,
    pub minimum_founders: u8,
    pub glory_waves: Vec<Wave>,
    pub disable_daily_immigration: bool,
    pub goblin_models: Option<GoblinModels>,
    pub camp_models: Option<CampModels>,
}

//菜单顺序和效果编号分离，沿用本体的命名、交付、庆典和取消流程。
#[derive(Debug, Clone, Serialize)]
pub struct Progression {
    pub trials: TownTrials,
    pub shrines: [Option<Shrine>; 3],
    pub allies: [Option<Allies>; 3],
}

//同一座神龛的战士和工人各自计时。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Allies {
    pub count: u8,
    pub minutes: u32,
    pub groups: [Vec<Ally>; 2],
}

//按种族权重抽取盟友，再从该族可选职业中等概率抽取。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Ally {
    pub race: String,
    pub weight: u16,
    pub jobs: Vec<String>,
}

//神龛只改变所属城镇的居民。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Shrine {
    pub attributes: [u8; 3],
    pub curiosity: u8,
    pub job_start_level: u8,
}

//三组路线分别对应营旗、炉火和神龛。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Route {
    path: u8,
    name: String,
    description: String,
    icon: String,
    #[serde(default)] requirements: Vec<TrialNeed>,
    hearth: Option<String>,
    facility: Option<[String; 2]>,
    shrine: Option<Shrine>,
    allies: Option<Allies>,
}

//只保留本包开放的路线。共享的基础王国和其他派系继续使用各自的表。
fn progression(vfs: &ModVfs, registry: &ModRegistry, path: &str, resources: &ResourceCatalog,
    jobs: &JobCatalog, base: &TownTrials, kingdom: u8, materials: &super::MaterialRegistry, races: &Races) -> Result<Box<Progression>> {
    let stages = registry.definition::<[Vec<Route>; 3]>(vfs, path)?;
    let mut p = Box::new(Progression { trials: base.clone(), shrines: [None; 3], allies: Default::default() });
    p.trials.monument_recipes.clear();
    let invalid = |id: &str| AssetError::Definition(lang::trf("assets.vanilla.urban_route_test_reference_valid", &[format_args!("{path}"), format_args!("{id}")]));
    for (stage, routes) in stages.into_iter().enumerate() {
        if routes.is_empty() { return Err(invalid(lang::tr("assets.vanilla.lack_phase"))); }
        let cards = &mut p.trials.choices[stage];
        cards.clear();
        for mut route in routes {
            let slot = route.path as usize;
            let icon = registry.resolve_uri(&route.icon, path)?;
            if slot >= 3 || cards.iter().any(|c| c.path == route.path) || !vfs.contains_file(&icon)
                || route.name.trim().is_empty() || route.description.trim().is_empty()
                || (stage == 0) != route.requirements.is_empty()
                || (stage == 2) != route.shrine.is_some() || route.shrine.is_some_and(|s| s.curiosity == 0 || !(1..=6).contains(&s.job_start_level))
                || (stage == 2) != route.facility.is_some() { return Err(invalid(&route.name)); }
            if let Some(allies) = route.allies {
                if stage != 2 || allies.count == 0 || allies.minutes == 0 || allies.groups.iter().any(|pool|
                    pool.is_empty() || pool.iter().any(|a| a.weight == 0 || a.jobs.is_empty() || races.resolve(&a.race).is_none()
                        || a.jobs.iter().any(|job| jobs.get(kingdom, job).is_none()))) {
                    return Err(invalid(&route.name));
                }
                p.allies[slot] = Some(allies);
            }
            if stage > 0 {
                let trial = &mut p.trials.trials[stage - 1][slot];
                if let Some(hearth) = route.hearth {
                    if stage != 1 || !resources.find(&hearth).is_some_and(|id| resources.get(id).meta.furniture.is_some()) {
                        return Err(invalid(&hearth));
                    }
                    trial.new_facility_uri = hearth;
                }
                if let Some([old, new]) = route.facility {
                    let fixture = |id: &str| resources.find(id).and_then(|id| resources.get(id).meta.furniture.as_ref());
                    if !fixture(&old).zip(fixture(&new)).is_some_and(|(a,b)| a.footprint == b.footprint)
                        || !route.requirements.iter().any(|r| matches!(r, TrialNeed::PlacedItem {uri} if uri == &old)) {
                        return Err(invalid(&old));
                    }
                    trial.old_facility_uri = old;
                    trial.new_facility_uri = new;
                    p.shrines[slot] = route.shrine;
                }
                for need in &mut route.requirements {
                    if let TrialNeed::StockGroup { material, items, .. } = need {
                        let (mask, extra) = materials.query_mask(material).ok_or_else(|| invalid(material))?;
                        items.extend(resources.ids().filter(|&id| {
                            let meta = &resources.get(id).meta;
                            meta.material_mask.contains_all(mask) && extra.iter().all(|tag| meta.extra_tags.contains(tag))
                        }));
                    }
                    let ok = match &*need {
                        TrialNeed::GiveItem { uri, count, keep_items } => *keep_items && *count > 0 && resources.find(uri).is_some(),
                        TrialNeed::StockGroup { items, count, .. } => *count > 0 && !items.is_empty(),
                        TrialNeed::JobLevel { uri, level } => jobs.get(kingdom, uri).is_some_and(|j| *level > 0 && *level <= j.max_level),
                        TrialNeed::PlacedItem { uri } => stage == 2 && uri == &trial.old_facility_uri,
                        TrialNeed::Happiness { min_value, .. } => *min_value <= 100,
                        TrialNeed::NetWorth { value } => *value > 0,
                        _ => false,
                    };
                    if !ok { return Err(invalid(&format!("{need:?}"))); }
                }
                trial.rewards = Default::default();
                trial.quest.requirements = route.requirements;
                trial.quest.title = route.name.clone();
                trial.quest.dialog_title = route.name.clone();
                trial.quest.text = route.description.clone();
                let d = &mut trial.proclamation;
                d.title = lang::message("assets.vanilla.done", &[format_args!("{}", route.name)]);
                d.dialog_title = d.title.clone();
                d.tier_title = lang::message("assets.vanilla.urban_level", &[format_args!("{}", stage + 1)]);
                d.reward_message = route.description.clone();
                d.reward_message_ctd.clear();
                d.achievements = vec![super::proclamation::Achievement { name: route.name.clone(), icon: icon.clone() }];
            }
            cards.push(ChoiceCard { path: route.path, name: route.name, description: route.description,
                icon, sort_order: cards.len() as i64 });
        }
    }
    Ok(p)
}

impl super::VanillaData {
    //选人、联机校验和落营发放都以城镇所属派系为准。
    pub fn loadouts(&self, base: u8, profile: Option<u8>) -> &[super::LoadoutPackDef] {
        profile.and_then(|i| self.kingdoms[i as usize].loadouts.as_deref())
            .unwrap_or(&self.ecology.loadouts_by_kingdom[base as usize])
    }

    //只在本派系可选的清单中解析物资包编号。
    pub fn loadout(&self, base: u8, profile: Option<u8>, key: &str) -> Option<&super::LoadoutPackDef> {
        self.loadouts(base, profile).iter().find(|p| p.key == key)
    }
}

//基础王国和扩展王国共用一份开局作物表，缺省的扩展王国沿用基础王国的清单。
pub(super) type InitialCrops = BTreeMap<String, BTreeSet<String>>;

//种植清单支持布尔键值表和字符串数组，休耕与禁用项不计入已学会的作物。
pub(super) fn initial_crops(reader: &super::treasure::TableReader<'_>, crops: &crate::defs::CropCatalog) -> Result<InitialCrops> {
    let doc = reader.registry.load_merged_json(reader.vfs, "stonehearth:farmer:initial_crops")?;
    let invalid = |id: &str| AssetError::Definition(lang::trf("assets.vanilla.invalid_initial_crops", &[format_args!("{id}")]));
    let by_kingdom = doc["crops_by_kingdom"].as_object().ok_or_else(|| invalid("crops_by_kingdom"))?;
    let mut seeds = BTreeMap::new();
    for (id, list) in by_kingdom {
        let mut keys = BTreeSet::new();
        match list {
            serde_json::Value::Object(entries) => {
                for (key, value) in entries {
                    if value.as_bool().ok_or_else(|| invalid(id))? { keys.insert(key.clone()); }
                }
            }
            serde_json::Value::Array(entries) => {
                for value in entries { keys.insert(value.as_str().ok_or_else(|| invalid(id))?.to_owned()); }
            }
            _ => return Err(invalid(id)),
        }
        keys.remove("fallow");
        if let Some(key) = keys.iter().find(|key| !crops.contains_crop(key)) {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.initial_seeds_cite_unknown_crops",
                &[format_args!("{id}"), format_args!("{key}")])));
        }
        seeds.insert(id.clone(), keys);
    }
    Ok(seeds)
}

//前三个王国编号保留给本体，联机选人时同一份目录最多容纳 256 项。
pub(super) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog,
    ecology: &EcologyCatalog, jobs: &JobCatalog, trials: &[TownTrials], materials: &super::MaterialRegistry,
    traits: &super::TraitsAndThoughtsCatalog, seeds: &mut InitialCrops, races: &Races) -> Result<Vec<Kingdom>> {
    let mut result = Vec::<Kingdom>::new();
    for package in registry.summaries() {
        let Some(path) = &package.kingdom_defs else { continue };
        for row in registry.definition::<Vec<Definition>>(vfs, path)? {
            let invalid = |message: &str| AssetError::Definition(lang::trf("assets.vanilla.kingdom", &[format_args!("{path}"), format_args!("{}", row.id), format_args!("{message}")]));
            if !row.id.split_once(':').is_some_and(|(ns, key)| ns == package.namespace && !key.trim().is_empty())
                || result.iter().any(|d| d.id == row.id) || result.len() >= 253 {
                return Err(invalid(lang::tr("assets.vanilla.ineffective_marking_repetition_exceeding_maximum")));
            }
            if row.names.is_empty() || row.towns.is_empty() || row.names.iter().chain(&row.towns)
                .chain([&row.name, &row.description, &row.story]).any(|s| s.trim().is_empty()) {
                return Err(invalid(lang::tr("assets.vanilla.lack_description_demographic_name_geographical")));
            }
            let base = ecology.kingdoms.iter().find(|k| k.kingdom_uri == row.base)
                .ok_or_else(|| invalid(lang::tr("assets.vanilla.fundamental_kingdom_registered")))?.kingdom_idx;
            let biome = resources.biomes.iter().find(|b| b.id == row.biome)
                .ok_or_else(|| invalid(lang::tr("assets.vanilla.recommended_group_registered")))?.kind;
            let card = registry.resolve_uri(&row.card, path)?;
            if !vfs.contains_file(&card) { return Err(invalid(&lang::trf("assets.vanilla.missing_card", &[format_args!("{card}")]))); }
            for alias in row.exclusive_jobs.iter().chain(row.job_names.keys()) {
                if jobs.get(base, alias).is_none() { return Err(invalid(&lang::trf("assets.vanilla.i_t_find_job", &[format_args!("{alias}")]))); }
            }
            if row.exclusive_jobs.iter().any(|id| !id.starts_with(&format!("{}:jobs:", package.namespace))) {
                return Err(invalid(lang::tr("assets.vanilla.only_exclusive_occupation_package_restricted")));
            }
            let loadouts = row.loadouts.map(|uri| super::crops_ecology::load_loadouts(
                vfs, registry, resources, &registry.resolve_uri(&uri, path)?)).transpose()?;
            let initial_crops = seeds.remove(&row.id);
            let mut supplies = Vec::new();
            for (uri, &amount) in &row.supplies {
                let id = resources.find(uri).filter(|_| amount > 0)
                    .ok_or_else(|| invalid(&lang::trf("assets.vanilla.start_up_material_quantities_found", &[format_args!("{uri}")])))?;
                supplies.push((id, amount));
            }
            if let Some(camp) = &row.camp_models {
                for file in camp.banners.iter().flatten().chain(std::iter::once(&camp.firepit)) {
                    if !file.ends_with(".qb") || !vfs.contains_file(file) { return Err(invalid(&lang::trf("assets.vanilla.lack_camp_model", &[format_args!("{file}")]))); }
                }
            }
            let race = races.resolve(&row.race).ok_or_else(|| invalid(&row.race))?;
            let residents = row.residents.iter().map(|id| races.resolve(id).ok_or_else(|| invalid(id)))
                .collect::<Result<Vec<_>>>()?;
            if let Some(models) = &row.goblin_models {
                if !matches!(race, Race::Goblin) || models.hair.is_empty() || models.tattoos.is_empty()
                    || !models.outfits.contains_key("stonehearth:jobs:worker")
                    || models.outfits.keys().any(|job| jobs.get(base, job).is_none()) {
                    return Err(invalid(lang::tr("assets.vanilla.coblin_s_appearance_professional_costume")));
                }
                for file in std::iter::once(&models.body).chain(&models.hair).chain(&models.tattoos)
                    .chain(models.outfits.values().flat_map(|o| std::iter::once(&o.body).chain(&o.female).chain(&o.helmet))) {
                    if !file.ends_with(".qb") || !vfs.contains_file(file) { return Err(invalid(&lang::trf("assets.vanilla.missing_models", &[format_args!("{file}")]))); }
                }
            }
            if row.night_effect.as_ref().is_some_and(|p| !vfs.contains_file(p)) {
                return Err(invalid(lang::tr("assets.vanilla.missing_night_effects_file")));
            }
            if let Some((item, icon)) = &row.travel_stall
                && (!vfs.contains_file(icon) || !resources.find(item).is_some_and(|id| resources.get(id).meta.furniture.is_some())) {
                return Err(invalid(lang::tr("assets.vanilla.again_booth_command_icon_invalid")));
            }
            let mut customs = row.customs.map(|uri| registry.definition::<Customs>(vfs, &registry.resolve_uri(&uri, path)?)).transpose()?;
            if let Some(c) = &mut customs {
                if !vfs.contains_file(&c.ladder) || c.founding.iter().chain([&c.wading]).any(|id| traits.find_thought(id).is_none()) {
                    return Err(invalid(lang::tr("assets.vanilla.home_moods_ladder_models_working")));
                }
                for id in c.replace.values().chain([&c.if_empty]) {
                    let def = traits.get_trait(id).ok_or_else(|| invalid(&lang::trf("assets.vanilla.quality_found", &[format_args!("{id}")])))?;
                    if let Some(pet) = &def.companion && !resources.find(pet).is_some_and(|n| resources.get(n).meta.pet.is_some()) {
                        return Err(invalid(&lang::trf("assets.vanilla.i_t_find_pet", &[format_args!("{pet}")])));
                    }
                }
                for id in &c.immunities {
                    let doc = registry.load_merged_json(vfs, id)?;
                    let categories = doc["disallowed_categories"].as_array().ok_or_else(|| invalid(lang::tr("assets.vanilla.vaccination_category")))?;
                    for (slot, name) in super::medicine::DIAGNOSES.iter().enumerate() {
                        c.immune[slot] |= categories.iter().any(|n| n.as_str() == Some(*name));
                    }
                }
            }
            let guide = row.guide.map(|uri| registry.definition::<Guide>(vfs, &registry.resolve_uri(&uri, path)?)).transpose()?;
            if let Some(g) = &guide && (g.pages.is_empty() || !vfs.contains_file(&g.icon)
                || !resources.find(&g.item).is_some_and(|id| resources.get(id).meta.furniture.is_some())
                || g.pages.iter().any(|p| !vfs.contains_file(&p.image) || p.paragraphs.is_empty())) {
                return Err(invalid(lang::tr("assets.vanilla.invalid_book_icon_article_graphics")));
            }
            let nursery = row.nursery.map(|uri| registry.definition::<Nursery>(vfs, &registry.resolve_uri(&uri, path)?)).transpose()?;
            let glory_waves = row.glory_waves.map(|uri| registry.definition::<Vec<Wave>>(vfs, &registry.resolve_uri(&uri, path)?))
                .transpose()?.unwrap_or_default();
            if !encounters::validate(vfs, resources, nursery.as_ref(), &glory_waves) {
                return Err(invalid(lang::tr("assets.vanilla.irrelevance_nursery_facilities_child_rearing")));
            }
            let progression = row.progression.map(|uri| progression(vfs, registry,
                &registry.resolve_uri(&uri, path)?, resources, jobs, &trials[base as usize], base, materials, races)).transpose()?;
            result.push(Kingdom { id: row.id, name: row.name, description: row.description, story: row.story, progression, guide, nursery, customs, glory_waves,
                dragon_dialogue: row.dragon_dialogue, travel_stall: row.travel_stall, minimum_founders: row.minimum_founders, night_effect: row.night_effect, disable_daily_immigration: row.disable_daily_immigration,
                camp_models: row.camp_models, goblin_models: row.goblin_models, base, biome, card, race, residents, names: row.names, towns: row.towns, supplies,
                initial_crops, loadouts, exclusive_jobs: row.exclusive_jobs, job_names: row.job_names });
        }
    }
    Ok(result)
}
