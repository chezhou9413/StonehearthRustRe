use crate::i18n as lang;
use crate::building_template::{BrushCatalog, BuildMaterial, BuildVoxelKind};
use crate::catalog::EntityCatalog;
use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde::Deserialize;

mod careers;
pub use careers::CareerRules;
mod herding;
pub use herding::{AnimalCareRules, CareHealing, HerdingRules, ShepherdEffects};

//采集和农夫优先清障各自的派工距离，内层循环直接比较距离平方。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct HarvestRules {
    harvest_radius: u16,
    clearing_radius: u16,
    pub demand_limit: u8,
    pub wild_growth: WildGrowth,
}

//按物品分类选取本地物种，限定每座城镇周边的野生植株数量。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct WildGrowth {
    pub category: String,
    pub radii: [u8; 2],
    pub daily: u8,
    pub limit: u8,
}

impl HarvestRules {
    //读取本城采集规则，缺口优先级与派工距离均需为正。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: Self = registry.definition(vfs, "sh_core:harvesting")?;
        if cfg.harvest_radius == 0 || cfg.clearing_radius == 0 || cfg.demand_limit == 0 {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_harvesting_collection_radius").into()));
        }
        let rule = &cfg.wild_growth;
        let [inner, outer] = rule.radii;
        if rule.category.is_empty() || inner >= outer || u16::from(outer) > cfg.harvest_radius
            || rule.daily == 0 || rule.daily > rule.limit {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.invalid_wild_growth").into()));
        }
        Ok(cfg)
    }

    //施工提示和实际采集任务使用相同的范围。
    pub fn radius_squared(&self, clearing: bool) -> f32 {
        let radius = f32::from(if clearing { self.clearing_radius } else { self.harvest_radius });
        radius * radius
    }
}

//未提供专用田型的作物目录按用途筛选。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct CropGroup {
    pub name: String,
    pub crops: Vec<String>,
}

//耕种动作按三十帧动画计时，派工和界面使用同一套抢收期限。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FarmingRules {
    hoe_frames: u16,
    harvest_frames: u16,
    pub urgent_rot_hours: f32,
    pub winter_requires_shelter: bool,
    pub crop_groups: Vec<CropGroup>,
    pub row_steps: u8,
    pub bonus_increment: u16,
    pub drop_radius: u8,
}

impl FarmingRules {
    //在加载内容包时检查动作时长和派工参数。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: Self = registry.definition(vfs, "sh_core:farming")?;
        if cfg.hoe_frames == 0 || cfg.harvest_frames == 0 || cfg.row_steps == 0
            || cfg.bonus_increment == 0 || !cfg.urgent_rot_hours.is_finite() || cfg.urgent_rot_hours < 0.0
        {
            return Err(AssetError::Definition(
                lang::tr("assets.gameplay.sh_core_farming_action_frames").into()));
        }
        Ok(cfg)
    }

    //翻土和播种共用挥锄时长。
    pub fn duration(&self, harvest: bool) -> f32 {
        f32::from(if harvest { self.harvest_frames } else { self.hoe_frames }) / 30.0
    }
}

//落旗时的居民站位、随行物资和后续赠礼共用旗帜坐标。
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct EmbarkRules {
    pub citizen_offsets: Vec<[i32; 2]>,
    pub citizen_radius: [i32; 2],
    pub pack_radius: [i32; 2],
    pub gift_radius: [i32; 2],
    pub starting_resource_count: usize,
    pub tutorial_log_target: u8,
    pub tutorial_workbench: String,
}

impl EmbarkRules {
    //引导、配方和摆放共用资源目录中的正式标识，放置搜索使用正方形的格数和回绕下标。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, resources: &ResourceCatalog) -> Result<(Self, ResourceId)> {
        let mut cfg: Self = registry.definition(vfs, "sh_core:embark")?;
        if cfg.tutorial_log_target == 0 {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_embark_tutorial_log").into()));
        }
        let Some(bench) = resources.find(&cfg.tutorial_workbench) else {
            return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_embark_guide_desk", &[format_args!("{}", cfg.tutorial_workbench)])));
        };
        cfg.tutorial_workbench.clone_from(&resources.get(bench).uri);
        for (name, [near, far]) in [("citizen_radius", cfg.citizen_radius),
            ("pack_radius", cfg.pack_radius), ("gift_radius", cfg.gift_radius)] {
            let width = 2 * i64::from(far) + 1;
            if near < 0 || far < near || far == 0 || width > i64::from(i32::MAX) / width / 2 {
                return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_embark_s_valid", &[format_args!("{name}")])));
            }
        }
        if cfg.citizen_offsets.iter().flatten().any(|v| v.unsigned_abs() > cfg.citizen_radius[1] as u32) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_embark_population_above").into()));
        }
        Ok((cfg, bench))
    }
}

//工地警示的现实等待时间与资源引用由本体包提供，不影响派工顺序。
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingMonitor {
    pub blocked_seconds: std::num::NonZeroU32,
    pub material_effect: String,
    pub blocked_effect: String,
}

//牧场领取、照料和宠物日常活动的参数。
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct AnimalWorkRules {
    pub pickup_seconds: f32,
    action_frames: u16,
    pub feed_gather_below: f32,
    pub pet_energy_limit: f32,
    pub pet_meal_seconds: f32,
    pub pet_search_minutes: f32,
    pub pet_speed: f32,
}

impl AnimalWorkRules {
    //读取动作参数，避免时长为零时提前交接或重复派工。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let cfg: Self = registry.definition(vfs, "sh_core:animal_work")?;
        if cfg.action_frames == 0 || !cfg.pickup_seconds.is_finite() || cfg.pickup_seconds <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_animal_work_action").into()));
        }
        for (key, value) in [
            ("feed_gather_below", cfg.feed_gather_below),
            ("pet_energy_limit", cfg.pet_energy_limit),
            ("pet_meal_seconds", cfg.pet_meal_seconds),
            ("pet_search_minutes", cfg.pet_search_minutes),
            ("pet_speed", cfg.pet_speed),
        ] {
            if !value.is_finite() || value <= 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_animal_work_s", &[format_args!("{key}")])));
            }
        }
        Ok(cfg)
    }

    //吹哨和观察播放完整动作，投料与剪毛另按各骨架的响应帧交接。
    pub fn action_seconds(&self) -> f32 {
        f32::from(self.action_frames) / 30.0
    }
}

//同一套重量用于派工、交接和背包显示，每件实物至少占一个重量单位。
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct PackWeights {
    pub capacity_per_slot: std::num::NonZeroU8,
    pub wood: std::num::NonZeroU8,
    pub stone: std::num::NonZeroU8,
    pub food: std::num::NonZeroU8,
    pub fiber: std::num::NonZeroU8,
    pub furniture: std::num::NonZeroU8,
    pub other: std::num::NonZeroU8,
}

//搬运权重只在加载时归一化。派工时直接读取数值，不再查询脚本或 JSON。
#[derive(Clone, Copy, Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct HaulingRules {
    pub weights: PackWeights,
    pub pickup_radius: i32,
    pub auto_haul_radius: i32,
    pub next_pickup_steps: usize,
    pub undeploy_rating: f32,
    pub novel_bonus: f32,
    pub scarce_bonus: f32,
    pub loot_bonus: f32,
    pub item_weight: f32,
    pub worker_distance_weight: f32,
    pub storage_distance_weight: f32,
    pub extra_items_weight: f32,
    pub input_priority: [f32; 2],
    pub storage_priority: [f32; 2],
    //前三项为地面、中层、高处的拾取时长，后三项为对应的放下时长。
    #[serde(skip_deserializing)]
    pub beetle_transfer: [f32; 6],
}

impl HaulingRules {
    //库存稀缺、首次入库和认领标记分别加分。
    pub fn item_score(&self, stored: u32, novel: u32, plentiful: u32, loot: bool) -> f32 {
        let mut score = 0.0;
        if stored < plentiful {
            score += self.scarce_bonus;
        }
        if stored <= novel {
            score += self.novel_bonus;
        }
        if loot {
            score += self.loot_bonus;
        }
        score
    }

    //派工评分上界依赖收起优先级与累计加分均不超过一。
    fn validate_ratings(&self) -> bool {
        if !self.undeploy_rating.is_finite() || !(0.0..=1.0).contains(&self.undeploy_rating) {
            return false;
        }
        let bonuses = [self.scarce_bonus, self.novel_bonus, self.loot_bonus];
        if !bonuses.into_iter().all(|bonus| bonus.is_finite() && bonus >= 0.0) {
            return false;
        }
        let total = self.scarce_bonus + self.novel_bonus + self.loot_bonus;
        total.is_finite() && total <= 1.0
    }

    //候选上界剪枝依赖非负权重和递增的优先级区间。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Self> {
        let mut cfg: Self = registry.definition(vfs, "sh_core:hauling")?;
        if !cfg.validate_ratings() {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_hauling_sum_points").into()));
        }
        if [cfg.pickup_radius, cfg.auto_haul_radius].into_iter().any(|r| r <= 0 || r.checked_mul(r).is_none()) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_hauling_pickup_radius").into()));
        }
        for [low, high] in [cfg.input_priority, cfg.storage_priority] {
            if !(0.0 <= low && low <= high && high <= 1.0) {
                return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_hauling_priority_should").into()));
            }
        }
        let weights = [&mut cfg.item_weight, &mut cfg.worker_distance_weight, &mut cfg.storage_distance_weight,
            &mut cfg.extra_items_weight];
        let sum: f32 = weights.iter().map(|w| **w).sum();
        if !sum.is_finite() || sum <= 0.0 || weights.iter().any(|w| **w < 0.0) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_hauling_weight_must").into()));
        }
        for weight in weights { *weight /= sum; }
        for (slot, action) in cfg.beetle_transfer.iter_mut().zip([
            "carry_pickup", "carry_pickup_mid", "carry_pickup_high",
            "carry_putdown", "carry_putdown_mid", "carry_putdown_high",
        ]) {
            let path = format!("stonehearth/data/rigs/entities/critters/beetle/animations/{action}.json");
            *slot = crate::rig::load_animation(vfs, registry, action, &path)?.duration_sec();
            if *slot <= 0.0 { return Err(AssetError::Definition(lang::trf("assets.gameplay.plumbing_movement_time_must_right", &[format_args!("{action}")]))); }
        }
        Ok(cfg)
    }
}

//各王国的首选建材与门窗。快捷栏使用本地目录下标，跨包引用和联机校验使用标识。
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingStyle {
    pub material: BuildMaterial,
    pub wall: String,
    pub roof: String,
    pub door: String,
    pub window: String,
    #[serde(skip)]
    pub portal_indices: [usize; 2],
}

//目录索引与物品句柄按本机语言排序，加载时建立，联机时只比较分类定义。
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureGroup {
    pub category: String,
    pub label: String,
    #[serde(skip)]
    pub items: Vec<(usize, ResourceId)>,
}

//配件页签可通过补丁追加物品分类。
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureTab {
    pub title: String,
    pub groups: Vec<FixtureGroup>,
}

#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureTabs {
    pub doors: FixtureTab,
    pub windows: FixtureTab,
    pub furniture: FixtureTab,
    pub decoration: FixtureTab,
}

//入门小屋的尺寸单独定义，沿用开局王国的墙面、屋顶和主材。
#[derive(Debug, Default, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct StarterCabin {
    pub width: i32,
    pub depth: i32,
    pub wall_height: i32,
}

//建筑工具、预设模板和房主结算共用的建造规则。
#[derive(Debug, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct BuildingRules {
    #[serde(skip_deserializing)]
    pub starter_cabin: StarterCabin,
    pub ascendancy: BuildingStyle,
    pub rayyas_children: BuildingStyle,
    pub northern_alliance: BuildingStyle,
    pub wall_heights: [i32; 4],
    pub default_wall_height: i32,
    pub fixtures: FixtureTabs,
}

impl BuildingRules {
    //界面和草图在加载后共用已校验的门窗、画刷及高度。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, brushes: &BrushCatalog,
        catalog: &EntityCatalog, resources: &ResourceCatalog) -> Result<Self> {
        let mut rules: Self = registry.definition(vfs, "sh_core:building")?;
        rules.starter_cabin = registry.definition(vfs, "sh_core:starter_cabin")?;
        let plan = &rules.starter_cabin;
        if !(5..=24).contains(&plan.width) || !(4..=24).contains(&plan.depth) || !(4..=9).contains(&plan.wall_height) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_starter_cabin_width").into()));
        }
        if rules.wall_heights.iter().any(|h| !(2..=10).contains(h)) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_building_wall_should").into()));
        }
        if !rules.wall_heights.contains(&rules.default_wall_height) {
            return Err(AssetError::Definition(lang::tr("assets.gameplay.sh_core_building_default_wall").into()));
        }
        let tabs = &mut rules.fixtures;
        for tab in [&mut tabs.doors, &mut tabs.windows, &mut tabs.furniture, &mut tabs.decoration] {
            let mut categories = std::collections::HashSet::new();
            for group in &mut tab.groups {
                if group.category.is_empty() || !categories.insert(&group.category) {
                    return Err(AssetError::Definition(lang::trf("assets.gameplay.parts_pages_blank_duplicated_classification", &[format_args!("{}", tab.title), format_args!("{}", group.category)])));
                }
                for (index, entry) in catalog.entries.iter().enumerate() {
                    if let Some(id) = entry.resource_id && resources.get(id).meta.raw_category == group.category {
                        group.items.push((index, id));
                    }
                }
            }
        }
        for style in [&mut rules.ascendancy, &mut rules.rayyas_children, &mut rules.northern_alliance] {
            for (kind, name) in [(BuildVoxelKind::Wall, &style.wall), (BuildVoxelKind::Roof, &style.roof)] {
                if !brushes.materials().any(|m| brushes.palette(kind, m).iter().any(|b| b.uri == *name)) {
                    return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_building_cit_unloaded", &[format_args!("{name}")])));
                }
            }
            for kind in [BuildVoxelKind::Column, BuildVoxelKind::Floor, BuildVoxelKind::Block] {
                if brushes.palette(kind, style.material).is_empty() {
                    return Err(AssetError::Definition(lang::trf("assets.gameplay.sh_core_building_default_raw", &[format_args!("{:?}", style.material), format_args!("{kind:?}")])));
                }
            }
            //快捷入口与下方清单必须指向同一件可放置物品。
            for (slot, tab, uri) in [(0, &tabs.doors, &style.door), (1, &tabs.windows, &style.window)] {
                style.portal_indices[slot] = tab.groups.iter().flat_map(|group| &group.items)
                    .find_map(|&(index, _)| (catalog.entries[index].uri == *uri).then_some(index))
                    .ok_or_else(|| AssetError::Definition(lang::trf("assets.gameplay.sh_core_building_default_accessories", &[format_args!("{uri}"), format_args!("{}", tab.title)])))?;
            }
        }
        Ok(rules)
    }
}
