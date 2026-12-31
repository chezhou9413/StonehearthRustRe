use crate::i18n::{self as lang, ExpectText as _};
pub mod building_template;
pub mod catalog;
pub mod color_map;
pub mod cubemitter;
pub mod defs;
pub mod encounters;
pub mod error;
pub mod event_rules;
pub mod fuel;
pub mod biomes;
pub mod components;
pub mod needs;
pub mod water;
pub mod fixtures;
pub mod activities;
pub mod ui;
pub mod titles;
pub mod habitats;
pub mod abilities;
pub mod gameplay;
pub mod modifiers;
pub mod i18n;
pub mod map_options;
pub mod orbital;
pub mod logger;
pub mod loading;
use loading::{BasePack, Progress};
pub mod manifest;
pub mod mechanical;
pub mod mod_manager;
pub mod native;
pub mod palette;
pub mod paths;
pub mod profile;
pub mod qb;
pub mod rig;
pub mod vanilla;
pub mod settlement_events;
pub mod vfs;

pub use crate::paths::AssetPaths;
use std::sync::Arc;

use crate::building_template::{BrushCatalog, CompiledBlueprint, load_all_preset_templates};
use crate::catalog::EntityCatalog;
use crate::color_map::ColorRemap;
use crate::cubemitter::{CubemitterDef, load_cubemitter};
use crate::defs::{CropCatalog, ResourceCatalog};
use crate::error::Result;
use crate::manifest::{ModRegistry, ModSummary};
use crate::mod_manager::{DiscoveredMod, ModConfig, ModIssue, reconcile_config, validate_load_order};
use crate::palette::{AllBiomePalettes, BiomeKind, BiomePalette, Season, load_all_biome_palettes};
use crate::qb::{QbModel, parse_qb};
use crate::rig::{RigAnimation, RigSkeleton, load_animation, load_rig};
use crate::vanilla::VanillaData;
use crate::vanilla::materials::MaterialRegistry;
use crate::vfs::ModVfs;

// 统一的资产与 Mod 数据库入口，为模拟层与渲染层提供只读资产访问
pub struct AssetDatabase {
    pub ui: ui::Catalog,
    pub building: gameplay::BuildingRules,
    pub building_monitor: gameplay::BuildingMonitor,
    pub vfs: Arc<ModVfs>,
    pub registry: ModRegistry,
    pub discovered_mods: Vec<DiscoveredMod>,
    pub mod_config: ModConfig,
    pub mod_issues: Vec<ModIssue>,
    pub biome_palettes: AllBiomePalettes,
    pub catalog: EntityCatalog,
    pub brushes: BrushCatalog,
    pub building_templates: Vec<CompiledBlueprint>,
    pub resources: Arc<ResourceCatalog>,
    pub crops: Arc<CropCatalog>,
    pub vanilla: Arc<VanillaData>,
}

impl AssetDatabase {
    //离线工具与游戏共用包发现、依赖校验和排序。
    fn packages(paths: &AssetPaths, cfg: Option<&ModConfig>, base: Option<BasePack>, progress: &mut Progress)
        -> Result<(vfs::MountedPack, Vec<DiscoveredMod>, ModConfig, Vec<ModIssue>)> {
        progress.stage(2, lang::tr("assets.lib.reading_mod_configuration"));
        let saved;
        let cfg = match cfg {
            Some(draft) => draft,
            None => { saved = ModConfig::load(&paths.root)?; &saved }
        };
        progress.stage(3, lang::tr("assets.lib.scanning_core_content_player_mods"));
        let base = match base { Some(base) => base, None => BasePack::open(paths)? };
        let discovered_mods = mod_manager::discover_extensions(paths, base.manifest)?;
        progress.stage(5, lang::tr("assets.lib.checking_dependencies_conflicts_load_order"));
        let mut mod_config = reconcile_config(&discovered_mods, cfg);
        //同一轮发现的缺失模组一起报告，避免逐个补齐后才能看到下一条。
        let missing: Vec<_> = cfg.active_order.iter()
            .filter(|id| !mod_config.active_order.iter().any(|m| m.eq_ignore_ascii_case(id)))
            .map(|id| lang::trf("assets.lib.unable_find_enabled_mod_check", &[format_args!("{id}")]))
            .collect();
        if !missing.is_empty() { return Err(error::AssetError::Definition(missing.join("\n"))); }
        let (order, issues) = mod_manager::auto_sort_active_order(&discovered_mods, &mod_config.active_order);
        if !issues.is_empty() { return Err(error::AssetError::Definition(issues.join("\n"))); }
        mod_config.active_order = order;
        let mod_issues = validate_load_order(&discovered_mods, &mod_config.active_order);
        for issue in &mod_issues {
            match issue.severity {
                crate::mod_manager::ModIssueSeverity::Error => log::error!("{}", issue.message),
                crate::mod_manager::ModIssueSeverity::Warning => log::warn!("{}", issue.message),
            }
        }
        mod_manager::check_mod_errors(&mod_issues).map_err(error::AssetError::Definition)?;
        Ok((base.pack, discovered_mods, mod_config, mod_issues))
    }

    //只展开清单、词典、混入与覆盖，不装载本地代码，也不写回用户配置。
    pub fn offline_definitions(paths: &AssetPaths, language: &str, progress: &mut Progress) -> Result<(ModVfs, ModRegistry)> {
        let (base, packs, cfg, _) = Self::packages(paths, None, None, progress)?;
        let vfs = ModVfs::open_ordered(paths, &packs, &cfg.active_order, base, progress)?;
        let registry = ModRegistry::build(&vfs, progress)?;
        i18n::prepare(paths, &vfs, &registry, &packs, language)?.commit();
        Ok((vfs, registry))
    }

    //客户端与独立服务端共用项目目录、外部主包以及模组配置。
    pub fn open(paths: &AssetPaths, language: &str) -> Result<Self> {
        let mut headless = |_: u8, _: &str| {};
        let mut progress = Progress::new(&mut headless);
        let (db, locales) = Self::load(paths, language, None, None, &mut progress)?;
        locales.commit();
        progress.stage(100, lang::tr("assets.lib.service_content_loaded_complete"));
        Ok(db)
    }

    //先在独立目录内完成解析和绑定，调用者确认可切换后才提交词典。
    pub fn load(paths: &AssetPaths, language: &str, cfg: Option<&ModConfig>, base: Option<BasePack>,
        progress: &mut Progress) -> Result<(Self, i18n::LocaleUpdate)> {
        Self::load_ordered(paths, language, cfg, base, &[], progress)
    }

    //读档或加入联机世界时先确定本局物品编号，然后按正常流程编译所有派生表。
    pub fn load_ordered(paths: &AssetPaths, language: &str, cfg: Option<&ModConfig>, base: Option<BasePack>,
        item_order: &[String], progress: &mut Progress) -> Result<(Self, i18n::LocaleUpdate)> {
        let (base, discovered_mods, mod_config, mut mod_issues) = Self::packages(paths, cfg, base, progress)?;
        progress.stage(7, lang::tr("assets.lib.checking_source_patches_build_id"));
        native::source::check_build(&discovered_mods, &mod_config, &mut mod_issues)?;
        let vfs = Arc::new(ModVfs::open_ordered(paths, &discovered_mods, &mod_config.active_order, base, progress)?);
        let mut registry = ModRegistry::build(&vfs, progress)?;
        let native = Arc::new(native::NativeMods::load(&vfs, &mut registry, &mod_config, progress)?);
        progress.stage(35, lang::trf("assets.lib.loading_language", &[format_args!("{language}")]));
        let locales = i18n::prepare(paths, &vfs, &registry, &discovered_mods, language)?;
        progress.stage(39, lang::tr("assets.lib.terrain_palettes_materials"));
        let biomes = biomes::load(&vfs, &registry)?;
        let mut materials = MaterialRegistry::load(&vfs, &registry)?;
        progress.stage(43, lang::tr("assets.lib.items_resources_recipes"));
        let mut resources_raw = vanilla::items::build_unified_resources(&vfs, &registry, &mut materials, item_order)?;
        resources_raw.native = native;
        resources_raw.biomes = biomes;
        resources_raw.map_options = map_options::load(&vfs, &registry)?;
        resources_raw.orbit = orbital::load(&vfs, &registry)?;
        for path in registry.summaries().iter().filter_map(|m| m.embark_editor.as_deref()) {
            let rules: defs::EmbarkEditor = registry.definition(&vfs, path)?;
            if !(1..=8).contains(&rules.max_traits) || rules.max_items == 0 {
                return Err(crate::error::AssetError::Definition(format!("{path} 的特性上限须为 1 到 8，物资上限须大于 0")));
            }
            resources_raw.embark_editor = Some(rules);
        }
        resources_raw.modifiers = modifiers::load(&vfs, &registry, &resources_raw)?;
        if let Some(storage) = &resources_raw.modifiers.storage {
            storage.apply(&mut resources_raw.items)?;
        }
        resources_raw.creatures = registry.definition(&vfs, "sh_core:creature_combat")?;
        for biome in &resources_raw.biomes {
            if let Some(cave) = &biome.cavern {
                for guard in &cave.guardians {
                    if !resources_raw.creatures.spawns.contains_key(&guard.entity) || !(1.0..=64.0).contains(&guard.leash) {
                        return Err(crate::error::AssetError::Definition(lang::trf("assets.biomes.cavern_invalid",
                            &[format_args!("{}", biome.id), format_args!("{}", guard.entity)])));
                    }
                }
            }
        }
        if resources_raw.creatures.spawn_chance.is_some_and(|m| m.iter().any(|v| !v.is_finite() || *v < 0.0)) {
            return Err(crate::error::AssetError::Definition(lang::tr("assets.lib.probability_encounter_must_limited_negative").into()));
        }
        resources_raw.fuels = fuel::load(&vfs, &registry, &resources_raw, &materials)?;
        resources_raw.fuel_filters = fuel::load_filters(&vfs, &registry, &resources_raw, &mut materials)?;
        resources_raw.active_mods = mod_config.versions(&discovered_mods);
        progress.stage(51, lang::tr("assets.lib.story_events_building_templates"));
        resources_raw.settlement_events = settlement_events::load(&vfs, &registry)?;
        for node in &resources_raw.settlement_events {
            if let settlement_events::EventAction::Native { handler } = &node.action
                && !resources_raw.native.hooks(native::Point::Story).iter().any(|h| h.def.id == *handler) {
                return Err(error::AssetError::InvalidEvent(lang::trf("assets.lib.lack_feature_processor", &[format_args!("{}", node.id), format_args!("{handler}")])));
            }
        }
        let building_monitor = registry.definition(&vfs, "sh_core:building_monitor")?;
        progress.stage(58, lang::tr("assets.lib.crops_loot_event_rules"));
        let constants = vanilla::constants::VanillaConstants::load(&vfs, &registry, &resources_raw)?;
        materials.describe_herbs(&mut resources_raw.items, &constants);
        let treasure = vanilla::treasure::TreasureRules::load(&vfs, &registry, &resources_raw)?;
        let reader = vanilla::treasure::TableReader {
            vfs: &vfs, registry: &registry, resources: &resources_raw, currency: &treasure.currency,
        };
        let crops = Arc::new(CropCatalog::load(&reader, &constants)?);
        resources_raw.water = water::load(&vfs, &registry, &resources_raw, &crops)?;
        resources_raw.fixtures = fixtures::load(&vfs, &registry, &resources_raw)?;
        resources_raw.activities = activities::load(&vfs, &registry, &resources_raw)?;
        resources_raw.titles = titles::load(&vfs, &registry)?;
        for uri in resources_raw.activities.piles.keys() {
            let id = resources_raw.find(uri).expect_text("assets.lib.resource_stack_verified");
            resources_raw.items[id.0 as usize].tracked_object = true;
        }
        resources_raw.event_rules = event_rules::load(&vfs, &registry, &resources_raw, &crops, &mut mod_issues);
        progress.stage(63, lang::tr("assets.lib.jobs_combat_world_rules"));
        let vanilla = Arc::new(VanillaData::load(&vfs, &registry, &resources_raw, &crops, materials, constants, treasure)?);
        if let Some(defs) = &crops.planters
            && !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.get(&defs.job).is_some_and(|j| j.is_crafter))
        {
            return Err(error::AssetError::Definition(lang::trf("assets.lib.planting_containers_requires_effective_manufactu", &[format_args!("{}", defs.job)])));
        }
        let biome_palettes = load_all_biome_palettes(&vfs, &registry, &resources_raw.biomes, &vanilla.landmarks.minerals)?;
        let brushes = BrushCatalog::load(&vfs, &registry, &vanilla.construction.rules)?;
        let mut building_templates = load_all_preset_templates(&vfs, &registry, &brushes, &resources_raw);
        progress.stage(70, lang::tr("assets.lib.tasks_components_skills_work_assignments"));
        resources_raw.mod_work = native::WorkPlan::compile(&resources_raw, &vanilla)?;
        vanilla::items::SiegeGizmoSpec::bind_reloads(&mut resources_raw)?;
        resources_raw.habitats = habitats::load(&vfs, &registry, &resources_raw, &vanilla)?;
        resources_raw.components = components::load(&vfs, &registry, &resources_raw, &vanilla, &crops)?;
        resources_raw.needs = needs::load(&vfs, &registry, &resources_raw)?;
        resources_raw.abilities = abilities::Catalog::load(&vfs, &registry, &resources_raw, &vanilla)?;
        vanilla::items::SiegeGizmoSpec::bind_statuses(&mut resources_raw)?;
        resources_raw.mod_schedule = native::automation::Schedule::compile(&resources_raw)?;
        resources_raw.mechanical = mechanical::load(&vfs, &registry, &resources_raw)?;
        resources_raw.modifiers.affixes.bind(&mut resources_raw.items, &vanilla.materials)?;
        for uri in resources_raw.modifiers.decorations.keys() {
            let id = resources_raw.find(uri).unwrap();
            resources_raw.items[id.0 as usize].tracked_object = true;
        }
        for job in resources_raw.modifiers.growth.keys() {
            if !vanilla.jobs.by_kingdom.iter().any(|tree| tree.contains_key(job)) {
                return Err(error::AssetError::Definition(format!("成长规则引用了未登记的职业 {job}")));
            }
        }
        //在加载时把组件匹配编译为标记，制作和落地时只读取对应的物品定义。
        for d in resources_raw.components.values().filter(|d| d.entity == components::Kind::Object) {
            if d.subject.is_empty() {
                for item in &mut resources_raw.items { item.tracked_object = true; }
                break;
            }
            let id = resources_raw.find(&d.subject).expect_text("assets.lib.component_items_verified");
            resources_raw.items[id.0 as usize].tracked_object = true;
        }
        //整株移栽和播种都按落地后的植株占地，只有树苗和种子需要开放栽种入口。
        for (&id, &species) in &vanilla.landmarks.saplings {
            let plant = &vanilla.landmarks.flora[usize::from(species)];
            let spec = &mut resources_raw.items[id.0 as usize].meta.furniture;
            if let Some(s) = spec { s.bind_plant_collision(plant.collision); }
            if plant.node.transplant == Some(id) { continue; }
            let spec = spec.as_mut().expect_text("assets.lib.plantation_checked_placement_definition");
            spec.hide_placement_ui = false;
            spec.hide_move_ui = true;
            spec.hide_undeploy_ui = true;
        }
        vanilla::geomancy::compile_shapes(&mut resources_raw, &vanilla.landmarks)?;
        progress.stage(74, lang::tr("assets.lib.building_codes_physical_catalogues"));
        let catalog = EntityCatalog::from_resources(&resources_raw, &vanilla.tribute.aftermath.invasion.chime);
        let building = gameplay::BuildingRules::load(&vfs, &registry, &brushes, &catalog, &resources_raw)?;
        building_templates.push(building_template::starter_cabin(&brushes, &vfs, &registry, &building));
        modifiers::habitats::bind(&mut resources_raw, &vanilla)?;
        resources_raw.vanilla = Some(Arc::clone(&vanilla));
        resources_raw.encounters = encounters::load(&vfs, &registry, &resources_raw)?;
        settlement_events::validate(&resources_raw, &vfs)?;
        progress.stage(77, lang::tr("assets.lib.check_definitions_line_identification"));
        resources_raw.identities = defs::Identities::compile(&resources_raw)?;
        resources_raw.definition_stamp = registry.definition_stamp(&vfs, &resources_raw, &building, &brushes, &crops)?;
        let resources = Arc::new(resources_raw);
        log::info!(
            "{}", lang::trf("assets.lib.assets_modules_loaded_enabled_model", &[format_args!("{}", mod_config.active_order.len()),
                format_args!("{}", discovered_mods.len()),
                format_args!("{}", mod_issues.len())]));
        let db = Self {
            ui: ui::Catalog::load(&vfs, &registry, &resources.native)?,
            building,
            building_monitor,
            vfs,
            registry,
            discovered_mods,
            mod_config,
            mod_issues,
            biome_palettes,
            catalog,
            brushes,
            building_templates,
            resources,
            crops,
            vanilla,
        };
        Ok((db, locales))
    }

    pub fn palette(&self, biome: BiomeKind, season: Season) -> &BiomePalette {
        self.biome_palettes.get(biome, season)
    }

    pub fn mod_summaries(&self) -> &[ModSummary] {
        self.registry.summaries()
    }

    //界面、音效、字体和光标都先应用已启用模组的文件覆盖。
    pub fn read_media(&self, path: &str) -> Result<Vec<u8>> {
        self.vfs.read_bytes(self.registry.override_path(path.trim_start_matches('/')))
    }

    //按模组别名与文件覆盖加载体素模型。
    pub fn load_qb(&self, uri: &str) -> Result<QbModel> {
        let vfs_path = self.registry.resolve_uri(uri, "")?;
        let bytes = self.vfs.read_bytes(&vfs_path)?;
        parse_qb(&vfs_path, &bytes)
    }

    // 加载骨骼骨架
    pub fn load_rig(&self, uri: &str) -> Result<RigSkeleton> {
        load_rig(&self.vfs, &self.registry, uri)
    }

    // 加载骨骼关键帧动画
    pub fn load_animation(&self, name: &str, uri: &str) -> Result<RigAnimation> {
        load_animation(&self.vfs, &self.registry, name, uri)
    }

    //加载 Cubemitter 粒子 JSON 定义
    pub fn load_cubemitter(&self, uri: &str) -> Result<CubemitterDef> {
        load_cubemitter(&self.vfs, &self.registry, uri)
    }

    // 构建颜色映射表
    pub fn build_color_remap(
        &self,
        color_map_uri: &str,
        material_map_paths: &[&str],
    ) -> Result<ColorRemap> {
        ColorRemap::build(&self.vfs, &self.registry, color_map_uri, material_map_paths)
    }

    // 加载单个 color_map 的占位色表，供上层缓存复用
    pub fn load_color_map_entries(&self, color_map_uri: &str) -> Result<Vec<([u8; 3], String)>> {
        ColorRemap::load_color_map_entries(&self.vfs, &self.registry, color_map_uri)
    }

    // 加载单个 material_map 的材质色表，供上层缓存复用
    pub fn load_material_map_entries(&self, mat_path: &str) -> Result<Vec<(String, [u8; 3])>> {
        ColorRemap::load_material_map_entries(&self.vfs, &self.registry, mat_path)
    }
}
