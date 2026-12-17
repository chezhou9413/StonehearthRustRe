use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use glam::{Mat4, Vec3};
use sh_assets::AssetDatabase;
use sh_assets::defs::{CropId, ResourceId};
use sh_assets::palette::Season;
use sh_assets::qb::QbMatrix;
use sh_assets::rig::{RigAnimation, RigSkeleton, normalize_bone_name};
use sh_sim::{
    APPEARANCE_PRESETS, AnimState, Citizen, CitizenAppearance, HarvestKind, HeldTool,
    HumanAppearanceSpec, KingdomKind, PropKind, TownBannerBuff,
};

use crate::citizen_models::{CitizenVisualKey, build_citizen_variant};
use crate::creature_models::{RiggedCreature, build_rigged_creature};
use crate::mesh::{MeshData, build_qb_matrix_mesh};
use crate::renderer::GpuMesh;

mod workshop;
mod tentacles;
mod fixture;
mod gizmo;
pub(crate) mod flight;
pub(crate) use fixture::preview_mesh;

//泥土模型的体素单位和避免与地形重面的微小抬升。
pub(crate) const FARM_SOIL_SCALE: f32 = 0.1;
pub(crate) const FARM_SOIL_LIFT: f32 = 0.002;

//各阶段共用同一个种植原点，使膨大的块根自然长入土中。
pub struct CropModel {
    stages: Vec<GpuMesh>,
    pub origin_y: f32,
}

impl CropModel {
    //按模拟阶段选择对应网格。
    pub fn stage(&self, stage: u8) -> &GpuMesh {
        &self.stages[(stage as usize).min(self.stages.len() - 1)]
    }
}

// 绑定到骨骼节点的共享 GPU 体素部件
pub struct RiggedPart {
    pub bone_name: String,
    pub mesh: GpuMesh,
}

// 居民骨骼族类（用于匹配原版独立骨架、动作目录、装备枢轴与渲染缩放）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum CitizenRigKind {
    HumanMale = 0,
    HumanFemale = 1,
    Rabbit = 2,
    Goblin = 3,
    Golem = 4,
    GolemBeetle = 5,
}

impl CitizenRigKind {
    pub const COUNT: usize = 6;

    //翻土和播种共用骨架效果，工具声和扬尘从同一个文件取轨道。
    pub(crate) const HOE_EFFECTS: [&'static str; 3] = [
        "stonehearth/data/rigs/entities/humans/effects/hoe.json",
        "stonehearth/data/rigs/entities/rabbit_biped/effects/hoe.json",
        "stonehearth/data/rigs/entities/monster/goblins/goblin/effects/hoe.json",
    ];

    //兽人使用人形骨架，采集魔像只收获，不能翻土或播种。
    pub(crate) fn hoe_index(race: sh_sim::CitizenRace) -> usize {
        match race {
            sh_sim::CitizenRace::Rabbit => 1,
            sh_sim::CitizenRace::Goblin => 2,
            sh_sim::CitizenRace::Human | sh_sim::CitizenRace::Orc => 0,
            sh_sim::CitizenRace::Construct => unreachable!("魔像没有耕作任务组"),
        }
    }

    //采集和挖矿共用双足骨架，搬运石虫使用六足骨架。
    #[inline]
    pub fn for_model(key: CitizenVisualKey) -> Self {
        match key.race {
            sh_sim::CitizenRace::Construct if key.variant == sh_assets::vanilla::items::GolemJob::Restock as u8 => Self::GolemBeetle,
            sh_sim::CitizenRace::Construct => Self::Golem,
            sh_sim::CitizenRace::Rabbit => Self::Rabbit,
            sh_sim::CitizenRace::Goblin => Self::Goblin,
            sh_sim::CitizenRace::Human | sh_sim::CitizenRace::Orc => {
                if key.is_female { Self::HumanFemale } else { Self::HumanMale }
            }
        }
    }

    #[inline]
    pub fn equip_head_mode(self) -> u8 {
        1 + (self as u8)
    }

    #[inline]
    pub fn equip_torso_mode(self) -> u8 {
        1 + Self::COUNT as u8 + (self as u8)
    }
}

// 单个外观模板预烘焙好的共享多部位 GPU 模型
pub struct CitizenTemplate {
    pub rig_kind: CitizenRigKind,
    pub render_scale: f32,
    pub parts: Vec<RiggedPart>,
}

//同一种资源的满株和空株分别合批。氏族赠送的植物不随本地群系替换。
pub const HARVEST_MODELS: [(HarvestKind, bool); 20] = [
    (HarvestKind::OakTree(0), false), (HarvestKind::OakTree(1), false), (HarvestKind::OakTree(2), false),
    (HarvestKind::BerryBush, false), (HarvestKind::BerryBush, true),
    (HarvestKind::Silkweed, false), (HarvestKind::Silkweed, true),
    (HarvestKind::Boulder(0), false), (HarvestKind::Boulder(1), false), (HarvestKind::Boulder(2), false),
    (HarvestKind::Sugarbell, false), (HarvestKind::Sugarbell, true),
    (HarvestKind::GiftBerry, false), (HarvestKind::GiftBerry, true),
    (HarvestKind::EvilRoot, false), (HarvestKind::Bramble(0), false),
    (HarvestKind::Bramble(1), false), (HarvestKind::Bramble(2), false),
    (HarvestKind::Bramble(3), false), (HarvestKind::Bramble(4), false),
];

//采集节点的普通渲染和选中高亮使用同一个模型索引。
pub fn harvest_bucket(kind: HarvestKind, depleted: bool) -> usize {
    match kind {
        HarvestKind::OakTree(i) => usize::from(i % 3),
        HarvestKind::BerryBush => 3 + usize::from(depleted),
        HarvestKind::Silkweed => 5 + usize::from(depleted),
        HarvestKind::Boulder(i) => 7 + usize::from(i % 3),
        HarvestKind::Sugarbell => 10 + usize::from(depleted),
        HarvestKind::GiftBerry => 12 + usize::from(depleted),
        HarvestKind::EvilRoot => 14,
        HarvestKind::Bramble(stage) => 15 + stage as usize,
        HarvestKind::Flora { species, .. } => HARVEST_MODELS.len() + usize::from(species) * 2 + usize::from(depleted),
    }
}

//全部原版体素模型与骨骼动画缓存
pub struct ModelCache {
    pub camp_standard: GpuMesh,
    //三大派系各自对应的基础营地旗帜与 3 种升级建城旗帜（[kingdom][0=营地旗,1=活力,2=力量,3=巧思]）。
    camp_banners: [[Option<GpuMesh>; 4]; 3],
    //原版 4 支战斗小队的 3D 战术旗帜模型（party_command_marker_1..4.qb）。
    party_banners: [Option<GpuMesh>; 4],
    pub firepit: GpuMesh,
    pub oak_trees: HashMap<(Season, u8), GpuMesh>,
    landscape_key: Option<(sh_assets::palette::BiomeKind, Season)>,
    pub(crate) harvest_models: Vec<(HarvestKind, bool)>,
    landscape_meshes: Vec<Option<String>>,
    pub berry_bush_full: GpuMesh,
    pub berry_bush_empty: GpuMesh,
    pub silkweed_full: GpuMesh,
    pub silkweed_empty: GpuMesh,
    pub boulders: [GpuMesh; 3],
    resource_meshes: Vec<Option<Option<Arc<GpuMesh>>>>,
    //营地账目可能记录配方键，首次见到时解析为共用的物品模型编号。
    reserve_models: HashMap<String, ResourceId>,
    //居中家具与保留原点的地面物品使用不同的顶点坐标，分别按解析后的路径复用。
    resource_paths: HashMap<String, Option<Arc<GpuMesh>>>,
    pub(crate) resource_revision: u64,
    pub fallback_resource_mesh: GpuMesh,
    pub farm_plantable_dirt: GpuMesh,
    pub farm_furrow_dirt: GpuMesh,
    pub crop_meshes: Vec<CropModel>,
    pub scaffold_body: GpuMesh,
    pub scaffold_top: GpuMesh,
    pub ladder_segment: GpuMesh,
    entity_meshes: HashMap<String, Option<Arc<GpuMesh>>>,
    pub(crate) flights: HashMap<sh_sim::ProjectileKind, flight::Visual>,
    pub(crate) gizmo_models: HashMap<ResourceId, gizmo::GizmoModel>,
    pub(crate) workshop_models: HashMap<String, workshop::WorkshopModel>,
    pub(crate) door_models: HashMap<String, fixture::DoorModel>,
    //按路径索引手持原点和各套骨架的头部、躯干枢轴。
    equipment_meshes: HashMap<String, [Option<Option<Arc<GpuMesh>>>; 16]>,
    pub rigged_creatures: HashMap<String, Option<RiggedCreature>>,
    tentacle_clips: HashMap<String, RigAnimation>,
    pub tool_meshes: [GpuMesh; HeldTool::COUNT],
    pub rigs: [RigSkeleton; CitizenRigKind::COUNT],
    anims: [HashMap<AnimState, (RigAnimation, bool)>; CitizenRigKind::COUNT],
    pub citizen_templates: Vec<CitizenTemplate>,
    traveler_templates: [Option<usize>; APPEARANCE_PRESETS.len()],
    pub citizen_variant_map: HashMap<CitizenVisualKey, usize>,
}

impl ModelCache {
    pub fn load(device: &wgpu::Device, assets: &AssetDatabase) -> Result<Self, String> {
        let camp_standard = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/gizmos/camp_standard/camp_standard.qb",
            "camp_standard",
        )?;
        let banner_paths: [[&str; 4]; 3] = [
            [
                "stonehearth/entities/gizmos/camp_standard/camp_standard.qb",
                "stonehearth/entities/gizmos/town_banner_nature/town_banner_nature.qb",
                "stonehearth/entities/gizmos/town_banner_might/town_banner_might.qb",
                "stonehearth/entities/gizmos/town_banner_guardian/town_banner_guardian.qb",
            ],
            [
                "rayyas_children/entities/gizmos/rc_camp_standard/rc_camp_standard.qb",
                "rayyas_children/entities/gizmos/rc_town_banner_nature/rc_town_banner_nature.qb",
                "rayyas_children/entities/gizmos/rc_town_banner_might/rc_town_banner_might.qb",
                "rayyas_children/entities/gizmos/rc_town_banner_guardian/rc_town_banner_guardian.qb",
            ],
            [
                "northern_alliance/entities/gizmos/na_camp_standard/na_camp_standard.qb",
                "northern_alliance/entities/gizmos/na_town_banner_nature/na_town_banner_nature.qb",
                "northern_alliance/entities/gizmos/na_town_banner_might/na_town_banner_might.qb",
                "northern_alliance/entities/gizmos/na_town_banner_guardian/na_town_banner_guardian.qb",
            ],
        ];
        let camp_banners: [[Option<GpuMesh>; 4]; 3] = std::array::from_fn(|ki| {
            std::array::from_fn(|bi| {
                load_static_qb_mesh(device, assets, banner_paths[ki][bi], &format!("banner_{ki}_{bi}")).ok()
            })
        });
        let party_banner_paths = [
            "stonehearth/entities/gizmos/party_command_marker/party_command_marker_1.qb",
            "stonehearth/entities/gizmos/party_command_marker/party_command_marker_2.qb",
            "stonehearth/entities/gizmos/party_command_marker/party_command_marker_3.qb",
            "stonehearth/entities/gizmos/party_command_marker/party_command_marker_4.qb",
        ];
        let party_banners: [Option<GpuMesh>; 4] = std::array::from_fn(|pi| {
            load_centered_qb_mesh(device, assets, party_banner_paths[pi], &format!("party_banner_{pi}")).ok()
        });
        let firepit = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/decoration/firepit/firepit.qb",
            "firepit",
        )?;

        let mut oak_trees = HashMap::new();
        for season in Season::ALL {
            for variant in 0..3u8 {
                let path = oak_tree_qb_path(season, variant);
                let mesh = load_static_qb_mesh(
                    device,
                    assets,
                    path,
                    &format!("oak_{}_{}", season.key(), variant),
                )?;
                oak_trees.insert((season, variant), mesh);
            }
        }

        let berry_bush_full = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/plants/berry_bush/berry_bush.qb",
            "berry_bush_full",
        )?;
        let berry_bush_empty = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/plants/berry_bush/berry_bush_empty.qb",
            "berry_bush_empty",
        )?;
        let silkweed_full = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/plants/silkweed/silkweed/silkweed.qb",
            "silkweed_full",
        )?;
        let silkweed_empty = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/plants/silkweed/silkweed/silkweed_harvested.qb",
            "silkweed_empty",
        )?;

        //岩堆以碰撞占地的中心定位，模型的边缘与地面的格线对齐。
        let boulders = [
            load_centered_qb_mesh(
                device,
                assets,
                "stonehearth/entities/boulders/medium_boulder/medium_boulder_1.qb",
                "boulder_0",
            )?,
            load_centered_qb_mesh(
                device,
                assets,
                "stonehearth/entities/boulders/medium_boulder/medium_boulder_2.qb",
                "boulder_1",
            )?,
            load_centered_qb_mesh(
                device,
                assets,
                "stonehearth/entities/boulders/large_boulder/large_boulder_1.qb",
                "boulder_2",
            )?,
        ];

        // 资源模型按需懒加载缓存，仅先加载兜底原木网格避免全量 1000+ 物品卡死启动
        let fallback_resource_mesh = load_static_qb_mesh(
            device,
            assets,
            &assets.resources.get(assets.resources.wood).qb_path,
            "res_fallback_wood",
        )?;
        let resource_meshes = vec![None; assets.resources.len()];

        let farm_plantable_dirt = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/farming/dirt/plantable_dirt.qb",
            "farm_plantable_dirt",
        )?;
        let farm_furrow_dirt = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/farming/dirt/furrow_dirt.qb",
            "farm_furrow_dirt",
        )?;

        let ridge_surface_y = FARM_SOIL_LIFT
            + farm_plantable_dirt.model_max.y * FARM_SOIL_SCALE;
        //以第一组可见的苗根接触垄面，保留后续阶段在同一原点下的形状变化。
        let mut crop_meshes = Vec::with_capacity(assets.crops.len());
        for def in &assets.crops.items {
            let mut stages = Vec::with_capacity(def.stage_qb_paths.len() + usize::from(def.rot_qb_path.is_some()));
            for (stage_idx, qb_path) in def.stage_qb_paths.iter().chain(&def.rot_qb_path).enumerate() {
                let mesh = load_static_qb_mesh(
                    device,
                    assets,
                    qb_path,
                    &format!("crop_{}_{stage_idx}", def.key),
                )?;
                stages.push(mesh);
            }
            let root_y = stages.iter().find(|stage| stage.index_count > 0).map_or(0.0, |stage| stage.model_min.y);
            let origin_y = def.ridge_y_offset.unwrap_or(ridge_surface_y - root_y * def.model_scale);
            crop_meshes.push(CropModel { stages, origin_y });
        }

        let load_tool_or = |path: &str, label: &str, fallback_path: &str| -> Result<GpuMesh, String> {
            load_static_qb_mesh(device, assets, path, label)
                .or_else(|_| load_static_qb_mesh(device, assets, fallback_path, label))
        };
        let tool_axe = load_static_qb_mesh(device, assets, "stonehearth/entities/tools/worker_axe/worker_axe.qb", "tool_axe")?;
        let tool_pickaxe = load_static_qb_mesh(device, assets, "stonehearth/entities/tools/mining_pick/mining_pick.qb", "tool_pickaxe")?;
        let tool_hoe = load_static_qb_mesh(device, assets, "stonehearth/jobs/farmer/farmer_hoe/farmer_hoe_equipped.qb", "tool_hoe")?;
        let tool_hammer = load_static_qb_mesh(device, assets, "stonehearth/entities/tools/worker_hammer/worker_hammer.qb", "tool_hammer")?;
        let tool_blade = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/weapons/wooden_sword/wooden_sword_equipped.qb",
            "tool_blade",
        )
        .unwrap_or_else(|_| GpuMesh::upload(device, &crate::combat_pose::blade_mesh(), "combat_blade"));
        let tool_bow = load_static_qb_mesh(
            device,
            assets,
            "stonehearth/entities/weapons/bow/bow_equipped.qb",
            "tool_bow",
        )
        .unwrap_or_else(|_| GpuMesh::upload(device, &crate::combat_pose::bow_mesh(), "combat_bow"));
        let fallback_hammer = "stonehearth/entities/tools/worker_hammer/worker_hammer.qb";
        let tool_saw = load_tool_or("stonehearth/jobs/carpenter/carpenter_saw/carpenter_saw_equipped.qb", "tool_saw", fallback_hammer)?;
        let tool_chisel = load_tool_or("stonehearth/jobs/mason/mason_chisel/mason_chisel_equipped.qb", "tool_chisel", fallback_hammer)?;
        let tool_bs_hammer = load_tool_or("stonehearth/jobs/blacksmith/blacksmith_hammer/blacksmith_hammer_equipped.qb", "tool_bs_hammer", fallback_hammer)?;
        let tool_spoon = load_tool_or("stonehearth/jobs/cook/cook_spoon/cook_spoon_equipped.qb", "tool_spoon", fallback_hammer)?;
        let tool_spindle = load_tool_or("stonehearth/jobs/weaver/weaver_spindle/weaver_spindle_equipped.qb", "tool_spindle", fallback_hammer)?;
        let tool_staff = load_tool_or("stonehearth/jobs/herbalist/herbalist_staff/herbalist_staff_equipped.qb", "tool_staff", fallback_hammer)?;
        let tool_wrench = load_tool_or("stonehearth/jobs/engineer/engineer_wrench/engineer_wrench_equipped.qb", "tool_wrench", fallback_hammer)?;
        let tool_talisman = load_tool_or("stonehearth/jobs/geomancer/geomancer_talisman/geomancer_talisman_equipped.qb", "tool_talisman", fallback_hammer)?;
        let tool_crook = load_tool_or("stonehearth/jobs/shepherd/shepherd_crook/shepherd_crook_equipped.qb", "tool_crook", fallback_hammer)?;
        let tool_knife = load_tool_or("stonehearth/jobs/trapper/trapper_knife/trapper_knife_equipped.qb", "tool_knife", fallback_hammer)?;
        let tool_mace = load_tool_or("stonehearth/entities/weapons/bronze_mace/bronze_mace_equipped.qb", "tool_mace", fallback_hammer)?;
        let mason_hammer = load_static_qb_mesh(device, assets, "stonehearth/jobs/mason/mason_hammer/mason_hammer_equipped.qb", "mason_hammer")?;
        let pestle = load_static_qb_mesh(device, assets, "stonehearth/jobs/herbalist/herbalist_pestle/herbalist_pestle_equipped.qb", "pestle")?;
        let mortar = load_static_qb_mesh(device, assets, "stonehearth/jobs/herbalist/herbalist_mortar/herbalist_mortar_equipped.qb", "mortar")?;
        let tool_meshes = [
            tool_axe, tool_pickaxe, tool_hoe, tool_hammer, tool_blade, tool_bow,
            tool_saw, tool_chisel, tool_bs_hammer, tool_spoon, tool_spindle, tool_staff,
            tool_wrench, tool_talisman, tool_crook, tool_knife, tool_mace,
            mason_hammer, pestle, mortar,
        ];

        // 加载原版脚手架立柱/顶板与攀爬木梯单节模型（均归一化到中心对齐 [-5..5, 0..H, -5..5]）
        let (scaffold_body, scaffold_top) = load_scaffolding_meshes(device, assets)?;
        let ladder_segment = load_centered_qb_mesh(
            device,
            assets,
            "stonehearth/data/build/prototypes/ladder/ladder.qb",
            "ladder_segment",
        )?;

        //按居民和魔像的实际身体结构装入骨架。
        let human_rig = assets
            .load_rig("stonehearth:skeletons:humanoid:male")
            .map_err(|e| format!("加载男性人类骨骼失败: {e}"))?;
        let female_rig = assets
            .load_rig("stonehearth:skeletons:humanoid:female")
            .unwrap_or_else(|_| human_rig.clone());
        let rabbit_rig = assets
            .load_rig("stonehearth/data/rigs/entities/rabbit_biped/skeletons/rabbit_biped.json")
            .unwrap_or_else(|_| human_rig.clone());
        let goblin_rig = assets
            .load_rig("stonehearth/data/rigs/entities/monster/goblins/goblin/goblin.json")
            .unwrap_or_else(|_| human_rig.clone());
        let golem_rig = assets
            .load_rig("stonehearth/data/rigs/entities/golems/golem_ogre/golem_ogre.json")
            .map_err(|e| format!("加载双足魔像骨架失败，{e}"))?;
        let beetle_rig = assets
            .load_rig("stonehearth/data/rigs/entities/golems/golem_beetle/golem_beetle.json")
            .map_err(|e| format!("加载搬运石虫骨架失败，{e}"))?;

        let archery = &assets.vanilla.constants.archery;
        let shot_file = |shot: &sh_assets::vanilla::jobs::ShotAction| {
            shot.clip.path.rsplit('/').next().unwrap().to_owned()
        };
        let shots = [&archery.normal, &archery.fast, &archery.double].map(shot_file);
        let anim_specs: &[(AnimState, &str, bool)] = &[
            (AnimState::Idle, "idle_breathe.json", true),
            (AnimState::Walk, "walk.json", true),
            (AnimState::PatrolWalk, "patrol_walk.json", true),
            (AnimState::Run, "run.json", true),
            (AnimState::Chop, "chop.json", true),
            (AnimState::Work, "work.json", true),
            (AnimState::Fiddle, "fiddle.json", true),
            (AnimState::Hoe, "hoe.json", false),
            (AnimState::ClimbUp, "run_climb_ladder_up.json", true),
            (AnimState::ClimbDown, "run_climb_ladder_down.json", true),
            (AnimState::CarryPickup, "carry_pickup.json", false),
            (AnimState::PickupFromTable, "carry_pickup_from_table.json", false),
            (AnimState::PutdownOnTable, "carry_putdown_on_table.json", false),
            (AnimState::CarryPickupMid, "carry_pickup_mid.json", false),
            (AnimState::CarryPickupHigh, "carry_pickup_high.json", false),
            (AnimState::CarryPutdownMid, "carry_putdown_mid.json", false),
            (AnimState::CarryPutdownHigh, "carry_putdown_high.json", false),
            (AnimState::CarryWalk, "carry_walk.json", true),
            (AnimState::CarryIdle, "carry_idle.json", true),
            (AnimState::CarryPutdown, "carry_putdown.json", false),
            (AnimState::MeleeSwing, "combat_1h_forehand.json", false),
            (AnimState::MeleeTwoHanded, "combat_2h_attack.json", false),
            (AnimState::BowShot, &shots[0], false),
            (AnimState::BowFast, &shots[1], false),
            (AnimState::BowDouble, &shots[2], false),
            (AnimState::SitChair, "sitting_on_chair_idle.json", true),
            (AnimState::EatChair, "sitting_on_chair_eat.json", true),
            (AnimState::EatGround, "sitting_eat.json", true),
            (AnimState::Sleep, "sleep.json", true),
            (AnimState::GoToSleep, "goto_sleep.json", false),
            (AnimState::LieDown, "goto_sleep_from_standing.json", false),
            (AnimState::Incapacitated, "knockout.json", true),
            (AnimState::Carried, "carried.json", true),
            (AnimState::CarriedPanic, "carried_panic.json", true),
            (AnimState::Panic, "run_panic.json", true),
            (AnimState::WarmHands, "idle_warm_hands.json", false),
            (AnimState::LightFire, "light_fire.json", false),
            (AnimState::SitDown, "sit_on_ground.json", false),
            (AnimState::SitGround, "sitting_idle.json", true),
            (AnimState::TalkListen, "talk_listen.json", true),
            (AnimState::ApplaudUp, "emote_applaud_upward.json", false),
            (AnimState::WatchUp, "emote_watch_upward.json", false),
            (AnimState::Reservation, "emote_reservation.json", true),
            (AnimState::Confetti, "emote_confetti.json", false),
            (AnimState::Saw, "saw.json", true),
            (AnimState::Chisel, "chisel.json", true),
            (AnimState::HerbalistGrind, "herbalist_grind.json", true),
            (AnimState::GeomancerWork, "work_geomancer.json", true),
            (AnimState::ShieldBlock, "combat_1h_shield_block.json", false),
            (AnimState::Parry, "combat_1h_parry.json", false),
            (AnimState::Dodge, "combat_1h_dodge.json", false),
            (AnimState::ClericHeal, "combat_1h_heal.json", false),
            (AnimState::Swim, "run_swim.json", true),
            (AnimState::CombatIdle, "combat_1h_idle.json", true),
            (AnimState::CombatShieldIdle, "combat_1h_shield_idle.json", true),
            (AnimState::ArcherIdle, "archer_combat_1h_idle.json", true),
            (AnimState::MeleeBackhand, "combat_1h_backhand.json", false),
            (AnimState::MeleeSpin, "combat_1h_forehand_spin.json", false),
            (AnimState::CombatHit, "combat_1h_hit.json", false),
            (AnimState::KnockoutFall, "combat_goto_knockout.json", false),
            (AnimState::Cower, "cower.json", true),
            (AnimState::SleepFlat, "sleep_flat.json", true),
            (AnimState::PowerSpike, "combat_power_spike.json", false),
        ];

        let load_anim_dir = |dir: &str, warn_missing: bool| -> HashMap<AnimState, (RigAnimation, bool)> {
            let mut map = HashMap::with_capacity(anim_specs.len() + AnimState::CONVERSATION_ANIMS.len());
            for &(state, file, looping) in anim_specs.iter().chain(AnimState::CONVERSATION_ANIMS) {
                let p = format!("{dir}/{file}");
                match assets.load_animation(file, &p) {
                    Ok(clip) => {
                        map.insert(state, (clip, looping));
                    }
                    Err(e) if warn_missing => {
                        log::warn!("加载人类动作剪辑 {p} 失败: {e}");
                    }
                    Err(_) => {}
                }
            }
            map
        };
        let male_anims = load_anim_dir("stonehearth/data/rigs/entities/humans/animations/male", true);
        if !male_anims.contains_key(&AnimState::Idle) {
            return Err("缺少男性人类基础待机动画 idle_breathe.json".into());
        }
        let female_anims = load_anim_dir("stonehearth/data/rigs/entities/humans/animations/female", true);
        let rabbit_anims = load_anim_dir("stonehearth/data/rigs/entities/rabbit_biped/animations", false);
        let goblin_anims = load_anim_dir("stonehearth/data/rigs/entities/monster/goblins/goblin/animations", false);
        let golem_anims = load_anim_dir("stonehearth/data/rigs/entities/monster/ogre/animations", false);
        let beetle_anims = load_anim_dir("stonehearth/data/rigs/entities/critters/beetle/animations", false);

        let rigs = [human_rig, female_rig, rabbit_rig, goblin_rig, golem_rig, beetle_rig];
        let mut anims = [male_anims, female_anims, rabbit_anims, goblin_anims, golem_anims, beetle_anims];
        //职业结算已经核对了这些剪辑的时长，人物沿用效果轨道实际指定的动画文件。
        let clips = &assets.vanilla.promotion;
        let healing = &assets.vanilla.constants.cleric_spell;
        let terrain = &assets.vanilla.geomancer_cast;
        for (kind, clip) in [(CitizenRigKind::HumanMale, &terrain.male),
            (CitizenRigKind::HumanFemale, &terrain.female), (CitizenRigKind::Rabbit, &terrain.rabbit)] {
            let animation = assets.load_animation("cast_geomancer", &clip.path)
                .map_err(|e| format!("地术师施法动画 {} 加载失败，{e}", clip.path))?;
            anims[kind as usize].insert(AnimState::CastGeomancer, (animation, false));
        }
        let health = &assets.vanilla.constants.sleep.health;
        for (kind, clip, cast, care) in [
            (CitizenRigKind::HumanMale, &clips.male, &healing.male, &health.male),
            (CitizenRigKind::HumanFemale, &clips.female, &healing.female, &health.female),
            (CitizenRigKind::Rabbit, &clips.rabbit, &healing.rabbit, &health.rabbit),
            (CitizenRigKind::Goblin, &clips.goblin, &healing.goblin, &health.goblin),
        ] {
            let wrench = &assets.vanilla.constants.engineer.actions[kind as usize];
            let animation = assets.load_animation("wrench", &wrench.clip.path)
                .map_err(|e| format!("工程师动作 {} 加载失败，{e}", wrench.clip.path))?;
            anims[kind as usize].insert(AnimState::Wrench, (animation, true));
            let animation = assets.load_animation("promote", &clip.path)
                .map_err(|e| format!("转职动画 {} 加载失败，{e}", clip.path))?;
            anims[kind as usize].insert(AnimState::Promote, (animation, false));
            let animation = assets.load_animation("cleric_cast", &cast.path)
                .map_err(|e| format!("牧师施法动画 {} 加载失败，{e}", cast.path))?;
            anims[kind as usize].insert(AnimState::ClericCast, (animation, false));
            for (state, action) in [(AnimState::Fiddle, &care.treatment), (AnimState::Despair, &care.despair)] {
                //居民与魔像共用的操作动作已在基础列表里加载，只有替换文件时才重读。
                if state == AnimState::Fiddle && action.path.ends_with("/fiddle.json")
                    && anims[kind as usize].contains_key(&state) { continue; }
                let animation = assets.load_animation("care", &action.path)
                    .map_err(|e| format!("居民护理动作 {} 加载失败，{e}", action.path))?;
                anims[kind as usize].insert(state, (animation, true));
            }
        }

        let mut citizen_templates = Vec::with_capacity(APPEARANCE_PRESETS.len());
        let mut citizen_variant_map = HashMap::new();
        for (idx, preset) in APPEARANCE_PRESETS.iter().enumerate() {
            let rk = if preset.is_female { CitizenRigKind::HumanFemale } else { CitizenRigKind::HumanMale };
            citizen_templates.push(build_citizen_template(device, assets, &rigs[rk as usize], idx, preset, false)?);
            citizen_variant_map.insert(
                CitizenVisualKey {
                    race: sh_sim::CitizenRace::Human,
                    golem: None,
                    is_female: preset.is_female,
                    variant: 0,
                    human_spec: Some(HumanAppearanceSpec::decode(idx)),
                    epic_beard: false,
                    kingdom: 0,
                    armor: None,
                    covered_hair: false,
                    job: sh_sim::JobId::Worker,
                    outfit: sh_sim::OutfitStyle::JobDefault,
                },
                idx,
            );
        }

        let mut harvest_models = HARVEST_MODELS.to_vec();
        for (index, flora) in assets.vanilla.landmarks.flora.iter().enumerate() {
            let kind = HarvestKind::Flora { species: index as u16, tree: flora.tree, collision: None };
            harvest_models.extend([(kind, false), (kind, true)]);
        }
        let mut entity_meshes = HashMap::new();
        let mut flights = HashMap::from(sh_sim::ProjectileKind::ALL.map(|kind| {
            (kind, flight::load(device, assets, kind.entity_uri(), &mut entity_meshes))
        }));
        for weapon in assets.vanilla.constants.archery.weapons.values() {
            let mut visual = flight::load(device, assets, &weapon.projectile, &mut entity_meshes);
            visual.shot = Some(assets.load_animation("ranged_attack", &weapon.clip.path)
                .map_err(|e| format!("远程动作 {} 无法加载，{e}", weapon.clip.path))?);
            flights.insert(weapon.flight.kind, visual);
        }
        Ok(Self {
            camp_standard,
            camp_banners,
            party_banners,
            firepit,
            oak_trees,
            landscape_key: None,
            landscape_meshes: vec![None; harvest_models.len()],
            harvest_models,
            berry_bush_full,
            berry_bush_empty,
            silkweed_full,
            silkweed_empty,
            boulders,
            resource_meshes,
            reserve_models: HashMap::new(),
            resource_paths: HashMap::new(),
            resource_revision: 0,
            fallback_resource_mesh,
            farm_plantable_dirt,
            farm_furrow_dirt,
            crop_meshes,
            scaffold_body,
            scaffold_top,
            ladder_segment,
            entity_meshes,
            flights,
            gizmo_models: HashMap::new(),
            workshop_models: HashMap::new(),
            door_models: HashMap::new(),
            equipment_meshes: HashMap::new(),
            rigged_creatures: HashMap::new(),
            tentacle_clips: tentacles::clips(assets)?,
            tool_meshes,
            rigs,
            anims,
            citizen_templates,
            traveler_templates: [None; APPEARANCE_PRESETS.len()],
            citizen_variant_map,
        })
    }

    // 返回指定战斗小队（0..4）对应的原版 3D 战术旗帜网格，缺失时回退营地主旗
    pub fn party_banner_mesh(&self, party_idx: usize) -> &GpuMesh {
        self.party_banners
            .get(party_idx)
            .and_then(|m| m.as_ref())
            .unwrap_or(&self.camp_standard)
    }

    //对通过视锥检查的居民查询一次模板，只有尚未处理过的外观才占用本帧预算。
    pub fn citizen_template(
        &mut self, device: &wgpu::Device, assets: &AssetDatabase, world: &sh_sim::GameWorld,
        citizen: &Citizen, budget: &mut usize,
    ) -> usize {
        let key = CitizenVisualKey::from_citizen(world, citizen);
        if let Some(&idx) = self.citizen_variant_map.get(&key) { return idx; }
        let base = citizen.appearance_id % APPEARANCE_PRESETS.len();
        if *budget == 0 { return base; }
        *budget -= 1;
        let rk = CitizenRigKind::for_model(key);
        let rig = &self.rigs[rk as usize];
        let idx = match build_citizen_variant(device, assets, rig, rk, key) {
            Ok(tpl) if !tpl.parts.is_empty() => {
                self.citizen_templates.push(tpl);
                self.citizen_templates.len() - 1
            }
            Ok(_) => { log::warn!("居民外观 {key:?} 没有可绘制的部件"); base }
            Err(err) => { log::warn!("加载居民外观 {key:?} 失败，{err}"); base }
        };
        self.citizen_variant_map.insert(key, idx);
        idx
    }

    //同一外貌的旅人共用旅商服装。
    pub fn traveler_template(&mut self, device: &wgpu::Device, assets: &AssetDatabase, t: &sh_sim::Traveler) -> usize {
        let base = t.appearance_id % APPEARANCE_PRESETS.len();
        if let Some(idx) = self.traveler_templates[base] { return idx; }
        let preset = &APPEARANCE_PRESETS[base];
        let rig = &self.rigs[self.citizen_templates[base].rig_kind as usize];
        let idx = self.citizen_templates.len();
        let index = match build_citizen_template(device, assets, rig, idx, preset, true) {
            Ok(tpl) => { self.citizen_templates.push(tpl); idx }
            Err(e) => { log::warn!("加载旅商服装失败，{e}"); base }
        };
        self.traveler_templates[base] = Some(index);
        index
    }

    //选择营地物件的常驻网格（支持按王国派系与升级旗帜祝福切换专属 3D 旗帜模型）。
    pub fn prop_mesh(&self, kind: PropKind, kingdom: KingdomKind, banner_buff: TownBannerBuff) -> &GpuMesh {
        match kind {
            PropKind::CampStandard => {
                let ki = match kingdom {
                    KingdomKind::Ascendancy => 0,
                    KingdomKind::RayyasChildren => 1,
                    KingdomKind::NorthernAlliance => 2,
                };
                let bi = match banner_buff {
                    TownBannerBuff::None => 0,
                    TownBannerBuff::Vitality => 1,
                    TownBannerBuff::Strength => 2,
                    TownBannerBuff::Cunning => 3,
                };
                self.camp_banners[ki][bi]
                    .as_ref()
                    .or_else(|| self.camp_banners[ki][0].as_ref())
                    .unwrap_or(&self.camp_standard)
            }
            PropKind::Firepit => &self.firepit,
        }
    }

    //切换群系或季节才加载本地资源包的模型，相同模型共用网格。
    pub fn sync_landscape(&mut self, device: &wgpu::Device, assets: &AssetDatabase, biome: sh_assets::palette::BiomeKind, season: Season) {
        if self.landscape_key == Some((biome, season)) { return; }
        self.landscape_key = Some((biome, season));
        for bucket in 0..self.harvest_models.len() {
            let (kind, depleted) = self.harvest_models[bucket];
            let entity = kind.landscape(&assets.resources, biome);
            let path = match kind {
                HarvestKind::EvilRoot => Some("stonehearth/entities/corruption/root_of_evil/root_of_evil.qb"),
                HarvestKind::Bramble(0) => Some("stonehearth/entities/corruption/bramble/sprout/bramble_sprout.qb"),
                HarvestKind::Bramble(1) => Some("stonehearth/entities/corruption/bramble/stem/bramble_stem_1.qb"),
                HarvestKind::Bramble(2) => Some("stonehearth/entities/corruption/bramble/stem/bramble_stem_2.qb"),
                HarvestKind::Bramble(3) => Some("stonehearth/entities/corruption/bramble/bramble_1.qb"),
                HarvestKind::Bramble(4) => Some("stonehearth/entities/corruption/bramble/bramble_2.qb"),
                _ => entity.and_then(|e| if depleted { e.depleted.as_deref() } else { e.models[season as usize].as_deref() }),
            };
            self.landscape_meshes[bucket] = path.filter(|p| self.ensure_qb_mesh(device, assets, p)).map(str::to_owned);
        }
    }

    //选取已加载的群系外观或随项目提供的基础网格。
    pub fn harvest_mesh(&self, kind: HarvestKind, depleted: bool, season: Season) -> &GpuMesh {
        let bucket = harvest_bucket(kind, depleted);
        if let Some(mesh) = self.landscape_meshes[bucket].as_deref().and_then(|p| self.entity_mesh(p)) { return mesh; }
        match kind {
            HarvestKind::Flora { .. } => &self.fallback_resource_mesh,
            HarvestKind::OakTree(v) => self
                .oak_trees
                .get(&(season, v % 3))
                .expect("缺少对应季节橡树模型"),
            HarvestKind::GiftBerry | HarvestKind::BerryBush => {
                if depleted {
                    &self.berry_bush_empty
                } else {
                    &self.berry_bush_full
                }
            }
            HarvestKind::Sugarbell | HarvestKind::Silkweed => {
                if depleted {
                    &self.silkweed_empty
                } else {
                    &self.silkweed_full
                }
            }
            HarvestKind::Boulder(v) => &self.boulders[(v as usize) % 3],
            HarvestKind::EvilRoot | HarvestKind::Bramble(_) => panic!("无法加载风暴植物模型 {kind:?}"),
        }
    }

    //账本配件从营地到工地使用同一个模型，保留原账目供中断时退还。
    pub(crate) fn reserve_model(&mut self, world: &sh_sim::GameWorld, key: &str) -> Option<ResourceId> {
        if let Some(&id) = self.reserve_models.get(key) { return Some(id); }
        let id = world.reserve_resource(key)?;
        self.reserve_models.insert(key.to_owned(), id);
        Some(id)
    }

    //物品编号直接索引缓存。多条 Mod 定义指向同一个模型时只解码和上传一次。
    pub fn ensure_resource_mesh(
        &mut self, device: &wgpu::Device, assets: &AssetDatabase, kind: ResourceId,
    ) -> bool {
        let idx = kind.0 as usize;
        if self.resource_meshes[idx].is_some() { return false; }
        let def = assets.resources.get(kind);
        let path = match assets.registry.resolve_uri(&def.qb_path, "") {
            Ok(path) => path,
            Err(e) => {
                log::warn!("解析物品模型 {} 失败，{e}", def.uri);
                self.resource_meshes[idx] = Some(None);
                return true;
            }
        };
        let mut uploaded = false;
        let mesh = self.resource_paths.entry(path).or_insert_with(|| {
            uploaded = true;
            load_static_qb_mesh(device, assets, &def.qb_path, &def.key)
                .map(Arc::new).inspect_err(|e| log::warn!("加载物品 {} 失败，{e}", def.uri)).ok()
        });
        if mesh.is_some() { self.resource_revision += 1; }
        self.resource_meshes[idx] = Some(mesh.clone());
        uploaded
    }

    //网格上传前共用常驻占位模型，上传后按真实模型边界拾取。
    pub fn resource_mesh(&self, kind: ResourceId) -> &GpuMesh {
        self.resource_meshes[kind.0 as usize].as_ref()
            .and_then(|entry| entry.as_deref()).unwrap_or(&self.fallback_resource_mesh)
    }

    pub fn crop_model(&self, crop: CropId) -> &CropModel {
        &self.crop_meshes[crop.0 as usize]
    }

    fn anim_for_state(&self, rig_kind: CitizenRigKind, state: AnimState) -> (&RigAnimation, bool, bool) {
        let bank = &self.anims[rig_kind as usize];
        if let Some((clip, looping)) = bank.get(&state) {
            return (clip, *looping, true);
        }
        // 非人类骨架缺失专属剪辑时，优先在同族骨架内按动作语义回退，绝不跨骨架借用人类骨位导致肢体错位
        if matches!(rig_kind, CitizenRigKind::Rabbit | CitizenRigKind::Goblin | CitizenRigKind::Golem | CitizenRigKind::GolemBeetle) {
            let alt = match state {
                AnimState::PickupFromTable if rig_kind == CitizenRigKind::GolemBeetle => Some(AnimState::CarryPickupMid),
                AnimState::PutdownOnTable if rig_kind == CitizenRigKind::GolemBeetle => Some(AnimState::CarryPutdownMid),
                AnimState::Walk | AnimState::Panic | AnimState::Swim => Some(AnimState::Run),
                AnimState::Wrench | AnimState::Saw | AnimState::Chisel | AnimState::HerbalistGrind | AnimState::GeomancerWork => Some(AnimState::Work),
                AnimState::SitChair | AnimState::EatChair => Some(AnimState::EatGround),
                AnimState::CombatShieldIdle | AnimState::ArcherIdle => Some(AnimState::CombatIdle),
                AnimState::MeleeBackhand | AnimState::MeleeSpin => Some(AnimState::MeleeSwing),
                AnimState::KnockoutFall | AnimState::SleepFlat => Some(AnimState::Incapacitated),
                _ => None,
            };
            if let Some(a) = alt
                && let Some((clip, looping)) = bank.get(&a)
            {
                return (clip, *looping, true);
            }
            if matches!(state, AnimState::Incapacitated | AnimState::KnockoutFall | AnimState::SleepFlat)
                && let Some((clip, looping)) = bank.get(&AnimState::Sleep)
            {
                return (clip, *looping, true);
            }
            if let Some((idle, looping)) = bank.get(&AnimState::Idle) {
                return (idle, *looping, false);
            }
        }
        if let Some((clip, looping)) = self.anims[CitizenRigKind::HumanMale as usize].get(&state) {
            return (clip, *looping, true);
        }
        let (idle, looping) = &self.anims[CitizenRigKind::HumanMale as usize][&AnimState::Idle];
        (idle, *looping, false)
    }

    //普通工作锤和铁匠锤共用动作片段，按实际骨架时长同步每次敲击。
    pub fn hammer_period(&self, rig: CitizenRigKind) -> f32 {
        self.anim_for_state(rig, AnimState::Work).0.duration_sec()
    }

    //按种族与性别选择真实原生骨架与动画曲线，仅在动画剪辑缺失时回退程序姿态
    #[inline]
    pub fn sample_citizen_part_matrix_for(
        &self,
        rig_kind: CitizenRigKind,
        citizen: &crate::motion::Pose,
        entity_mat: Mat4,
        bone_name: &str,
    ) -> Mat4 {
        self.sample_armed_part(rig_kind, citizen, entity_mat, bone_name, None)
    }

    //自定义远程主手的第一帧兼作持枪待机，身体和握点按相同进度混合。
    pub fn sample_armed_part(&self, rig_kind: CitizenRigKind, citizen: &crate::motion::Pose,
        entity_mat: Mat4, bone_name: &str, shot: Option<&RigAnimation>) -> Mat4 {
        let rig = &self.rigs[rig_kind as usize];
        let fallback_pose = || sh_assets::rig::BonePose {
            pos: rig
                .bones
                .get(bone_name)
                .copied()
                .unwrap_or(rig.root_pivot)
                - rig.root_pivot,
            rot: glam::Quat::IDENTITY,
            scale: Vec3::ONE,
        };

        let sample = |state, time| {
            if let Some(shot) = shot
                && crate::motion::Pose::uses_weapon_clip(state)
            {
                let t = if state == AnimState::BowShot { time } else { 0.0 };
                return shot.sample_bone_mode(bone_name, t, false).unwrap_or_else(fallback_pose);
            }
            let (clip, looping, has_clip) = self.anim_for_state(rig_kind, state);
            let pose = clip.sample_bone_mode(bone_name, time, looping).unwrap_or_else(fallback_pose);
            if !has_clip {
                crate::combat_pose::arm_pose(rig, state, time, bone_name, pose)
            } else {
                pose
            }
        };
        let cur = sample(citizen.anim_state, citizen.anim_time);

        let pose = if citizen.anim_blend < 0.999 {
            let prev = sample(citizen.prev_anim_state, citizen.prev_anim_time);
            let t = citizen.anim_blend.clamp(0.0, 1.0);
            let smooth = t * t * (3.0 - 2.0 * t);
            sh_assets::rig::BonePose {
                pos: prev.pos.lerp(cur.pos, smooth),
                rot: prev.rot.slerp(cur.rot, smooth),
                scale: prev.scale.lerp(cur.scale, smooth),
            }
        } else {
            cur
        };

        entity_mat * Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pose.pos)
    }

    //装备变体已由实体定义选定，同一模型按所用骨架的头部或躯干枢轴缓存。
    pub fn ensure_equipment_mesh(
        &mut self,
        device: &wgpu::Device,
        assets: &AssetDatabase,
        qb_path: &str,
        mode: u8,
    ) -> bool {
        let mi = (mode as usize).min(15);
        if qb_path.is_empty() {
            return false;
        }
        if self.equipment_meshes.get(qb_path).is_some_and(|slots| slots[mi].is_some()) {
            return false;
        }
        let pivot = match mode {
            1..=6 => {
                let rk = (mode - 1) as usize;
                let rig = &self.rigs[rk];
                rig.bones.get("head").copied().unwrap_or(rig.root_pivot)
            }
            7..=12 => {
                let rk = (mode - 7) as usize;
                let rig = &self.rigs[rk];
                rig.bones.get("torso").copied().unwrap_or(rig.root_pivot)
            }
            _ => Vec3::ZERO,
        };
        let loaded_model = assets.load_qb(qb_path)
            .inspect_err(|e| log::warn!("无法读取装备模型 {qb_path}，{e}")).ok();
        let mesh = loaded_model.and_then(|model| {
            let mut combined = MeshData::default();
            for matrix in &model.matrices {
                let part = build_qb_matrix_mesh(matrix, pivot);
                append_mesh(&mut combined, &part);
            }
            (!combined.indices.is_empty()).then(|| Arc::new(GpuMesh::upload(device, &combined, qb_path)))
        });
        let slots = self
            .equipment_meshes
            .entry(qb_path.to_owned())
            .or_insert_with(|| std::array::from_fn(|_| None));
        slots[mi] = Some(mesh);
        true
    }

    //零堆分配查询已缓存的穿戴装备 GPU 网格
    #[inline]
    pub fn equipment_mesh(&self, qb_path: &str, mode: u8) -> Option<&GpuMesh> {
        self.equipment_meshes
            .get(qb_path)
            .and_then(|slots| slots[(mode as usize).min(15)].as_ref())
            .and_then(|entry| entry.as_deref())
    }

    #[inline]
    pub fn tool_mesh(&self, tool: HeldTool) -> &GpuMesh {
        &self.tool_meshes[(tool as usize).min(HeldTool::COUNT - 1)]
    }

    pub fn has_entity_mesh(&self, uri: &str) -> bool {
        self.entity_meshes.contains_key(uri)
    }

    //工位和门扇保留原始部件和旋转轴，静态家具按路径共用网格。
    pub fn ensure_entity_mesh(&mut self, device: &wgpu::Device, assets: &AssetDatabase, uri: &str) -> bool {
        if let Some(cached) = self.entity_meshes.get(uri) { return cached.is_some(); }
        let Some(entry) = assets.catalog.get(uri) else {
            log::warn!("家具目录缺少实体 {uri}");
            self.entity_meshes.insert(uri.to_owned(), None);
            return false;
        };
        let spec = entry.resource_id.and_then(|id| assets.resources.get(id).meta.furniture.as_ref());
        if let Some(id) = entry.resource_id && let Some(g) = &assets.resources.get(id).meta.siege_gizmo {
            let mesh = match gizmo::GizmoModel::load(device, assets, entry, g) {
                Ok((mesh, model)) => {
                    self.gizmo_models.insert(id, model);
                    Some(Arc::new(mesh))
                }
                Err(e) => {
                    log::error!("加载机关模型 {uri} 失败，{e}");
                    None
                }
            };
            let ready = mesh.is_some();
            self.entity_meshes.insert(uri.to_owned(), mesh);
            return ready;
        }
        if let Some(door) = spec.and_then(|s| s.door.as_ref()) {
            let mesh = match fixture::DoorModel::load(device, assets, entry, door) {
                Ok((mesh, model)) => {
                    self.door_models.insert(uri.to_owned(), model);
                    Some(Arc::new(mesh))
                }
                Err(e) => {
                    log::warn!("加载门模型 {uri} 失败，{e}");
                    None
                }
            };
            let ready = mesh.is_some();
            self.entity_meshes.insert(uri.to_owned(), mesh);
            return ready;
        }
        //风铃使用家具的循环待机轨，不需要登记成工位。
        let invasion = &assets.vanilla.tribute.aftermath.invasion;
        let animated = if uri == invasion.chime {
            Some((Some(invasion.chime_rig.as_str()), Some(invasion.chime_effect.as_str()), None))
        } else {
            spec.and_then(|s| s.workshop.as_ref()).map(|b| (
                b.animation_table.as_deref(), b.idle_effect.as_deref(), b.work_effect.as_deref(),
            ))
        };
        if let Some((rig, idle, work)) = animated {
            let mesh = match workshop::load(device, assets, entry, rig, idle, work) {
                Ok((mesh, animation)) => {
                    if let Some(model) = animation {
                        self.workshop_models.insert(uri.to_owned(), model);
                    }
                    Some(Arc::new(mesh))
                }
                Err(e) => {
                    log::warn!("加载动态家具 {uri} 失败，{e}");
                    None
                }
            };
            let ready = mesh.is_some();
            self.entity_meshes.insert(uri.to_owned(), mesh);
            return ready;
        }
        if entry.is_portal {
            let mesh = fixture::preview_mesh(assets, entry)
                .map(|data| Arc::new(GpuMesh::upload(device, &data, uri)))
                .inspect_err(|err| log::warn!("加载门窗 {uri} 失败，{err}")).ok();
            let ready = mesh.is_some();
            self.entity_meshes.insert(uri.to_owned(), mesh);
            return ready;
        }
        let ready = self.ensure_qb_mesh(device, assets, &entry.qb_path);
        let mesh = self.entity_meshes[&entry.qb_path].clone();
        self.entity_meshes.insert(uri.to_owned(), mesh);
        ready
    }

    //先解析本次挂载的文件覆盖，多条路径可以复用同一个 GPU 缓冲区。
    pub fn ensure_qb_mesh(&mut self, device: &wgpu::Device, assets: &AssetDatabase, qb_path: &str) -> bool {
        if let Some(cached) = self.entity_meshes.get(qb_path) { return cached.is_some(); }
        let path = match assets.registry.resolve_uri(qb_path, "") {
            Ok(path) => path,
            Err(err) => {
                log::warn!("解析模型 {qb_path} 失败，{err}");
                self.entity_meshes.insert(qb_path.to_owned(), None);
                return false;
            }
        };
        let alias = path != qb_path;
        let mesh = self.entity_meshes.entry(path).or_insert_with(|| {
            load_centered_qb_mesh(device, assets, qb_path, qb_path).map(Arc::new)
                .inspect_err(|err| log::warn!("加载模型 {qb_path} 失败，{err}")).ok()
        }).clone();
        let ready = mesh.is_some();
        if alias { self.entity_meshes.insert(qb_path.to_owned(), mesh); }
        ready
    }

    //返回当前挂载中已经准备好的实体模型。
    pub fn entity_mesh(&self, uri: &str) -> Option<&GpuMesh> {
        self.entity_meshes.get(uri).and_then(|entry| entry.as_deref())
    }

    pub fn has_rigged_creature(&self, qb_path: &str) -> bool {
        self.rigged_creatures.contains_key(qb_path)
    }

    // 按需加载并缓存动物/怪物/Boss 的原版逐骨骼动画模板
    pub fn ensure_rigged_creature(
        &mut self,
        device: &wgpu::Device,
        assets: &AssetDatabase,
        qb_path: &str,
    ) {
        if self.rigged_creatures.contains_key(qb_path) {
            return;
        }
        let built = build_rigged_creature(device, assets, qb_path);
        self.rigged_creatures.insert(qb_path.to_string(), built);
    }

    pub fn rigged_creature(&self, qb_path: &str) -> Option<&RiggedCreature> {
        self.rigged_creatures.get(qb_path).and_then(|c| c.as_ref())
    }

    // 采样居民右手 mainHand 骨骼挂点变换矩阵（供原版斧头/矿镐/全职业工具与武器握持）
    #[inline]
    pub fn sample_citizen_hand_matrix_for(&self, rig_kind: CitizenRigKind, citizen: &crate::motion::Pose, entity_mat: Mat4) -> Mat4 {
        self.sample_citizen_part_matrix_for(rig_kind, citizen, entity_mat, "mainHand")
    }

    // 采样居民怀抱物品的 carry 骨骼挂点变换矩阵
    #[inline]
    pub fn sample_citizen_carry_matrix_for(&self, rig_kind: CitizenRigKind, citizen: &crate::motion::Pose, entity_mat: Mat4) -> Mat4 {
        self.sample_citizen_part_matrix_for(rig_kind, citizen, entity_mat, "carry")
    }
}

fn oak_tree_qb_path(season: Season, variant: u8) -> &'static str {
    match (season, variant) {
        (Season::Spring, 0) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_spring.qb",
        (Season::Spring, 1) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_spring_2.qb",
        (Season::Spring, _) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_spring_3.qb",
        (Season::Autumn, 0) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_autumn.qb",
        (Season::Autumn, 1) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_autumn_2.qb",
        (Season::Autumn, _) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_autumn_3.qb",
        (Season::Winter, 0) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_winter.qb",
        (Season::Winter, 1) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_winter_2.qb",
        (Season::Winter, _) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_winter_3.qb",
        (Season::Summer, 0) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree.qb",
        (Season::Summer, 1) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_2.qb",
        (Season::Summer, _) => "stonehearth/entities/trees/oak_tree/large_oak_tree/large_oak_tree_3.qb",
    }
}

fn load_static_qb_mesh(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    uri: &str,
    label: &str,
) -> Result<GpuMesh, String> {
    let model = assets
        .load_qb(uri)
        .map_err(|e| format!("加载静态模型 {uri} 失败: {e}"))?;
    let mut combined = MeshData::default();
    for matrix in &model.matrices {
        let part = build_qb_matrix_mesh(matrix, Vec3::ZERO);
        append_mesh(&mut combined, &part);
    }
    Ok(GpuMesh::upload(device, &combined, label))
}

// 加载 .qb 并将水平中心对齐到 (0, 0)、底面贴齐 y = 0（保证 200+ 种原版家具/梯子放置位置精准不偏移）
fn load_centered_qb_mesh(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    uri: &str,
    label: &str,
) -> Result<GpuMesh, String> {
    Ok(GpuMesh::upload(device, &centered_qb_data(assets, uri)?, label))
}

//静态家具缩略图和世界模型共用同一组表面及底面中心。
fn centered_qb_data(assets: &AssetDatabase, uri: &str) -> Result<MeshData, String> {
    let model = assets
        .load_qb(uri)
        .map_err(|e| format!("加载居中模型 {uri} 失败: {e}"))?;
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut min_z = f32::INFINITY;
    let mut max_z = f32::NEG_INFINITY;

    let mut raw = MeshData::default();
    for matrix in &model.matrices {
        let part = build_qb_matrix_mesh(matrix, Vec3::ZERO);
        for v in &part.vertices {
            min_x = min_x.min(v.position[0]);
            max_x = max_x.max(v.position[0]);
            min_y = min_y.min(v.position[1]);
            min_z = min_z.min(v.position[2]);
            max_z = max_z.max(v.position[2]);
        }
        append_mesh(&mut raw, &part);
    }
    if min_x.is_finite() {
        let cx = (min_x + max_x) * 0.5;
        let cz = (min_z + max_z) * 0.5;
        for v in &mut raw.vertices {
            v.position[0] -= cx;
            v.position[1] -= min_y;
            v.position[2] -= cz;
        }
    }
    Ok(raw)
}

// 从原版 scaffolding.qb 中拆出立柱格 (scaffold_0_0_0) 与顶部踏板格 (scaffold_0_top_0)
fn load_scaffolding_meshes(
    device: &wgpu::Device,
    assets: &AssetDatabase,
) -> Result<(GpuMesh, GpuMesh), String> {
    let model = assets
        .load_qb("stonehearth/data/build/prototypes/building2/scaffolding.qb")
        .map_err(|e| format!("加载原版脚手架模型失败: {e}"))?;
    let build_one = |target_name: &str, index: usize, label: &str| -> Result<GpuMesh, String> {
        let mat = model.matrices.iter().find(|m| m.name == target_name)
            .or_else(|| model.matrices.get(index))
            .ok_or_else(|| format!("脚手架模型缺少部件 {target_name}"))?;
        let mut mesh = build_qb_matrix_mesh(mat, Vec3::ZERO);
        let mut min_x = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut min_y = f32::INFINITY;
        let mut min_z = f32::INFINITY;
        let mut max_z = f32::NEG_INFINITY;
        for v in &mesh.vertices {
            min_x = min_x.min(v.position[0]);
            max_x = max_x.max(v.position[0]);
            min_y = min_y.min(v.position[1]);
            min_z = min_z.min(v.position[2]);
            max_z = max_z.max(v.position[2]);
        }
        if min_x.is_finite() {
            let cx = (min_x + max_x) * 0.5;
            let cz = (min_z + max_z) * 0.5;
            for v in &mut mesh.vertices {
                v.position[0] -= cx;
                v.position[1] -= min_y;
                v.position[2] -= cz;
            }
        }
        Ok(GpuMesh::upload(device, &mesh, label))
    };
    Ok((
        build_one("scaffold_0_0_0", 1, "scaffold_body")?,
        build_one("scaffold_0_top_0", 0, "scaffold_top")?,
    ))
}

fn build_citizen_template(
    device: &wgpu::Device,
    assets: &AssetDatabase,
    rig: &RigSkeleton,
    template_idx: usize,
    appearance: &CitizenAppearance,
    trader: bool,
) -> Result<CitizenTemplate, String> {
    let remap = assets
        .build_color_remap(
            "stonehearth:color_map:human",
            &[
                appearance.hair_material,
                appearance.skin_material,
                appearance.eyes_material,
            ],
        )
        .map_err(|e| format!("构建居民模板颜色映射失败: {e}"))?;

    let outfit_path = match (trader, appearance.is_female) {
        (true, true) => "stonehearth/entities/outfits/trader_outfit/trader_outfit_female.qb",
        (true, false) => "stonehearth/entities/outfits/trader_outfit/trader_outfit.qb",
        (false, true) => "stonehearth/jobs/worker/worker_outfit/worker_outfit_female.qb",
        (false, false) => "stonehearth/jobs/worker/worker_outfit/worker_outfit.qb",
    };
    let mut outfit = assets.load_qb(outfit_path).map_err(|e| format!("加载服装 {outfit_path} 失败，{e}"))?;
    remap.apply_to_model(&mut outfit);

    let outfit_bones: HashSet<String> = outfit
        .matrices
        .iter()
        .map(|m| normalize_bone_name(&m.name).to_string())
        .collect();

    let gender_dir = if appearance.is_female { "female" } else { "male" };
    let mut body = assets
        .load_qb(&format!("stonehearth/entities/humans/{gender_dir}/body.qb"))
        .map_err(|e| format!("加载身体模型失败: {e}"))?;
    remap.apply_to_model(&mut body);

    let mut head = assets
        .load_qb(&format!("stonehearth/entities/humans/{gender_dir}/head.qb"))
        .map_err(|e| format!("加载头部模型失败: {e}"))?;
    remap.apply_to_model(&mut head);

    let mut eyes = assets
        .load_qb(&format!("stonehearth/entities/humans/{gender_dir}/eyes.qb"))
        .map_err(|e| format!("加载眼睛模型失败: {e}"))?;
    remap.apply_to_model(&mut eyes);

    let mut hair = assets
        .load_qb(appearance.hair_model)
        .map_err(|e| format!("加载发型模型失败: {e}"))?;
    remap.apply_to_model(&mut hair);

    let mut grouped: HashMap<String, Vec<QbMatrix>> = HashMap::new();
    let push_matrix = |map: &mut HashMap<String, Vec<QbMatrix>>, m: QbMatrix| {
        let mut bone = normalize_bone_name(&m.name).to_string();
        if bone == "hat" {
            bone = "head".to_string();
        }
        map.entry(bone).or_default().push(m);
    };

    for m in outfit.matrices {
        push_matrix(&mut grouped, m);
    }
    for m in body.matrices {
        let bone = normalize_bone_name(&m.name);
        if !outfit_bones.contains(bone) {
            push_matrix(&mut grouped, m);
        }
    }
    for m in head.matrices {
        push_matrix(&mut grouped, m);
    }
    for m in eyes.matrices {
        push_matrix(&mut grouped, m);
    }
    for m in hair.matrices {
        push_matrix(&mut grouped, m);
    }

    let mut parts = Vec::with_capacity(grouped.len());
    for (bone_name, matrices) in grouped {
        let pivot = rig
            .bones
            .get(&bone_name)
            .copied()
            .unwrap_or(rig.root_pivot);
        let mut combined = MeshData::default();
        for m in &matrices {
            let sub = build_qb_matrix_mesh(m, pivot);
            append_mesh(&mut combined, &sub);
        }
        if !combined.indices.is_empty() {
            let mesh = GpuMesh::upload(
                device,
                &combined,
                &format!("citizen_tpl_{template_idx}_{bone_name}"),
            );
            parts.push(RiggedPart { bone_name, mesh });
        }
    }

    let rig_kind = if appearance.is_female { CitizenRigKind::HumanFemale } else { CitizenRigKind::HumanMale };
    Ok(CitizenTemplate { rig_kind, render_scale: 0.1, parts })
}

//将部件的局部三角形索引接到目标网格的顶点之后。
pub(crate) fn append_mesh(dst: &mut MeshData, src: &MeshData) {
    let base = dst.vertices.len() as u32;
    dst.vertices.extend_from_slice(&src.vertices);
    dst.indices.extend(src.indices.iter().map(|i| i + base));
}
