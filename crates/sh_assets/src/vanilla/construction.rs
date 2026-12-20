use crate::i18n::{self as lang, ExpectText as _};
use crate::building_template::BuildMaterial;
use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;
use serde_json::Value;
use super::{MaterialRegistry, VanillaConstants};

mod completion;
pub use completion::{CelebrationAction, CompletionRules};

pub const WORK_EFFECT: &str = "stonehearth/data/rigs/entities/humans/effects/work.json";
pub const MINE_EFFECT: &str = "stonehearth/data/rigs/entities/humans/effects/mine.json";

//核心包给出施工参数和实际分区实体，摆放权限沿用各实体合并后的定义。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct ConstructionSettings {
    voxels_per_worker: usize,
    reserve_stand_at: usize,
    masonry_reach: HammerReach,
    ladder_rungs_per_cycle: std::num::NonZeroUsize,
    miners_per_zone: std::num::NonZeroUsize,
    mine_continue_distance: u8,
    template_slide_checks: u8,
    stockpile: String,
    field: String,
    pasture: String,
    trapping_grounds: String,
}

//砌筑的水平半径、向上高度和能否隔一格已建结构挥锤。
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct HammerReach {
    pub radius: i32,
    pub up: i32,
    pub through_one_block: bool,
}

//工地划分许可时使用当前可施工范围，体积较小时允许共用站位。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct WorkPermits {
    pub voxels_per_worker: usize,
    pub reserve_stand_at: usize,
}

//建筑避开分区，独立物品按分区类型判断能否摆放。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct PlacementRules {
    pub template_slide_checks: u8,
    pub stockpile_max_side: u8,
    pub stockpile_allows_items: bool,
    pub field_allows_items: bool,
    pub pasture_allows_items: bool,
    pub trapping_allows_items: bool,
}

//城镇等级决定一轮施工的高度和格数，锤击时间取自人物动作。
#[derive(Clone, Debug, serde::Serialize)]
pub struct ConstructionRules {
    pub permits: WorkPermits,
    pub masonry_reach: HammerReach,
    pub ladder_rungs_per_cycle: usize,
    pub miners_per_zone: usize,
    pub mine_continue_distance: u8,
    pub mine_speed: f32,
    pub mine_duration: f32,
    pub mine_reach_up: i32,
    pub mine_reach_down: i32,
    pub mine_cell_width: i32,
    pub mine_cell_height: i32,
    pub mine_max_length: i32,
    pub placement: PlacementRules,
    pub completion: CompletionRules,
    pub rate: [usize; 3],
    pub height: [i32; 3],
    pub distance: i32,
    pub speed: f32,
    pub duration: f32,
    pub hammer_cues: Vec<f32>,
}

//挥锤和挥镐分别读取动作轨道，客户端与服务端都按一轮动画的时长结算。
fn work_timing(vfs: &ModVfs, registry: &ModRegistry, effect: &Value, source: &str) -> Result<(f32, f32)> {
    let animation = &effect["tracks"]["animation"];
    let speed = animation["speed"].as_f64().unwrap_or(1.0) as f32;
    let file = animation["animation"].as_str()
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_animated_file", &[format_args!("{source}")])))?;
    let path = format!("stonehearth/data/rigs/entities/humans/animations/male/{file}");
    let duration = crate::rig::load_animation(vfs, registry, file, &path)?.duration_sec() / speed;
    if !duration.is_finite() || duration <= 0.0 {
        return Err(AssetError::Definition(lang::trf("assets.vanilla.invalid_length_speed_action", &[format_args!("{source}")])));
    }
    Ok((speed, duration))
}

impl ConstructionRules {
    //两端在加载时编译同一份施工参数，模拟循环只查定长表。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let settings: ConstructionSettings = registry.definition(vfs, "sh_core:construction")?;
        let masonry_reach = settings.masonry_reach;
        if !(1..=3).contains(&masonry_reach.radius) || !(1..=4).contains(&masonry_reach.up) {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_construction_construction_radius").into()));
        }
        let permits = WorkPermits {
            voxels_per_worker: settings.voxels_per_worker, reserve_stand_at: settings.reserve_stand_at,
        };
        if permits.voxels_per_worker == 0 || permits.reserve_stand_at == 0 || settings.template_slide_checks == 0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.sh_core_construction_number_construction").into()));
        }
        let allows_items = |uri: &str| -> Result<bool> {
            let zone = registry.load_merged_json(vfs, uri)?;
            zone["entity_data"]["stonehearth:designation"]["allow_placed_items"].as_bool()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.definition_partition_requires_boolean_value", &[format_args!("{uri}")])))
        };
        let placement = PlacementRules {
            template_slide_checks: settings.template_slide_checks,
            stockpile_max_side: constants["inventory"]["STOCKPILE_MAX_SIDE"].as_u64()
                .and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0)
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.maximum_length_stack_must_integer").into()))?,
            stockpile_allows_items: allows_items(&settings.stockpile)?,
            field_allows_items: allows_items(&settings.field)?,
            pasture_allows_items: allows_items(&settings.pasture)?,
            trapping_allows_items: allows_items(&settings.trapping_grounds)?,
        };
        let tiers = |name: &str| -> Result<[i32; 3]> {
            let values = &constants["building"][name];
            let tier = |key: &str| values[key].as_u64().and_then(|v| i32::try_from(v).ok())
                .filter(|&n| n > 0)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.building_positive", &[format_args!("{name}"), format_args!("{key}")])));
            Ok([tier("TIER_1")?, tier("TIER_2")?, tier("TIER_3")?])
        };
        let distance = constants["construction"]["MAX_DEFAULT_MULTI_BLOCK_DISTANCE"].as_u64()
            .and_then(|v| i32::try_from(v).ok()).filter(|&n| n > 0 && n.checked_mul(n).is_some())
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.construction_distance_must_secure_squared").into()))?;
        let effect = registry.load_merged_json(vfs, WORK_EFFECT)?;
        let (speed, duration) = work_timing(vfs, registry, &effect, WORK_EFFECT)?;
        let mine = registry.load_merged_json(vfs, MINE_EFFECT)?;
        let (mine_speed, mine_duration) = work_timing(vfs, registry, &mine, MINE_EFFECT)?;
        let mining = |key: &str, min: i32| constants["mining"][key].as_u64().and_then(|v| u16::try_from(v).ok())
            .map(i32::from).filter(|&n| n >= min)
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.mining_must_integer", &[format_args!("{key}"), format_args!("{min}")])));
        let mine_cell_width = mining("XZ_CELL_SIZE", 1)?;
        //同一时间的声音和扬尘只需一次通知。模组错开两条轨道时按各自的时点触发。
        let tracks = effect["tracks"].as_object()
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_action_track", &[format_args!("{WORK_EFFECT}")])))?;
        let mut hammer_cues = Vec::new();
        for (name, track) in tracks {
            if track["type"] != "sound_effect" && !track["cubemitter"].is_string() { continue; }
            let start = crate::rig::effect_start_seconds(track);
            if track.get("start_time").is_some_and(|t| !t.is_number()) || !start.is_finite() || start < 0.0 {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.s_start_time_must_non", &[format_args!("{WORK_EFFECT}"), format_args!("{name}")])));
            }
            if start <= duration { hammer_cues.push(start); }
        }
        hammer_cues.sort_by(f32::total_cmp);
        hammer_cues.dedup();
        let completion = CompletionRules::load(vfs, registry)?;
        Ok(Self { permits, masonry_reach, placement, completion, mine_speed, mine_duration, ladder_rungs_per_cycle: settings.ladder_rungs_per_cycle.get(),
            mine_reach_up: mining("MAX_REACH_UP", 0)?, mine_reach_down: mining("MAX_REACH_DOWN", 0)?,
            mine_cell_width, mine_cell_height: mining("Y_CELL_SIZE", 4)?,
            mine_max_length: mining("MAX_LENGTH", mine_cell_width)?,
            miners_per_zone: settings.miners_per_zone.get(), mine_continue_distance: settings.mine_continue_distance,
            rate: tiers("build_rate")?.map(|v| v as usize),
            height: tiers("build_height")?, distance, speed, duration, hammer_cues })
    }
}

//同一建材的名称、图标和声音只供本地展示，标签和可替代实物参与联机校验。
#[derive(Clone, Debug, serde::Serialize)]
pub struct BuildingResource {
    pub tag: String,
    pub id: ResourceId,
    pub candidates: Vec<ResourceId>,
    pub stacks: u32,
    pub auto_job: Option<String>,
    #[serde(skip)]
    pub name: String,
    #[serde(skip)]
    pub icon: String,
    #[serde(skip)]
    pub builder_icon: String,
    #[serde(skip)]
    pub builder_icon_hover: String,
    #[serde(skip)]
    pub sound: Option<String>,
}

//按物品建立反查索引，派工、领料和余料清点共用同一份匹配结果。
#[derive(Clone, Debug)]
pub struct BuildingMaterials {
    pub rules: Vec<BuildingResource>,
    by_item: Vec<Vec<BuildMaterial>>,
}

impl BuildingMaterials {
    //构建图标声明区分普通堆叠和建材。基础四项固定，扩展顺序不依赖散列表。
    pub(crate) fn load(constants: &VanillaConstants, resources: &ResourceCatalog,
                       materials: &MaterialRegistry) -> Result<Self> {
        let mut tags = BuildMaterial::TAGS.to_vec();
        tags.extend(constants.stack_rules.values()
            .filter(|r| (r.builder_icon.is_some() || r.builder_icon_hover.is_some())
                && !BuildMaterial::TAGS.contains(&r.tag.as_str()))
            .map(|r| r.tag.as_str()));
        tags[BuildMaterial::CORE.len()..].sort_unstable();
        if tags.len() - BuildMaterial::CORE.len() > usize::from(u16::MAX) + 1 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.extension_building_materials_numbering_beyond").into()));
        }
        let mut by_item = vec![Vec::new(); resources.len()];
        let mut rules = Vec::with_capacity(tags.len());
        for (slot, tag) in tags.into_iter().enumerate() {
            let mat = BuildMaterial::at(slot);
            let rule = constants.stack_rules.get(tag)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_definition_building_materials", &[format_args!("{tag}")])))?;
            if rule.stacks - 1 > u32::from(u16::MAX) {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.t_go_beyond", &[format_args!("{tag}")])));
            }
            let id = resources.find(&rule.default_resource_uri).ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.default_resources_cited_unregistered", &[format_args!("{tag}"), format_args!("{}", rule.default_resource_uri)])))?;
            let (mask, extra) = materials.query_mask(tag)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.build_tags_contains_unregistered_materials", &[format_args!("{tag}")])))?;
            let candidates = resources.ids().filter(|&kind| {
                let meta = &resources.get(kind).meta;
                let accepts = kind == id || meta.material_mask.contains_all(mask)
                    && extra.iter().all(|key| meta.extra_tags.contains(key));
                if accepts { by_item[kind.0 as usize].push(mat); }
                accepts
            }).collect();
            let name = rule.name.clone().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_name", &[format_args!("{tag}")])))?;
            let icon = rule.icon.clone().ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_icon", &[format_args!("{tag}")])))?;
            let builder_icon = rule.builder_icon.clone().ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.missing_bilder_icon", &[format_args!("{tag}")])))?;
            let builder_icon_hover = rule.builder_icon_hover.clone().ok_or_else(||
                AssetError::Definition(lang::trf("assets.vanilla.missing_bilder_icon_hover", &[format_args!("{tag}")])))?;
            rules.push(BuildingResource { tag: tag.to_owned(), id, candidates, stacks: rule.stacks,
                auto_job: rule.auto_queue_crafter_job.clone(), name, icon, builder_icon, builder_icon_hover,
                sound: rule.builder_sound_uri.clone() });
        }
        Ok(Self { rules, by_item })
    }
}

impl ResourceCatalog {
    //施工工位、动作和城镇等级共用已编译的规则。
    pub fn construction_rules(&self) -> &ConstructionRules {
        &self.vanilla.as_ref().expect_text("assets.vanilla.construction_rules_have_yet_compiled").constants.construction
    }

    //建筑模拟和界面只在资源编译完成后读取建材。
    fn building_table(&self) -> &BuildingMaterials {
        &self.vanilla.as_ref().expect_text("assets.vanilla.construction_resources_yet_compiled").construction
    }

    //只遍历生效的建材，允许调用方同时提交施工和补货指令。
    pub fn building_materials(&self) -> impl ExactSizeIterator<Item = BuildMaterial> + Clone + use<> {
        (0..self.building_table().rules.len()).map(BuildMaterial::at)
    }

    //物品所属的全部建材，含复合标签和默认物品。
    pub fn materials_for_item(&self, kind: ResourceId) -> &[BuildMaterial] {
        &self.building_table().by_item[kind.0 as usize]
    }

    //按已编译的编号读取建材规则。
    pub fn building_resource(&self, mat: BuildMaterial) -> &BuildingResource {
        &self.building_table().rules[mat.slot()]
    }

    //每种原料独立向上取整，不足整件的部分作为余料保留。
    pub fn building_costs(&self, voxels: &[u32]) -> Vec<u32> {
        self.building_costs_after(voxels, &[])
    }

    //模板只保存用到的槽位。库存余料按格抵扣，最后再换算为整件。
    pub fn building_costs_after(&self, voxels: &[u32], fragments: &[u32]) -> Vec<u32> {
        self.building_table().rules.iter().enumerate().map(|(i, rule)| {
            let cells = voxels.get(i).copied().unwrap_or(0);
            cells.saturating_sub(fragments.get(i).copied().unwrap_or(0)).div_ceil(rule.stacks)
        }).collect()
    }
}
