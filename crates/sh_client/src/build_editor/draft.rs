use sh_assets::i18n as lang;
use std::collections::{BTreeSet, HashMap};

use glam::IVec3;
use sh_assets::building_template::{
    BlockKind, BlueprintFixture, BlueprintVoxel, BuildMaterial, BuildVoxelKind, CompiledBlueprint, TemplateMeta,
};

use super::layout::Layout;
use super::roof::{Roof, RoofConfig};

const MAX_UNDO_HISTORY: usize = 32;

pub use sh_assets::building_template::design::DraftVoxel;

//保留同一次落笔的轮廓、实体和配件，供撤销及拖动预览使用。
#[derive(Debug, Clone)]
pub(super) struct DraftSnapshot {
    pub(super) layout: Layout,
    pub(super) base_ground_y: Option<i32>,
    pub(super) voxels: HashMap<IVec3, DraftVoxel>,
    pub(super) fixtures: Vec<BlueprintFixture>,
    pub(super) roofs: Vec<Roof>,
    pub(super) floor_offset: i32,
}

//多层建筑草图和正在编辑的选区。
#[derive(Debug, Clone)]
pub struct BuildingDraft {
    pub template_name: String,
    pub base_ground_y: Option<i32>,
    pub floor_offset: i32,
    pub voxels: HashMap<IVec3, DraftVoxel>,
    pub fixtures: Vec<BlueprintFixture>,
    pub(super) roofs: Vec<Roof>,
    pub roof_cfg: RoofConfig,
    pub selected_structure: Option<u32>,
    //下标与当前草图的配件顺序对应，按倒序删除不会影响尚待处理的配件。
    pub selected_fixtures: BTreeSet<usize>,
    pub fixture_conflicts: Option<BTreeSet<usize>>,
    pub(super) layout: Layout,
    pub(super) selected_walls: Vec<usize>,
    pub(super) block_faces: HashMap<u32, super::blocks::BlockFace>,
    //以墙段为主选时存全部整件，否则只存主选之外的整件。
    pub(super) selected_others: Vec<u32>,
    pub portal_uri: String,
    pub portal_tab: u8,
    pub fixture_quality: Option<u8>,
    pub block_kind: BlockKind,
    pub wall_facing: Option<IVec3>,
    pub block_height: i32,
    pub stairs_hollow: bool,
    pub stairs_facing: IVec3,
    pub hide_roof: bool,
    pub(super) view: (crate::terrain_vision::BuildingVision, glam::IVec2),
    pub mesh_dirty: bool,
    pub revision: u64,
    pub feedback: Option<String>,
    pub unsupported: Vec<IVec3>,
    undo_stack: Vec<(String, DraftSnapshot)>,
    redo_stack: Vec<(String, DraftSnapshot)>,
}

impl Default for BuildingDraft {
    fn default() -> Self {
        Self {
            template_name: lang::tr("client.build_editor.new_construction").to_string(),
            base_ground_y: None,
            floor_offset: 0,
            voxels: HashMap::new(),
            fixtures: Vec::new(),
            roofs: Vec::new(),
            fixture_quality: None,
            roof_cfg: RoofConfig::default(),
            selected_structure: None,
            selected_fixtures: BTreeSet::new(),
            fixture_conflicts: None,
            layout: Layout::default(),
            selected_walls: Vec::new(),
            block_faces: HashMap::new(),
            selected_others: Vec::new(),
            portal_uri: String::new(),
            portal_tab: 0,
            block_kind: BlockKind::Solid,
            wall_facing: None,
            block_height: 1,
            stairs_hollow: false,
            stairs_facing: IVec3::X,
            hide_roof: false,
            view: Default::default(),
            mesh_dirty: false,
            revision: 0,
            feedback: None,
            unsupported: Vec::new(),
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
        }
    }
}

impl BuildingDraft {
    //每次绘制分配一个结构号。撤销后顶面的编号也不能和可见体素冲突。
    pub(super) fn next_structure(&self) -> u32 {
        self.voxels.values().map(|v| v.structure).chain(self.roofs.iter().map(|r| r.structure))
            .chain(self.layout.portal_fill.values().map(|v| v.structure))
            .chain(self.layout.tiles.values().copied()).chain(self.layout.walls.iter().map(|w| w.owner))
            .chain(self.layout.stairs.keys().copied())
            .max().unwrap_or(0) + 1
    }

    //门窗和楼梯的切口也要记录到所属屋顶，避免屋顶重算时堵住开口。
    pub(super) fn cut_voxel(&mut self, cell: IVec3) {
        if let Some(voxel) = self.voxels.remove(&cell)
            && let Some(roof) = self.roofs.iter_mut().find(|r| r.structure == voxel.structure)
        {
            roof.record_edit(cell, &voxel, false);
        }
    }

    //先回填被挖孔范围碰到的门窗，再只挖掉选中的墙格或楼板。
    pub fn erase_box_3d(&mut self, min_p: IVec3, max_p: IVec3, terrain: &sh_sim::VoxelWorld, assets: &sh_assets::AssetDatabase,
        cache: &mut sh_assets::building_template::BrushCache)
        -> Result<bool, &'static str> {
        let catalog = &assets.resources;
        let lo = min_p.min(max_p);
        let hi = min_p.max(max_p);
        let ceiling = self.ceiling();
        let inside = |p: IVec3| p.cmpge(lo).all() && p.cmple(hi).all();
        let mut next = self.preview_copy();
        next.select_part(None);
        for (index, f) in self.fixtures.iter().enumerate().rev() {
            if !self.visible_fixture(f, ceiling) { continue; }
            let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
                .ok_or(lang::tr("client.build_editor.lack_positioning_data_accessories"))?;
            let cuts = spec.fixture_cells(f.rotation_deg).any(|d| inside(f.local_pos + d));
            let loses_support = !(f.wall_mounted && spec.portal_cut.is_some())
                && spec.fixture_support(f.rotation_deg, f.support_normal()).any(|d| {
                    let p = f.local_pos + d;
                    inside(p) && self.voxels.get(&p).is_some_and(|v| self.visible_voxel(p, v, ceiling))
                });
            if cuts || loses_support { next.detach_fixture(index, catalog)?; }
        }
        let selected: Vec<_> = next.voxels.iter().filter(|(p, v)|
            inside(**p) && next.visible_voxel(**p, v, ceiling)).map(|(&p, _)| p).collect();
        if selected.is_empty() && next.fixtures.len() == self.fixtures.len() { return Ok(false); }
        //开孔和向内削减采用相同的连通规则，先收集构件以免切空后丢失原分类。
        let changed: BTreeSet<_> = selected.iter().map(|p| next.voxels[p].structure).collect();
        let blocks: Vec<_> = changed.into_iter().filter_map(|id| next.block_kind_for(id).map(|kind| (id, kind))).collect();
        for p in selected { next.cut_voxel(p); }
        for (id, kind) in blocks { next.regroup_blocks(id, kind); }
        next.reflow_preview(self, cache, assets, terrain)?;
        super::check_geometry(&next.voxels, &next.fixtures, terrain, catalog)?;
        if next.voxels.is_empty() { next.roofs.clear(); next.layout = Layout::default(); next.base_ground_y = None; }
        self.accept_preview(next);
        Ok(true)
    }

    //草图是否还有可施工实体。
    pub fn is_empty(&self) -> bool {
        self.voxels.is_empty() && self.fixtures.is_empty()
    }

    //以首层地面和当前楼层偏移定位画笔。
    pub fn active_y(&self, fallback_surface_y: i32) -> i32 {
        let base = self.base_ground_y.unwrap_or(fallback_surface_y);
        base + self.floor_offset
    }

    //切换草图顶面与上层房间的显示。
    pub fn toggle_hide_roof(&mut self) {
        self.hide_roof = !self.hide_roof;
        if self.hide_roof && !self.selected_fixtures.is_empty() {
            let ceiling = self.ceiling();
            let mut selected = std::mem::take(&mut self.selected_fixtures);
            selected.retain(|&i| self.visible_fixture(&self.fixtures[i], ceiling));
            self.selected_fixtures = selected;
            self.feedback = self.selection_hint();
        }
        self.mesh_dirty = true;
    }

    //第一次落笔时固定首层地面。
    pub fn ensure_base_ground_y(&mut self, surface_y: i32) -> i32 {
        *self.base_ground_y.get_or_insert(surface_y)
    }

    //在每次落笔前保存快照并释放原选区。
    pub fn push_undo(&mut self) {
        self.select_part(None);
        self.unsupported.clear();
        self.feedback = None;
        self.record_edit();
    }

    //确认改名时保留选区，一次文字编辑只占用一次撤销。
    pub fn rename(&mut self, name: &str) {
        self.record_edit();
        self.template_name = name.to_owned();
    }

    //名称与构件一起回退，拖动预览仍只复制几何数据。
    pub(super) fn record_edit(&mut self) {
        self.revision = self.revision.wrapping_add(1);
        if self.undo_stack.len() >= MAX_UNDO_HISTORY {
            self.undo_stack.remove(0);
        }
        self.undo_stack.push((self.template_name.clone(), self.snapshot()));
        self.redo_stack.clear();
    }

    //复杂推拉先在快照中完成，遇到碰撞时保留原草图。
    pub(super) fn snapshot(&self) -> DraftSnapshot {
        DraftSnapshot {
            layout: self.layout.clone(),
            base_ground_y: self.base_ground_y,
            voxels: self.voxels.clone(),
            fixtures: self.fixtures.clone(),
            roofs: self.roofs.clone(),
            floor_offset: self.floor_offset,
        }
    }

    //把同一次变形涉及的上下层和配件作为一个撤销步骤。
    pub(super) fn commit_change(&mut self, next: DraftSnapshot, id: u32) {
        self.push_undo();
        //承托变化会移除配件，旧下标不能再用来操作后面的家具。
        if next.fixtures.len() < self.fixtures.len() { self.selected_fixtures.clear(); }
        self.base_ground_y = next.base_ground_y;
        self.layout = next.layout;
        self.voxels = next.voxels;
        self.fixtures = next.fixtures;
        self.roofs = next.roofs;
        self.floor_offset = next.floor_offset;
        self.selected_structure = Some(id);
        self.mesh_dirty = true;
    }

    //只复制可编辑数据。拖动预览不复制已经保存的撤销历史。
    pub fn preview_copy(&self) -> Self {
        self.preview_from(self.snapshot())
    }

    //转向时直接接收已重排的结构，再处理选区里没有随结构移动的配件。
    pub(super) fn preview_from(&self, next: DraftSnapshot) -> Self {
        Self {
            base_ground_y: next.base_ground_y, floor_offset: next.floor_offset,
            voxels: next.voxels, fixtures: next.fixtures, roofs: next.roofs,
            layout: next.layout, selected_walls: self.selected_walls.clone(),
            block_faces: self.block_faces.clone(),
            selected_others: self.selected_others.clone(),
            selected_structure: self.selected_structure, hide_roof: self.hide_roof, view: self.view,
            selected_fixtures: self.selected_fixtures.clone(), fixture_quality: self.fixture_quality,
            fixture_conflicts: self.fixture_conflicts.clone(),
            portal_uri: self.portal_uri.clone(), portal_tab: self.portal_tab,
            roof_cfg: self.roof_cfg.clone(), block_height: self.block_height, block_kind: self.block_kind,
            wall_facing: self.wall_facing,
            stairs_hollow: self.stairs_hollow, stairs_facing: self.stairs_facing, ..Self::default()
        }
    }

    //松开鼠标只记录一次初始草图，直接接收预览结果。
    pub fn accept_preview(&mut self, preview: Self) {
        self.push_undo();
        self.base_ground_y = preview.base_ground_y;
        self.layout = preview.layout;
        self.voxels = preview.voxels;
        self.roofs = preview.roofs;
        self.fixtures = preview.fixtures;
        self.selected_walls = preview.selected_walls;
        self.block_faces = preview.block_faces;
        self.selected_others = preview.selected_others;
        self.selected_structure = preview.selected_structure;
        self.selected_fixtures = preview.selected_fixtures;
        self.floor_offset = preview.floor_offset;
        self.roof_cfg = preview.roof_cfg;
        self.feedback = preview.feedback;
        self.mesh_dirty = true;
    }

    //判断能否回到上一步。
    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    //判断是否还有被撤销的操作。
    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    //没有历史时保留选区和支撑提示。
    pub fn undo(&mut self) -> bool {
        let Some(prev) = self.undo_stack.pop() else { return false; };
        let current = self.exchange_design(prev);
        self.redo_stack.push(current);
        true
    }

    //重做使用撤销时保存的完整设计。
    pub fn redo(&mut self) -> bool {
        let Some(next) = self.redo_stack.pop() else { return false; };
        let current = self.exchange_design(next);
        self.undo_stack.push(current);
        true
    }

    //交换快照中的容器，撤销和重做不复制整栋建筑。
    fn exchange_design(&mut self, (mut name, mut next): (String, DraftSnapshot)) -> (String, DraftSnapshot) {
        use std::mem::swap;
        self.select_part(None);
        self.unsupported.clear();
        self.feedback = None;
        swap(&mut self.template_name, &mut name);
        swap(&mut self.layout, &mut next.layout);
        swap(&mut self.voxels, &mut next.voxels);
        swap(&mut self.fixtures, &mut next.fixtures);
        swap(&mut self.roofs, &mut next.roofs);
        swap(&mut self.floor_offset, &mut next.floor_offset);
        swap(&mut self.base_ground_y, &mut next.base_ground_y);
        if self.voxels.is_empty() { self.base_ground_y = None; }
        self.revision = self.revision.wrapping_add(1);
        self.mesh_dirty = true;
        (name, next)
    }

    //交付成功后结束当前设计，撤销不能把已经落地的建筑叠回草图。
    pub fn finish_design(&mut self) {
        self.fixture_conflicts = None;
        self.undo_stack.clear();
        self.redo_stack.clear();
        self.select_part(None);
        self.unsupported.clear();
        self.feedback = None;
        self.revision = self.revision.wrapping_add(1);
        self.clear_geometry();
        self.template_name = lang::tr("client.build_editor.new_construction").into();
    }

    //新建可以整步撤销，清空则保留当前设计名称。
    pub fn clear(&mut self, new_design: bool) {
        if !self.is_empty() || new_design {
            self.push_undo();
        }
        if new_design { self.template_name = lang::tr("client.build_editor.new_construction").into(); }
        self.clear_geometry();
    }

    //清除结构与轮廓并回到首层。
    fn clear_geometry(&mut self) {
        self.layout = Layout::default();
        self.voxels.clear();
        self.fixtures.clear();
        self.roofs.clear();
        self.base_ground_y = None;
        self.floor_offset = 0;
        self.mesh_dirty = true;
    }

    //设计器和编译器共用同一组包含外伸配件的起点和长宽高。
    pub fn bounds(&self, catalog: &sh_assets::defs::ResourceCatalog) -> Option<(IVec3, IVec3)> {
        if self.is_empty() {
            return None;
        }
        let mut min_p = IVec3::splat(i32::MAX);
        let mut max_p = IVec3::splat(i32::MIN);
        for &p in self.voxels.keys() {
            min_p = min_p.min(p);
            max_p = max_p.max(p);
        }
        //独立配件和挑出墙外的装饰也计入框选、旋转与模板落点的范围。
        for f in &self.fixtures {
            let spec = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref());
            let (lo, hi) = spec.map_or((IVec3::ZERO, IVec3::ONE), |s| s.fixture_bounds(f.rotation_deg));
            min_p = min_p.min(f.local_pos + lo);
            max_p = max_p.max(f.local_pos + hi - IVec3::ONE);
        }
        let size = (max_p - min_p) + IVec3::ONE;
        Some((min_p, size))
    }

    //编译多层草图，保留构件编号、配件和世界落点。
    pub fn compile(&self, world: &sh_sim::GameWorld) -> Option<(IVec3, CompiledBlueprint)> {
        let (min_p, size) = self.bounds(&world.resources)?;
        let cx = min_p.x + size.x / 2;
        let cz = min_p.z + size.z / 2;
        let surf_y = world.terrain.surface_y(cx, cz).unwrap_or(min_p.y);
        let sunk_floor = !self.voxels.is_empty() && min_p.y <= surf_y;
        let origin_shift = min_p;
        let walls = self.blueprint_walls();

        let mut voxels: Vec<BlueprintVoxel> = self
            .voxels
            .iter()
            .map(|(&wp, dv)| BlueprintVoxel {
                structure: if matches!(dv.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column) {
                    walls.get(&(dv.structure, wp.x, wp.z)).copied().unwrap_or(dv.structure)
                } else { dv.structure },
                local: wp - origin_shift,
                color: dv.color,
                kind: dv.kind,
                mat: dv.mat,
                wall: dv.wall,
            })
            .collect();
        voxels.sort_by_key(|v| (v.local.y, v.local.z, v.local.x));

        let fixtures: Vec<BlueprintFixture> = self
            .fixtures
            .iter()
            .map(|f| BlueprintFixture {
                quality: f.quality,
                uri: f.uri.clone(),
                local_pos: f.local_pos - origin_shift,
                rotation_deg: f.rotation_deg,
                wall_mounted: f.wall_mounted,
            })
            .collect();

        let material_voxels = BuildMaterial::counts(voxels.iter().map(|v| v.mat));
        let name = if self.template_name.trim().is_empty() {
            if self.voxels.is_empty() { lang::trf("client.build_editor.spare_parts_set_items", &[format_args!("{}", self.fixtures.len())]) }
            else { lang::trf("client.build_editor.complex_construction", &[format_args!("{}", size.x), format_args!("{}", size.z), format_args!("{}", size.y)]) }
        } else {
            self.template_name.trim().to_string()
        };
        let bp = CompiledBlueprint {
            design: Some(self.compile_design(origin_shift, &voxels)),
            id: "building2_draft".to_string(),
            display_name: name,
            preview_png: None,
            size,
            sunk_floor,
            voxels,
            fixtures,
            material_voxels,
            meta: TemplateMeta {
                required_kingdom: None,
                required_city_tier: 1,
                required_job: None,
                category_key: "custom".to_string(),
                category_ordinal: 99,
                mod_name: lang::tr("client.build_editor.custom_templates").to_string(),
                is_custom: true,
                file_stem: None,
                fixture_conflicts: Vec::new(),
            },
        };
        Some((origin_shift, bp))
    }
}
