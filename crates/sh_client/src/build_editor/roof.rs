use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3};
use sh_assets::AssetDatabase;
use sh_assets::building_template::{BrushCache, BuildVoxelKind, WallView};

use super::draft::{BuildingDraft, DraftVoxel};

mod compose;
pub(super) use compose::compose;

pub use sh_assets::building_template::design::{RoofConfig, RoofStyle};

//保留屋顶原轮廓、挑檐和局部修改，供重新计算坡面及保存设计。
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Roof {
    pub structure: u32,
    pub brush_turns: u8,
    pub flat_brush: bool,
    //按水平位置保存手工换瓦和天窗开口，重新求坡高后贴回新的屋面。
    pub edits: HashMap<IVec2, Option<DraftVoxel>>,
    //山墙和雉堞同一列可能有多个高度，按三维格子保留涂色和开口。
    pub wall_edits: HashMap<IVec3, Option<DraftVoxel>>,
    pub cells: HashSet<IVec2>,
    pub y: i32,
    pub(super) cfg: RoofConfig,
    pub(super) walls: String,
    pub(super) columns: String,
    pub(super) tiles: String,
}

impl Roof {
    //瓦随坡高移动，山墙开口只对同高度的填充墙生效。
    pub fn record_edit(&mut self, pos: IVec3, cell: &DraftVoxel, paint: bool) {
        let value = paint.then(|| cell.clone());
        match cell.kind {
            BuildVoxelKind::Roof if self.flat_brush && pos.y > self.y => { self.wall_edits.insert(pos, value); }
            BuildVoxelKind::Roof => { self.edits.insert(IVec2::new(pos.x, pos.z), value); }
            BuildVoxelKind::Wall | BuildVoxelKind::Column => { self.wall_edits.insert(pos, value); }
            _ => {}
        }
    }

    //坡高和遮挡更新都按四条檐边实际伸出的距离计算。
    fn footprint(&self) -> impl Iterator<Item = IVec2> + '_ {
        self.cfg.footprint(&self.cells)
    }

    //判断轮廓格是否处于山墙边界并求朝外法线，凹角按缺失的对角格确定柱向。
    fn gable_normal(&self, p: IVec2) -> IVec2 {
        let mut normal = IVec2::ZERO;
        let mut missing = IVec2::ZERO;
        for dir in [-IVec2::X, IVec2::X, -IVec2::Y, IVec2::Y] {
            if !self.cells.contains(&(p + dir)) {
                normal += dir;
                if missing == IVec2::ZERO { missing = dir; }
            }
        }
        if normal != IVec2::ZERO { return normal; }
        if missing != IVec2::ZERO { return missing; }
        for diagonal in [IVec2::ONE, -IVec2::ONE, IVec2::new(1, -1), IVec2::new(-1, 1)] {
            if !self.cells.contains(&(p + diagonal)) { return diagonal; }
        }
        IVec2::ZERO
    }

    //以墙线为边界扩出挑檐。推拉分段墙后仍能沿凹角计算坡高。
    pub(super) fn shape(&self, brushes: &mut BrushCache, assets: &AssetDatabase) -> HashMap<IVec3, DraftVoxel> {
        self.shape_with_tops(brushes, assets).0
    }

    //同时记录每列原始瓦顶高度，供相交屋面在保留天窗的同时裁去低处重叠瓦片。
    fn shape_with_tops(&self, brushes: &mut BrushCache, assets: &AssetDatabase)
        -> (HashMap<IVec3, DraftVoxel>, HashMap<IVec2, i32>)
    {
        let mut stamp = HashMap::new();
        let mut tops = HashMap::new();
        let cfg = &self.cfg;
        let surface = brushes.roof_surface(&self.tiles, cfg, self.brush_turns, &self.cells);
        let origin = surface.rise.keys().copied().fold(IVec2::MAX, IVec2::min);
        let tile = assets.brushes.material_for_brush(&self.tiles, BuildVoxelKind::Roof);
        let wall = assets.brushes.material_for_brush(&self.walls, BuildVoxelKind::Wall);
        let column = assets.brushes.material_for_brush(&self.columns, BuildVoxelKind::Column);
        let dirs = [-IVec2::X, IVec2::X, -IVec2::Y, IVec2::Y];
        for (pos, color) in surface.tiles {
            let p = IVec2::new(pos.x, pos.z);
            let tile_pos = pos + IVec3::Y * self.y;
            tops.entry(p).and_modify(|top: &mut i32| *top = (*top).max(tile_pos.y)).or_insert(tile_pos.y);
            let detail = self.flat_brush && pos.y > 0;
            let edit = if detail { None } else { self.edits.get(&p) };
            match edit {
                Some(Some(v)) => { stamp.insert(tile_pos, v.clone()); }
                Some(None) => {}
                None => {
                    stamp.insert(tile_pos, DraftVoxel {
                        structure: self.structure, color, mat: tile, kind: BuildVoxelKind::Roof,
                        wall: WallView::default(), brush: self.tiles.clone(),
                    });
                }
            }
            //手选雉堞样式用于普通瓦材。城堡画刷自带完整垛口和射孔。
            if !self.flat_brush && cfg.style == RoofStyle::Crenellated && !matches!(edit, Some(None))
                && (p.x + p.y) & 1 == 0
                && dirs.iter().any(|&d| !surface.rise.contains_key(&(p + d))) {
                let color = brushes.sample_color(&assets.vfs, &assets.registry, &self.walls, p.x, 0, p.y, [0.42, 0.42, 0.44]);
                stamp.insert(tile_pos + IVec3::Y, DraftVoxel {
                    structure: self.structure,
                    color, mat: wall, kind: BuildVoxelKind::Wall, wall: WallView::default(), brush: self.walls.clone(),
                });
            }
        }
        if !cfg.drop_walls || self.flat_brush { return (stamp, tops); }
        for &p in &self.cells {
            let Some(&rise) = surface.rise.get(&p) else { continue };
            if rise <= 0 { continue; }
            let base = IVec3::new(p.x, self.y, p.y);
            let uv = p - origin;
            let normal = self.gable_normal(p);
            if normal != IVec2::ZERO {
                let (kind, mat, brush) = if normal.x != 0 && normal.y != 0 {
                    (BuildVoxelKind::Column, column, &self.columns)
                } else {
                    (BuildVoxelKind::Wall, wall, &self.walls)
                };
                let u = if normal.x != 0 { uv.y } else { uv.x };
                for y in 0..rise {
                    let color = brushes.sample_color(&assets.vfs, &assets.registry, brush, u, y, 0, [0.38, 0.30, 0.22]);
                    stamp.insert(base + IVec3::Y * y, DraftVoxel {
                        structure: self.structure,
                        color, mat, kind, brush: brush.clone(),
                        wall: WallView::new(IVec3::new(normal.x, 0, normal.y), false),
                    });
                }
            }
        }
        (stamp, tops)
    }

    //还原门窗背后的漆色。未单独粉刷的墙格随整片山墙的画刷变化。
    pub(super) fn uncover_wall(&mut self, pos: IVec3, cell: &DraftVoxel, previous: Option<&Roof>) {
        let previous = previous.unwrap_or(self);
        let base = if cell.kind == BuildVoxelKind::Column { &previous.columns } else { &previous.walls };
        if cell.brush == *base {
            self.wall_edits.remove(&pos);
        } else {
            self.wall_edits.insert(pos, Some(cell.clone()));
        }
    }

    //移动和旋转同时更新原轮廓、手涂瓦片和山墙洞口。
    pub fn transform(&mut self, t: sh_assets::building_template::GridTransform) {
        self.cells = self.cells.drain().map(|p| t.flat(p)).collect();
        self.edits = self.edits.drain().map(|(p, mut edit)| {
            if let Some(v) = &mut edit { v.wall = t.view(v.wall); }
            (t.flat(p), edit)
        }).collect();
        self.wall_edits = self.wall_edits.drain().map(|(p, mut edit)| {
            if let Some(v) = &mut edit { v.wall = t.view(v.wall); }
            (t.point(p), edit)
        }).collect();
        t.roof(&mut self.y, &mut self.brush_turns, &mut self.cfg);
    }

    //分层处理山墙和高出台面的垛口或横梁，局部挖孔不影响同列的底层。
    pub(super) fn finish_details(&self, mut stamp: HashMap<IVec3, DraftVoxel>) -> HashMap<IVec3, DraftVoxel> {
        for (pos, edit) in &self.wall_edits {
            let Some(wall) = stamp.get_mut(pos).filter(|v| matches!(v.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column)
                || self.flat_brush && pos.y > self.y && v.kind == BuildVoxelKind::Roof) else { continue };
            if let Some(paint) = edit {
                wall.color = paint.color;
                wall.mat = paint.mat;
                wall.brush.clone_from(&paint.brush);
            } else {
                stamp.remove(pos);
            }
        }
        stamp
    }
}

//房间和自动封顶共用一次撤销，单独绘制时由屋顶工具保存撤销起点。
#[allow(clippy::too_many_arguments)]
pub fn apply_roof_stroke(
    draft: &mut BuildingDraft,
    brushes: &mut BrushCache,
    assets: &AssetDatabase,
    min_xz: IVec2,
    max_xz: IVec2,
    base_y: i32,
    wall_brush: &str,
    column_brush: &str,
    roof_brush: &str,
    terrain: &sh_sim::VoxelWorld,
) -> Result<(), &'static str> {
    let cells = (min_xz.y..=max_xz.y).flat_map(|z| (min_xz.x..=max_xz.x).map(move |x| IVec2::new(x, z))).collect();
    let mut roof = Roof {
        structure: draft.next_structure(), edits: HashMap::new(), wall_edits: HashMap::new(),
        cells, y: base_y, cfg: draft.roof_cfg.clone(),
        brush_turns: 0, flat_brush: assets.brushes.is_flat_roof(roof_brush),
        walls: wall_brush.into(), columns: column_brush.into(), tiles: roof_brush.into(),
    };
    let mut next = draft.snapshot();
    if let Some(previous) = next.roofs.iter_mut().find(|r| r.y == base_y && r.cells == roof.cells) {
        //原位重绘保留模板里的遮挡顺序，避免将被遮住的屋面提到其他屋面上。
        roof.structure = previous.structure;
        roof.brush_turns = previous.brush_turns;
        roof.edits = std::mem::take(&mut previous.edits);
        roof.wall_edits = std::mem::take(&mut previous.wall_edits);
        *previous = roof;
    } else {
        next.roofs.push(roof);
    }
    next.reflow_fixtures(draft, brushes, assets, terrain)?;
    let removed = draft.fixtures.len() - next.fixtures.len();
    draft.layout = next.layout;
    draft.voxels = next.voxels;
    draft.roofs = next.roofs;
    draft.fixtures = next.fixtures;
    if removed > 0 {
        draft.selected_fixtures.clear();
        draft.feedback = Some(lang::trf("client.build_editor.yes_parts_have_removed_sketch", &[format_args!("{removed}")]));
    }
    draft.mesh_dirty = true;
    Ok(())
}
