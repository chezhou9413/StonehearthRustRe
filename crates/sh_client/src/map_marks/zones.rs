use std::collections::HashMap;

use super::{MapMarks, MiningCut, Paint};
use crate::camera::Frustum;
use glam::{IVec2, IVec3, Vec3};
use sh_sim::GameWorld;
use crate::ui::SelectedTarget;

pub const STOCK: [u8; 3] = [0, 153, 255];
pub const FARM: [u8; 3] = [55, 187, 56];
pub const PASTURE: [u8; 3] = [56, 80, 0];
pub const TRAP: [u8; 3] = [122, 40, 0];
const NEIGHBORS: [IVec3; 4] = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z];

impl MiningCut {
    //地面已经剖开时，其原有仓储、农田和捕猎标记随支撑面一起隐藏。
    pub fn supports_zone_mark(&self, support: IVec3) -> bool {
        !self.contains(support)
            && (self.clip_height().is_some() || self.entity_visible(support + IVec3::Y))
    }
}

//只标出同高度、同一区域之外的边；占地缺口也有自己的轮廓。
fn cell_edges(cell: IVec3, mut same: impl FnMut(IVec3) -> bool) -> u32 {
    let mut mask = 0;
    for (i, delta) in NEIGHBORS.into_iter().enumerate() {
        if !same(cell + delta) {
            mask |= 1 << i;
        }
    }
    mask
}

//区域边界只从真实顶面画一次，悬停、选中与常显复用同一份几何。
pub fn zone_marks(
    marks: &mut MapMarks, cells: &mut HashMap<IVec3, (SelectedTarget, Paint)>,
    world: &GameWorld, frustum: &Frustum, cut: &MiningCut,
    buildings: &crate::terrain_vision::BuildingCut,
    paint_for: impl Fn(SelectedTarget, [u8; 3]) -> Option<Paint>,
) {
    //只为视野内的格子和相邻一圈计算边线，镜头外的城镇不进入哈希表。
    cells.clear();
    let visible = |cell: IVec3| frustum.intersects_sphere(cell.as_vec3() + Vec3::splat(0.5), 2.5)
        && cut.supports_zone_mark(cell - IVec3::Y);
    for s in &world.stockpile_slots {
        let zone = SelectedTarget::StockpileZone(s.zone_id);
        if let Some(paint) = paint_for(zone, STOCK) && visible(s.cell) && !buildings.hidden(world, s.cell - IVec3::Y) {
            cells.insert(s.cell, (zone, paint));
        }
    }
    for p in &world.farm_plots {
        let zone = SelectedTarget::FarmZone(p.zone_id);
        if let Some(paint) = paint_for(zone, FARM) && visible(p.cell) { cells.insert(p.cell, (zone, paint)); }
    }
    let pastures = world.pasture_zones.iter().map(|s| (SelectedTarget::PastureZone(s.id),
        IVec2::from_array(s.min_xz), IVec2::from_array(s.max_xz), s.center.y, PASTURE));
    let traps = world.trapping_zones.iter().map(|s| (SelectedTarget::TrappingZone(s.id), s.min_xz, s.max_xz, s.floor_y, TRAP));
    for (zone, min, max, y, rgb) in pastures.chain(traps) {
        let Some(paint) = paint_for(zone, rgb) else { continue; };
        let lo = IVec3::new(min.x, y, min.y).as_vec3() - Vec3::splat(2.0);
        let hi = IVec3::new(max.x, y, max.y).as_vec3() + Vec3::splat(3.0);
        if !frustum.intersects_aabb(lo, hi) { continue; }
        for z in min.y..=max.y {
            for x in min.x..=max.x {
                let cell = IVec3::new(x, y, z);
                if visible(cell) && world.terrain.surface_y(x, z) == Some(y - 1) {
                    cells.insert(cell, (zone, paint));
                }
            }
        }
    }
    for (&cell, &(id, paint)) in cells.iter() {
        if !frustum.intersects_sphere(cell.as_vec3() + Vec3::splat(0.5), 1.5) { continue; }
        let edges = cell_edges(cell, |n| cells.get(&n).is_some_and(|&(other, _)| other == id));
        let at = IVec2::new(cell.x, cell.z);
        marks.ground(at, at, cell.y as f32 + 0.012, edges, paint);
    }
}

//以真正可划入区域的地面格显示预览，边线不穿过台阶和不可用的空洞。
pub fn zone_preview(
    marks: &mut MapMarks,
    min: IVec2,
    max: IVec2,
    paint: Paint,
    height: impl Fn(i32, i32) -> Option<i32>,
) {
    let size = max - min + IVec2::ONE;
    let mut heights = Vec::with_capacity((size.x * size.y) as usize);
    for z in min.y..=max.y {
        for x in min.x..=max.x {
            heights.push(height(x, z));
        }
    }
    let get = |x, z| {
        if x < min.x || x > max.x || z < min.y || z > max.y {
            None
        } else {
            heights[((z - min.y) * size.x + x - min.x) as usize]
        }
    };
    for z in min.y..=max.y {
        for x in min.x..=max.x {
            let Some(y) = get(x, z) else { continue };
            let cell = IVec3::new(x, y, z);
            let edge = cell_edges(cell, |p| get(p.x, p.z) == Some(p.y));
            let at = IVec2::new(x, z);
            marks.ground(at, at, y as f32 + 0.006, edge, paint);
        }
    }
}
