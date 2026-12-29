use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::building_template::{BuildMaterial, BuildVoxelKind, CompiledBlueprint, WallView};
use sh_assets::vanilla::items::{FurnitureSpec, WorkshopSpec};

use crate::storage::{ContainerStorage, ItemQuality};

mod index;
pub(crate) use index::BuildingIndex;

//从规划到竣工的施工阶段，配件安装完毕后再拆架。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ConstructionPhase {
    Designing,
    Clearing,
    Building,
    PlacingFixtures,
    TeardownScaffolding,
    Demolishing,
    Completed,
    Paused,
}

impl ConstructionPhase {
    //竣工和拆房都先撤人，再拆除临时通道。
    pub fn evacuating(self) -> bool {
        matches!(self, Self::TeardownScaffolding | Self::Demolishing)
    }

    //工地面板显示的当前阶段。
    pub fn label(self) -> &'static str {
        match self {
            ConstructionPhase::Designing => lang::tr("sim.building.plan_blueprint_please_confirm_start"),
            ConstructionPhase::Clearing => lang::tr("sim.building.cleaning_ground_based_barriers"),
            ConstructionPhase::Building => lang::tr("sim.building.consumed_building_materials_construction"),
            ConstructionPhase::PlacingFixtures => lang::tr("sim.building.installation_doors_windows_furniture"),
            ConstructionPhase::TeardownScaffolding => lang::tr("sim.building.s_finished"),
            ConstructionPhase::Demolishing => lang::tr("sim.building.dismantling"),
            ConstructionPhase::Completed => lang::tr("sim.building.completed"),
            ConstructionPhase::Paused => lang::tr("sim.building.construction_suspended"),
        }
    }
}

// 建筑蓝图中的单个实体方块
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SiteVoxel {
    pub structure: u32,
    pub world_cell: IVec3,
    pub color: [f32; 3],
    pub kind: BuildVoxelKind,
    pub mat: BuildMaterial,
    pub wall: WallView,
    pub placed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub skip_until: f32,
}

//按实际工作面搭建的木质脚手架格。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ScaffoldCell {
    pub cell: IVec3,
    pub normal_xz: IVec2,
    pub is_top_of_col: bool,
    pub built: bool,
    pub removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub skip_until: f32,
}

//供居民上下攀爬脚手架的木梯格。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LadderCell {
    pub cell: IVec3,
    pub normal_xz: IVec2,
    //接梯期间记录要接通的楼面格，连通区编号会随施工改变。
    pub(crate) landing: Option<IVec3>,
    //目标既可以在上方也可以在下方，读档后沿原方向继续搭设。
    pub(crate) target_y: i32,
    pub built: bool,
    pub removed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub skip_until: f32,
}

// 建筑蓝图配套的门窗与室内外家具
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SiteFixture {
    pub quality: Option<ItemQuality>,
    pub delivered: Option<crate::storage::CarriedItem>,
    pub delivered_reserve: Option<String>,
    pub uri: String,
    pub cell: IVec3,
    pub yaw: f32,
    pub wall_mounted: bool,
    pub placed: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub skip_until: f32,
}

//工地和竣工建筑共用同一编号，改建时递增修订号。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConstructionSite {
    pub owner: u8,
    pub id: u32,
    #[serde(default)]
    pub remodels: u32,
    pub name: String,
    pub origin: IVec3,
    pub size: IVec3,
    pub sunk_floor: bool,
    //仅保留原始设计参数，工人的施工进度和预约不写入模板。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub design: Option<sh_assets::building_template::design::Design>,
    pub phase: ConstructionPhase,
    //开工时刻和实际完成的施工工序用于判断是否举行竣工庆祝。
    pub(crate) started_at: f32,
    pub(crate) demolition_time: f32,
    pub(crate) plan_steps: u32,
    //由工地体素和地面重新推导，存档和联机不用携带整张依赖图。
    #[serde(skip)]
    pub(crate) plan: crate::build_scheduler::plan::Plan,
    //由实际砌块恢复，存档与联机只保留原始结构。
    #[serde(skip)]
    value: index::BuildingValue,
    //蓝图投影在开工后计入领地，普通砌筑和上层加盖共用同一份范围。
    #[serde(skip)]
    pub(crate) territory: std::sync::Arc<[(IVec2, IVec2)]>,
    pub(crate) unveil: Option<crate::build_scheduler::completion::Unveil>,
    pub voxels: Vec<SiteVoxel>,
    pub scaffolds: Vec<ScaffoldCell>,
    pub ladders: Vec<LadderCell>,
    pub fixtures: Vec<SiteFixture>,
    pub clear_nodes: Vec<u32>,
    pub excavation: Vec<crate::mining::MiningCell>,
    //只保留施工实际移走的地形，竣工清理工单时仍需留给拆除使用。
    pub(crate) original_ground: Vec<(IVec3, u8)>,
    #[serde(skip)]
    pub mesh_dirty: bool,
    //正常砌筑只记录本帧变动的世界高度，读档、拆除和替换图纸仍整栋重建。
    #[serde(skip)]
    pub changed_rows: Vec<i32>,
    pub free_build: bool,
    pub missing_reason: Option<String>,
    #[serde(default)]
    pub paused_resume_phase: Option<ConstructionPhase>,
    #[serde(default)]
    pub unreachable_cells: Vec<IVec3>,
}

impl ironvoxel::maps::Entity for ConstructionSite {
    //持久编号独立于当前行号和所属城镇。
    fn entity_id(&self) -> u64 { u64::from(self.id) }
}

impl ConstructionSite {
    //存档和联机只复制可持久化的施工数据，跳过派工图、估值缓存和渲染标记。
    pub(crate) fn snapshot(&self) -> Self {
        self.copy_site(true)
    }

    //竣工后比较基准只读编号、归属、名称和阶段，拆除或替换时再发完整结构。
    pub(crate) fn change_baseline(&self) -> Self {
        self.copy_site(self.phase != ConstructionPhase::Completed)
    }

    //入房和保存始终保留全部几何数据。
    fn copy_site(&self, geometry: bool) -> Self {
        Self {
            id: self.id, owner: self.owner, remodels: self.remodels, name: self.name.clone(), origin: self.origin, size: self.size,
            sunk_floor: self.sunk_floor, design: if geometry { self.design.clone() } else { None }, phase: self.phase, started_at: self.started_at,
            demolition_time: self.demolition_time, plan_steps: self.plan_steps, unveil: self.unveil,
            voxels: if geometry { self.voxels.clone() } else { Vec::new() },
            scaffolds: if geometry { self.scaffolds.clone() } else { Vec::new() },
            ladders: if geometry { self.ladders.clone() } else { Vec::new() },
            fixtures: if geometry { self.fixtures.clone() } else { Vec::new() },
            clear_nodes: self.clear_nodes.clone(), excavation: self.excavation.clone(),
            original_ground: if geometry { self.original_ground.clone() } else { Vec::new() },
            free_build: self.free_build, missing_reason: self.missing_reason.clone(),
            paused_resume_phase: self.paused_resume_phase, unreachable_cells: self.unreachable_cells.clone(),
            plan: Default::default(), value: Default::default(), territory: Default::default(),
            mesh_dirty: false, changed_rows: Vec::new(),
        }
    }

    //展示进度和计算物资时沿用暂停前的工序，派工仍检查当前状态。
    pub fn work_phase(&self) -> ConstructionPhase {
        if self.phase == ConstructionPhase::Paused {
            self.paused_resume_phase.unwrap_or(self.phase)
        } else { self.phase }
    }

    //模板与手绘图纸都已保留独立墙段。压缩编号时不再把转角柱拆成新构件。
    pub fn from_blueprint(id: u32, bp: &CompiledBlueprint, origin: IVec3) -> Self {
        let mut voxels = Vec::with_capacity(bp.voxels.len());

        let mut structures = HashMap::new();
        for v in &bp.voxels {
            let wc = origin + v.local;
            let next = structures.len() as u32;
            let structure = *structures.entry(v.structure).or_insert(next);
            voxels.push(SiteVoxel {
                structure,
                world_cell: wc,
                color: v.color,
                kind: v.kind,
                mat: v.mat,
                wall: v.wall,
                placed: false,
                reserved_by: None,
                skip_until: 0.0,
            });
        }

        let fixtures: Vec<SiteFixture> = bp
            .fixtures
            .iter()
            .map(|f| SiteFixture {
                quality: f.quality.map(ItemQuality::from_u8),
                delivered: None,
                delivered_reserve: None,
                uri: f.uri.clone(),
                cell: origin + f.local_pos,
                yaw: (f.rotation_deg as f32).to_radians(),
                wall_mounted: f.wall_mounted,
                placed: false,
                reserved_by: None,
                skip_until: 0.0,
            })
            .collect();

        //施工编号压缩后仍可找回每段墙所属的原房间，房间和屋面的编辑编号保持不变。
        let mut design = bp.design.clone();
        if let Some(plan) = &mut design {
            let mut parts = std::mem::take(&mut plan.parts);
            for (original, compact) in structures {
                if let Some(part) = parts.remove(&original) { plan.parts.insert(compact, part); }
            }
        }
        Self {
            id,
            owner: 0,
            remodels: 0,
            name: bp.display_name.clone(),
            origin,
            size: bp.size,
            sunk_floor: bp.sunk_floor,
            design,
            phase: ConstructionPhase::Designing,
            started_at: 0.0,
            demolition_time: 0.0,
            plan_steps: 0,
            plan: Default::default(),
            value: Default::default(),
            territory: index::projection(&voxels),
            unveil: None,
            voxels,
            scaffolds: Vec::new(),
            ladders: Vec::new(),
            fixtures,
            clear_nodes: Vec::new(),
            excavation: Vec::new(),
            original_ground: Vec::new(),
            mesh_dirty: true,
            changed_rows: Vec::new(),
            free_build: false,
            missing_reason: None,
            paused_resume_phase: None,
            unreachable_cells: Vec::new(),
        }
    }

    //复原可用于开工检查及保存模板的设计，不包含施工进度、搬运和支架。
    pub fn to_blueprint(&self) -> CompiledBlueprint {
        use sh_assets::building_template::{BlueprintFixture, BlueprintVoxel};
        CompiledBlueprint {
            id: self.id.to_string(),
            display_name: self.name.clone(),
            design: self.design.clone(),
            preview_png: None,
            size: self.size,
            sunk_floor: self.sunk_floor,
            material_voxels: BuildMaterial::counts(self.voxels.iter().map(|v| v.mat)),
            voxels: self.voxels.iter().map(|v| BlueprintVoxel {
                local: v.world_cell - self.origin,
                color: v.color, kind: v.kind, mat: v.mat, wall: v.wall, structure: v.structure,
            }).collect(),
            fixtures: self.fixtures.iter().map(|f| BlueprintFixture {
                quality: f.quality.map(|q| q as u8),
                uri: f.uri.clone(), local_pos: f.cell - self.origin,
                rotation_deg: (f.yaw.to_degrees().round() as i32).rem_euclid(360),
                wall_mounted: f.wall_mounted,
            }).collect(),
            meta: Default::default(),
        }
    }

    //只统计还没砌好的结构，实际材料保存在工人手上或货源中。
    pub fn remaining_voxels(&self, resources: &sh_assets::defs::ResourceCatalog) -> Vec<u32> {
        if let Some(remaining) = self.plan.remaining_materials() { return remaining.to_vec(); }
        let mut counts = vec![0u32; resources.building_materials().len()];
        for v in self.voxels.iter().filter(|v| !v.placed) {
            counts[v.mat.slot()] += 1;
        }
        counts
    }

    //派工与进度面板共用计划的剩余数量，未恢复计划的工地按实际砌块统计。
    pub fn placed_voxel_count(&self) -> usize {
        if let Some(left) = self.plan.remaining_materials() {
            return self.voxels.len() - left.iter().sum::<u32>() as usize;
        }
        self.voxels.iter().filter(|v| v.placed).count()
    }

    //等待临时梯子和脚手架都清理完才正式竣工。
    pub(crate) fn has_supports(&self) -> bool {
        self.scaffolds.iter().any(|s| s.built && !s.removed)
            || self.ladders.iter().any(|l| l.built && !l.removed)
    }

    //搭设中的通道尚未写入寻路网格，等待下一节落成再判定是否断路。
    pub(crate) fn building_access(&self) -> bool {
        self.ladders.iter().any(|l| !l.built && l.reserved_by.is_some())
            || self.scaffolds.iter().any(|s| !s.built && s.reserved_by.is_some())
    }

    //只统计已经搭好、尚未拆除的支架和临时木梯。
    pub fn active_support_counts(&self) -> (usize, usize) {
        let scaffolds = self.scaffolds.iter().filter(|s| s.built && !s.removed).count();
        let ladders = self.ladders.iter().filter(|l| l.built && !l.removed).count();
        (scaffolds, ladders)
    }

    pub fn placed_fixture_count(&self) -> usize {
        self.fixtures.iter().filter(|f| f.placed).count()
    }

    pub fn bounds_xz(&self) -> (IVec2, IVec2) {
        (
            IVec2::new(self.origin.x, self.origin.z),
            IVec2::new(self.origin.x + self.size.x - 1, self.origin.z + self.size.z - 1),
        )
    }

    pub fn center_world(&self) -> Vec3 {
        Vec3::new(
            self.origin.x as f32 + self.size.x as f32 * 0.5,
            self.origin.y as f32 + self.size.y as f32 * 0.5,
            self.origin.z as f32 + self.size.z as f32 * 0.5,
        )
    }
}

//灯具的点亮和熄灭条件。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum LampMode {
    #[default]
    None,
    WhenDark,
    AlwaysOn,
    ManualOff,
}

//陷阱接触后还要等合拢动作结束，炮台出膛后直接等待下一轮。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum GizmoPhase { Ready, Closing, Cooldown }

//机关在动作生效帧只结算一次，收势与冷却沿用同一开始时刻。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GizmoState {
    pub kind: sh_assets::defs::ResourceId,
    pub disposable: bool,
    pub reload_base: Option<sh_assets::defs::ResourceId>,
    pub started: Option<f32>,
    pub target: Option<u32>,
    pub yaw: f32,
    //出手后保留当前目标供下一轮比较，防御仅针对本次夹击。
    pub(crate) phase: GizmoPhase,
    pub(crate) response: crate::combat::defense::Response,
}

//结界的下一次脉冲随摆放实体保存，重新安装时再从头计时。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TitanWard {
    pub kind: sh_assets::defs::ResourceId,
    pub(crate) next_pulse: Option<f32>,
}

//放置在世界中的家具、门窗、装饰、箱柜或工坊实体
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PlacedFurniture {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_id: Option<std::num::NonZeroU32>,
    pub delivery: crate::installation::Delivery,
    pub should_restock: bool,
    pub owner: u8,
    pub id: u32,
    pub uri: String,
    pub cell: IVec3,
    pub pos: Vec3,
    pub yaw: f32,
    pub built: bool,
    pub blocks_walk: bool,
    pub building_id: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub quality: ItemQuality,
    pub maker: Option<u32>,
    pub owner_citizen: Option<u32>,
    pub occupant_citizen: Option<u32>,
    #[serde(default)]
    pub for_travelers: bool,
    #[serde(default)]
    pub priority_care: bool,
    pub locked: bool,
    pub gate_closed: Option<bool>,
    //可破坏的门窗、围墙与结界不占用炮台和陷阱名额。
    pub barrier_work_units: Option<u32>,
    pub titan_ward: Option<TitanWard>,
    pub hp: f32,
    pub max_hp: f32,
    pub storage: Option<ContainerStorage>,
    //生产进度随设备保存和同步，网络连接从安装位置重建。
    pub mechanical: Option<Box<crate::mechanical::Device>>,
    //可用次数随安装实物保存，动作参数从当前物品定义取值。
    #[serde(default)]
    pub max_ammo: u32,
    #[serde(default)]
    pub ammo: u32,
    #[serde(default)]
    pub siege_is_turret: bool,
    #[serde(default)]
    pub gizmo: Option<GizmoState>,
    //空底座沿用上轮弹药，首次安装时由玩家指定。
    #[serde(default)]
    pub last_load: Option<sh_assets::defs::ResourceId>,
    #[serde(default)]
    pub stall_cooldown_hours: f32,
    //泵和闸的开关及上次实际流量随家具一同搬迁和同步。
    #[serde(default)]
    pub water_device: crate::hydrology::DeviceState,
    pub extensions: [u8; 6],
    //表现目录与存档和联机定义一起校验，切换时只传递索引。
    pub visual_state: Option<u16>,
    pub pollination: Option<crate::farming::Pollination>,
    pub planter: Option<Box<crate::planters::Planter>>,
    pub activity: Option<Box<crate::activities::Activity>>,
    pub sculpture: Option<u16>,
    //充能和待拆解物品随家具同步，中断工人不会清除已投入的材料。
    pub device_action: Option<u16>,
    pub charge: u8,
    pub recycling: Option<sh_assets::defs::ResourceId>,
    #[serde(default)]
    pub lamp_mode: LampMode,
    //只有带火塘组件的家具才需要工人添柴或提供围坐位置。
    pub fire: crate::firepit::FireState,
    //按家具的床位组件判定能否入住、养伤和接待旅人。
    pub is_bed: bool,
    pub safety_point: bool,
    //场景宝箱与普通储物箱分开，后者才参与仓储调度。
    pub treasure: Option<crate::treasure::TreasureSource>,
}

impl PlacedFurniture {
    //地图自带的摆件和未开启的宝箱尚未交付给城镇。
    pub(crate) fn unclaimed(&self) -> bool {
        self.treasure.is_some() || self.delivery == crate::installation::Delivery::Landmark
    }

    //成品品质确定后同步门窗耐久和机关容量，搬迁与改装按原比例结转。
    pub fn refresh_quality(&mut self, catalog: &sh_assets::defs::ResourceCatalog) {
        let Some(id) = catalog.find(&self.uri) else { return };
        let meta = &catalog.get(id).meta;
        let factors = catalog.modifiers.for_item(id);
        let grade = self.quality as usize - 1;
        if let Some(spec) = &meta.furniture
            && let Some(base) = spec.barrier.map(|p| p.health)
                .or_else(|| spec.is_window.then_some(100.0)) {
            let max = base * factors.fixture_durability[grade];
            self.hp = max * (self.hp / self.max_hp).clamp(0.0, 1.0);
            self.max_hp = max;
        }
        if let Some(spec) = &meta.siege_gizmo {
            let max = Self::quality_ammo(spec.max_uses, factors.gizmo_ammo[grade]);
            if self.max_ammo != max {
                let ratio = if self.max_ammo == 0 { 1.0 } else { self.ammo as f32 / self.max_ammo as f32 };
                self.max_ammo = max;
                self.ammo = (max as f32 * ratio).round().min(max as f32) as u32;
            }
        }
    }

    //有限装填的机关最低保留一发容量。
    pub fn quality_ammo(base: u32, mult: f32) -> u32 {
        if base == 0 { 0 } else { (base as f32 * mult).round().max(1.0) as u32 }
    }

    //底座和可装填炮台已经核对过占地，只重建与武器相关的状态。
    fn set_gizmo(&mut self, def: &sh_assets::defs::ResourceDef) {
        self.siege_is_turret = def.meta.turret_base;
        self.gizmo = None;
        self.ammo = 0;
        self.max_ammo = 0;
        if let Some(sg) = &def.meta.siege_gizmo {
            self.max_ammo = sg.max_uses;
            self.ammo = self.max_ammo;
            self.siege_is_turret = sg.slot.is_turret;
            self.gizmo = Some(GizmoState {
                kind: def.id, disposable: sg.slot.disposable_limit.is_some(), reload_base: sg.reload_base,
                started: None, target: None, yaw: self.yaw,
                phase: GizmoPhase::Ready, response: Default::default(),
            });
            self.max_hp = sg.max_health;
            self.hp = self.max_hp;
        }
    }

    //换弹保留底座的实体编号、署名、品质、朝向和剩余耐久比例。
    pub(crate) fn change_gizmo(&mut self, def: &sh_assets::defs::ResourceDef, catalog: &sh_assets::defs::ResourceCatalog) {
        let health = self.hp / self.max_hp;
        self.last_load = self.gizmo.map(|g| g.kind);
        self.uri.clone_from(&def.uri);
        self.visual_state = None;
        self.set_gizmo(def);
        self.refresh_quality(catalog);
        self.hp = self.max_hp * health;
    }

    //整栋模板和单独摆放的设施共用物品定义。
    pub(crate) fn init_storage(&mut self, catalog: &sh_assets::defs::ResourceCatalog) {
        self.device_action = catalog.encounters.alterations.device(&self.uri).map(|(n, _)| n);
        let low = self.uri.split_once(':').map_or(self.uri.as_str(), |(_, name)| name).to_ascii_lowercase();
        if let Some(def) = catalog.find(&self.uri).map(|id| catalog.get(id)) {
            if def.meta.open_loot {
                self.treasure = Some(crate::treasure::TreasureSource::World);
                if let Some(data) = &catalog.vanilla
                    && let Some(health) = data.treasure.objects[&self.uri].health {
                    self.hp = health;
                    self.max_hp = health;
                }
                return;
            }
            self.is_bed = def.meta.furniture.as_ref().is_some_and(|spec| spec.is_bed);
            self.gate_closed = catalog.activities.refits.get(&self.uri)
                .filter(|rows| rows.iter().any(|o| o.door.is_some())).map(|_| false);
            self.priority_care = def.meta.furniture.as_ref().is_some_and(|spec| spec.priority_care);
            self.safety_point = def.meta.furniture.as_ref().is_some_and(|spec| spec.safety_point);
            if catalog.mechanical.contains_key(&def.id) {
                self.mechanical = Some(Box::new(crate::mechanical::Device::new(def.id)));
            }
            if let Some(door) = def.meta.furniture.as_ref().and_then(|spec| spec.barrier) {
                self.max_hp = door.health;
                self.hp = door.health;
                self.barrier_work_units = Some(door.work_units);
            }
            if let Some(ward) = &def.meta.titan_ward {
                self.max_hp = ward.durability.health;
                self.hp = self.max_hp;
                self.titan_ward = Some(TitanWard { kind: def.id, next_pulse: None });
            }
            if let Some(rule) = catalog.fuels.get(&def.id) {
                let mut st = ContainerStorage::new_with_flags(rule.capacity.into(), true, false, false);
                if let Some(filters) = catalog.fuel_filters.get(&def.id) {
                    st.filter_mask = filters.default_mask;
                }
                st.fuel = Some(Box::new(crate::storage::fuel::FuelBin::new(def.id)));
                self.storage = Some(st);
            } else if let Some(spec) = def.meta.storage.as_ref() {
                let mut st = ContainerStorage::new_with_flags(spec.capacity, spec.is_input_bin, spec.is_output_box, spec.single_filter);
                st.filter_list = spec.filter_list;
                st.limit_all = spec.limit_all;
                st.is_pet_bowl = spec.is_pet_bowl;
                if spec.default_filters.is_some() { st.categories.clone_from(&spec.default_filters); }
                self.storage = Some(st);
            }
            if def.meta.siege_gizmo.is_some() || def.meta.turret_base { self.set_gizmo(def); }
            self.refresh_quality(catalog);
        }
        self.fire = crate::firepit::FireState::from_entity(catalog, &self.uri);
        if let Some(lamp) = catalog.find(&self.uri).and_then(|id| catalog.get(id).meta.lamp.as_ref()) {
            self.lamp_mode = if lamp.is_firepit || lamp.light_policy == "always_on" {
                LampMode::AlwaysOn
            } else if lamp.light_policy == "manual" {
                LampMode::ManualOff
            } else {
                LampMode::WhenDark
            };
        } else if self.is_fire_source() {
            self.lamp_mode = LampMode::AlwaysOn;
        } else if low.contains("lamp") || low.contains("lantern") || low.contains("torch") || low.contains("candle") {
            self.lamp_mode = LampMode::WhenDark;
        }
    }

    //只检查命名空间之后的物品名，防止 stonehearth 前缀命中炉火。
    pub fn is_fire_source(&self) -> bool {
        let name = self.uri.split_once(':').map_or(self.uri.as_str(), |(_, name)| name);
        self.fire.is_pit() || name.contains("firepit") || name.contains("hearth") || name.contains("brazier")
    }

    //自动灯在夜间、暗天及有顶的室内点亮，火塘仍以实际燃烧状态为准。
    #[inline]
    pub fn is_lamp_lit(&self, is_dark: bool, terrain: &crate::VoxelWorld) -> bool {
        if self.fire.is_pit() { return self.built && self.fire.is_lit(); }
        self.built
            && match self.lamp_mode {
                LampMode::AlwaysOn => true,
                LampMode::WhenDark => is_dark || terrain.has_roof(self.cell),
                LampMode::None | LampMode::ManualOff => false,
            }
    }

    //操作区和台面都依赖工位所属家具的区域原点。
    pub(crate) fn workshop_spec<'a>(&self, catalog: &'a sh_assets::defs::ResourceCatalog) -> Option<(&'a FurnitureSpec, &'a WorkshopSpec)> {
        let spec = self.shape(catalog)?;
        Some((spec, spec.workshop.as_ref()?))
    }

    //台面落点跟随实体挂点和摆放角度，模型自身的美术转向不参与计算。
    pub fn work_surface(&self, catalog: &sh_assets::defs::ResourceCatalog) -> Vec3 {
        let Some((spec, bench)) = self.workshop_spec(catalog) else { return self.pos + Vec3::Y };
        spec.fixture_position(self.pos, self.yaw)
            + glam::Quat::from_rotation_y(self.yaw) * bench.drop_offset.unwrap_or(Vec3::Y)
    }

    //按家具朝向旋转局部方向和相对锚点的偏移。
    pub fn rotate_offset(&self, p: IVec3) -> IVec3 {
        let turns = (self.yaw / std::f32::consts::FRAC_PI_2).round() as i32;
        match turns.rem_euclid(4) {
            1 => IVec3::new(p.z, p.y, -p.x),
            2 => IVec3::new(-p.x, p.y, -p.z),
            3 => IVec3::new(-p.z, p.y, p.x),
            _ => p,
        }
    }

    //机关由物品组件和放置标签共同识别。
    #[inline]
    pub fn is_siege_gizmo(&self) -> bool {
        self.gizmo.is_some()
    }

    //机关在整段动作和冷却期间保持占用，避免搬运或补给中断动作。
    pub fn gizmo_in_action(&self) -> bool {
        self.gizmo.is_some_and(|g| g.started.is_some())
    }

    //可供敌人攻击并由工程师维护的防御设施。
    pub fn is_repairable(&self) -> bool {
        self.barrier_work_units.is_some() || self.titan_ward.is_some() || self.is_siege_gizmo()
    }

    //需要装填弹药的炮台不能通过普通维修恢复次数。
    pub(crate) fn ammo_serviced(&self) -> bool {
        self.ammo >= self.max_ammo || self.gizmo.is_some_and(|g| g.reload_base.is_some() || g.disposable)
    }

    //普通机关耗尽时不受常规补给门槛限制。
    #[inline]
    pub(crate) fn needs_refill(&self, threshold: u32) -> bool {
        self.is_siege_gizmo() && !self.ammo_serviced()
            && (self.ammo == 0 || self.max_ammo.saturating_sub(self.ammo) >= threshold)
    }

    //一次性机关仍能被敌人攻击，但工程师不接维修或补给任务。
    #[inline]
    pub fn needs_engineer_service(&self, threshold: u32) -> bool {
        self.built && self.hp > 0.0 && !self.should_restock && !self.gizmo.is_some_and(|g| g.disposable)
            && ((self.is_repairable() && self.hp < self.max_hp) || self.needs_refill(threshold))
    }

    #[inline]
    pub fn is_market_stall(&self) -> bool {
        self.uri.to_ascii_lowercase().contains("market_stall")
    }

    //用蓝图位置初始化家具实体。
    pub fn new(
        id: u32,
        uri: String,
        cell: IVec3,
        yaw: f32,
        built: bool,
        blocks_walk: bool,
        building_id: Option<u32>,
    ) -> Self {
        Self {
            id,
            delivery: Default::default(),
            should_restock: false,
            owner: 0,
            uri,
            cell,
            pos: Vec3::new(cell.x as f32 + 0.5, cell.y as f32, cell.z as f32 + 0.5),
            yaw,
            built,
            blocks_walk,
            building_id,
            reserved_by: None,
            quality: ItemQuality::Normal,
            maker: None,
            component_id: None,
            owner_citizen: None,
            occupant_citizen: None,
            for_travelers: false,
            priority_care: false,
            locked: false,
            barrier_work_units: None,
            titan_ward: None,
            mechanical: None,
            hp: 100.0,
            max_hp: 100.0,
            storage: None,
            max_ammo: 0,
            ammo: 0,
            siege_is_turret: false,
            gizmo: None,
            last_load: None,
            stall_cooldown_hours: 0.0,
            water_device: Default::default(),
            extensions: [0; 6],
            gate_closed: None,
            visual_state: None,
            pollination: None,
            planter: None,
            activity: None,
            sculpture: None,
            device_action: None,
            charge: 0,
            recycling: None,
            lamp_mode: LampMode::None,
            fire: crate::firepit::FireState::None,
            is_bed: false,
            safety_point: false,
            treasure: None,
        }
    }
}

//居民执行的清障、建造与脚手架工序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum BuildWorkKind {
    BuildLadder { site_id: u32, idx: usize },
    BuildScaffold { site_id: u32, idx: usize },
    BuildVoxel { site_id: u32, idx: usize },
    DigFoundation { site_id: u32, idx: usize },
    PlaceSiteFixture { site_id: u32, idx: usize },
    TeardownScaffold { site_id: u32, idx: usize },
    TeardownLadder { site_id: u32, idx: usize },
    BuildStandaloneFurniture { furn_id: u32 },
    BuildStandaloneLadder { ladder_id: u32, segment: usize },
    TeardownStandaloneLadder { ladder_id: u32, segment: usize },
    ClearSiteItem { site_id: u32, item_id: u32 },
}
