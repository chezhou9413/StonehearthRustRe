use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind, WallView, stairs::{StairShape, StairStyle}}};
use std::collections::HashSet;
use super::draft::{BuildingDraft, DraftVoxel};

pub(super) use sh_assets::building_template::design::Flight;

impl BuildingDraft {
    //读取选中楼梯的方向和样式，供箭头及纸面选项使用。
    pub fn selected_stairs(&self) -> Option<StairShape> {
        if self.selection_count() != 1 { return None; }
        self.layout.stairs.get(&self.selected_structure?).map(|s| s.shape)
    }

    //初次安装、调整边长、调高和切换镂空样式共享同一套踏步形状。
    pub fn set_stairs(&mut self, existing: Option<u32>, shape: StairShape, brush: &str, terrain: &sh_sim::VoxelWorld,
                      assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        if shape.max.x <= shape.min.x || shape.max.z <= shape.min.z { return Err(lang::tr("client.build_editor.stairs_will_need_least_one")); }
        if shape.min.min_element() < 0 || shape.max.x > terrain.size_x() || shape.max.z > terrain.size_z() {
            return Err(lang::tr("client.build_editor.stairs_beyond_map"));
        }
        let id = existing.unwrap_or_else(|| self.next_structure());
        let mut next = self.snapshot();
        let mut old = HashSet::new();
        if let Some(flight) = self.layout.stairs.get(&id) {
            flight.shape.voxels(|p| { old.insert(p); });
            next.voxels.retain(|_, v| v.structure != id);
        }
        let mut conflict = false;
        let mat = assets.brushes.material_for_brush(brush, Kind::Stairs);
        shape.voxels(|p| {
            if next.voxels.contains_key(&p) { conflict = true; return; }
            if old.contains(&p) {
                if let Some(v) = self.voxels.get(&p) { next.voxels.insert(p, v.clone()); }
                return;
            }
            let local = p - shape.min;
            let color = cache.sample_color(&assets.vfs, &assets.registry, brush, local.x, local.y, local.z, [0.35, 0.25, 0.16]);
            next.voxels.insert(p, DraftVoxel {
                structure: id, color, mat, brush: brush.to_owned(), kind: Kind::Stairs, wall: WallView::default(),
            });
        });
        if conflict { return Err(lang::tr("client.build_editor.stairwell_overlaps_sketch_please_open")); }
        next.layout.stairs.insert(id, Flight { shape, brush: brush.into() });
        self.finish_part_edit(next, id, terrain, assets, cache)?;
        self.base_ground_y.get_or_insert(shape.min.y - 1);
        Ok(())
    }

    //改变一侧宽度或进深。调高不得超过沿当前朝向的水平长度。
    pub(super) fn resize_stairs(&mut self, axis: IVec3, delta: IVec3, terrain: &sh_sim::VoxelWorld,
                                assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let id = self.selected_structure.unwrap();
        let stairs = self.layout.stairs[&id].clone();
        let mut shape = stairs.shape;
        if axis == IVec3::Y {
            shape.height = (shape.height + delta.y).clamp(0, shape.depth());
        } else if axis.element_sum() > 0 {
            shape.max += delta;
        } else {
            shape.min += delta;
        }
        self.set_stairs(Some(id), shape, &stairs.brush, terrain, assets, cache)
    }

    //镂空复选框对应自承重踏步，保留斜向相邻格之间的支撑。
    pub fn hollow_stairs(&mut self, hollow: bool, terrain: &sh_sim::VoxelWorld, assets: &AssetDatabase, cache: &mut BrushCache)
        -> Result<(), &'static str>
    {
        let id = self.selected_structure.ok_or(lang::tr("client.build_editor.please_select_stairs"))?;
        let mut stairs = self.layout.stairs[&id].clone();
        stairs.shape.style = if hollow { StairStyle::Free } else { StairStyle::Block };
        self.set_stairs(Some(id), stairs.shape, &stairs.brush, terrain, assets, cache)
    }
}
