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
pub mod titles;
pub mod habitats;
pub mod abilities;
pub mod gameplay;
pub mod i18n;
pub mod map_options;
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
    //客户端与独立服务端共用项目目录、外部主包以及模组配置。
    pub fn open(paths: &AssetPaths, language: &str) -> Result<Self> {
        let mut headless = |_: u8, _: &str| {};
        let mut progress = Progress::new(&mut headless);
        let (db, locales) = Self::load(paths, language, None, None, &mut progress)?;
        locales.commit();
        progress.stage(100, "服务端内容加载完成");
        Ok(db)
    }

    //先在独立目录内完成解析和绑定，调用者确认可切换后才提交词典。
    pub fn load(paths: &AssetPaths, language: &str, cfg: Option<&ModConfig>, base: Option<BasePack>,
        progress: &mut Progress) -> Result<(Self, i18n::LocaleUpdate)> {
        progress.stage(2, "读取模组配置");
        let saved;
        let cfg = match cfg {
            Some(draft) => draft,
            None => { saved = ModConfig::load(&paths.root)?; &saved }
        };
        progress.stage(3, "扫描本体与玩家模组");
        let base = match base { Some(base) => base, None => BasePack::open(paths)? };
        let discovered_mods = mod_manager::discover_extensions(paths, base.manifest)?;
        progress.stage(5, "检查依赖、冲突和加载顺序");
        let mut mod_config = reconcile_config(&discovered_mods, cfg);
        for id in &cfg.active_order {
            if !mod_config.active_order.iter().any(|m| m.eq_ignore_ascii_case(id)) {
                return Err(error::AssetError::Definition(format!("找不到已启用的模组 {id}，请检查模组目录或重新选择模组。")));
            }
        }
        let (order, issues) = mod_manager::auto_sort_active_order(&discovered_mods, &mod_config.active_order);
        if !issues.is_empty() { return Err(error::AssetError::Definition(issues.join("，"))); }
        mod_config.active_order = order;
        let mut mod_issues = validate_load_order(&discovered_mods, &mod_config.active_order);
        for issue in &mod_issues {
            match issue.severity {
                crate::mod_manager::ModIssueSeverity::Error => log::error!("{}", issue.message),
                crate::mod_manager::ModIssueSeverity::Warning => log::warn!("{}", issue.message),
            }
        }
        if let Some(issue) = mod_issues.iter().find(|i| i.severity == crate::mod_manager::ModIssueSeverity::Error) {
            return Err(error::AssetError::Definition(issue.message.clone()));
        }
        progress.stage(7, "核对源码补丁与构建标识");
        native::source::check_build(&discovered_mods, &mod_config, &mut mod_issues)?;
        let vfs = Arc::new(ModVfs::open_ordered(paths, &discovered_mods, &mod_config.active_order, base.pack, progress)?);
        let mut registry = ModRegistry::build(&vfs, progress)?;
        let native = Arc::new(native::NativeMods::load(&vfs, &mut registry, &mod_config, progress)?);
        progress.stage(35, format!("加载语言 · {language}"));
        let locales = i18n::prepare(paths, &vfs, &registry, language)?;
        progress.stage(39, "地形配色与材质");
        let biomes = biomes::load(&vfs, &registry)?;
        let mut materials = MaterialRegistry::load(&vfs, &registry);
        progress.stage(43, "物品、资源与配方");
        let mut resources_raw = ResourceCatalog::load_with_materials(&vfs, &registry, &mut materials)?;
        resources_raw.native = native;
        resources_raw.biomes = biomes;
        resources_raw.map_options = map_options::load(&vfs, &registry)?;
        resources_raw.creatures = registry.definition(&vfs, "sh_core:creature_combat")?;
        if resources_raw.creatures.spawn_chance.is_some_and(|m| m.iter().any(|v| !v.is_finite() || *v < 0.0)) {
            return Err(crate::error::AssetError::Definition("遭遇概率倍率必须为有限的非负数".into()));
        }
        resources_raw.fuels = fuel::load(&vfs, &registry, &resources_raw, &materials)?;
        resources_raw.active_mods = mod_config.versions(&discovered_mods);
        progress.stage(51, "剧情事件与建筑模板");
        resources_raw.settlement_events = settlement_events::load(&vfs, &registry)?;
        for node in &resources_raw.settlement_events {
            if let settlement_events::EventAction::Native { handler } = &node.action
                && !resources_raw.native.hooks(native::Point::Story).iter().any(|h| h.def.id == *handler) {
                return Err(error::AssetError::InvalidEvent(format!("{} 缺少剧情处理器 {handler}", node.id)));
            }
        }
        let building_monitor = registry.definition(&vfs, "sh_core:building_monitor")?;
        progress.stage(58, "作物、掉落与事件规则");
        let constants = vanilla::constants::VanillaConstants::load(&vfs, &registry, &resources_raw)?;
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
            let id = resources_raw.find(uri).expect("资源堆已校验");
            resources_raw.items[id.0 as usize].tracked_object = true;
        }
        resources_raw.event_rules = event_rules::load(&vfs, &registry, &resources_raw, &crops, &mut mod_issues);
        progress.stage(63, "职业、战斗与世界规则");
        let vanilla = Arc::new(VanillaData::load(&vfs, &registry, &resources_raw, &crops, materials, constants, treasure)?);
        if let Some(defs) = &crops.planters
            && !vanilla.jobs.by_kingdom.iter().any(|jobs| jobs.get(&defs.job).is_some_and(|j| j.is_crafter))
        {
            return Err(error::AssetError::Definition(format!("栽培容器需要有效的制作职业 {}", defs.job)));
        }
        let biome_palettes = load_all_biome_palettes(&vfs, &registry, &resources_raw.biomes, &vanilla.landmarks.minerals)?;
        let brushes = BrushCatalog::load(&vfs, &registry, &vanilla.construction.rules)?;
        let mut building_templates = load_all_preset_templates(&vfs, &registry, &brushes);
        progress.stage(70, "工作、组件、技能与派工");
        resources_raw.mod_work = native::WorkPlan::compile(&resources_raw, &vanilla)?;
        vanilla::items::SiegeGizmoSpec::bind_reloads(&mut resources_raw)?;
        resources_raw.habitats = habitats::load(&vfs, &registry, &resources_raw, &vanilla)?;
        resources_raw.components = components::load(&vfs, &registry, &resources_raw, &vanilla, &crops)?;
        resources_raw.needs = needs::load(&vfs, &registry, &resources_raw)?;
        resources_raw.abilities = abilities::Catalog::load(&vfs, &registry, &resources_raw, &vanilla)?;
        vanilla::items::SiegeGizmoSpec::bind_statuses(&mut resources_raw)?;
        resources_raw.mod_schedule = native::automation::Schedule::compile(&resources_raw)?;
        resources_raw.mechanical = mechanical::load(&vfs, &registry, &resources_raw)?;
        //在加载时把组件匹配编译为标记，制作和落地时只读取对应的物品定义。
        for d in resources_raw.components.values().filter(|d| d.entity == components::Kind::Object) {
            if d.subject.is_empty() {
                for item in &mut resources_raw.items { item.tracked_object = true; }
                break;
            }
            let id = resources_raw.find(&d.subject).expect("组件物品已校验");
            resources_raw.items[id.0 as usize].tracked_object = true;
        }
        //已编译生长链的树苗和种子在库存中开放栽种入口。
        for (&id, &species) in &vanilla.landmarks.saplings {
            if vanilla.landmarks.flora[usize::from(species)].node.transplant == Some(id) { continue; }
            let spec = resources_raw.items[id.0 as usize].meta.furniture.as_mut().expect("植株已检查过放置定义");
            spec.hide_placement_ui = false;
            spec.hide_move_ui = true;
            spec.hide_undeploy_ui = true;
        }
        vanilla::geomancy::compile_shapes(&mut resources_raw, &vanilla.landmarks)?;
        progress.stage(74, "建筑规则与实体目录");
        let catalog = EntityCatalog::from_resources(&resources_raw);
        let building = gameplay::BuildingRules::load(&vfs, &registry, &brushes, &catalog, &resources_raw)?;
        building_templates.push(building_template::starter_cabin(&brushes, &vfs, &registry, &building));
        resources_raw.vanilla = Some(Arc::clone(&vanilla));
        resources_raw.encounters = encounters::load(&vfs, &registry, &resources_raw)?;
        settlement_events::validate(&resources_raw, &vfs)?;
        progress.stage(77, "核对定义与联机标识");
        resources_raw.definition_stamp = registry.definition_stamp(&vfs, &resources_raw, &building, &brushes, &crops)?;
        let resources = Arc::new(resources_raw);
        log::info!(
            "资产与模组加载完成：已启用 {}/{} 个模组（诊断问题 {} 项）",
            mod_config.active_order.len(),
            discovered_mods.len(),
            mod_issues.len()
        );
        let db = Self {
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
