use ironvoxel::coords::FastMap;

use super::{MapMarks, MiningCut, Paint};
use crate::camera::Frustum;
use glam::{IVec2, IVec3};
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

//区域几何与悬停颜色分开保存，镜头移动时只裁剪合并后的横条。
#[derive(Default)]
pub struct ZoneCache {
    revisions: [u64; 6],
    zones: Vec<(SelectedTarget, IVec3, IVec3, bool)>,
    next: Vec<(SelectedTarget, IVec3, IVec3, bool)>,
    paints: Vec<Paint>,
    cells: FastMap<IVec3, usize>,
    strips: Vec<(IVec3, i32, u32, usize)>,
}

impl ZoneCache {
    //同一行上下边界一致的格子共用一个面，两端保留实际缺口。
    fn rebuild(&mut self, world: &GameWorld, cut: &MiningCut, buildings: &crate::terrain_vision::BuildingCut) {
        self.cells.clear();
        self.strips.clear();
        let supported = |p| cut.supports_zone_mark(p - IVec3::Y);
        let mut stock = FastMap::default();
        for (idx, &(target, lo, hi, spaced)) in self.zones.iter().enumerate() {
            if let SelectedTarget::StockpileZone(id) = target {
                stock.insert(id, idx);
                continue;
            }
            let farm = matches!(target, SelectedTarget::FarmZone(_));
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    let p = IVec3::new(x, lo.y, z);
                    if supported(p) && (farm || world.terrain.surface_y(x, z) == Some(lo.y - 1)) {
                        self.cells.insert(p, idx);
                    }
                }
            }
            if spaced && let SelectedTarget::FarmZone(id) = target {
                let start = world.farm_plots.partition_point(|p| p.zone_id < id);
                for p in world.farm_plots[start..].iter().take_while(|p| p.zone_id == id) {
                    if !p.is_furrow && supported(p.cell) {
                        self.strips.push((p.cell, p.cell.x, 15, 0));
                    }
                }
            }
        }
        if !stock.is_empty() {
            for s in &world.stockpile_slots {
                if let Some(&idx) = stock.get(&s.zone_id) && supported(s.cell)
                    && !buildings.hidden(world, s.cell - IVec3::Y) {
                    self.cells.entry(s.cell).or_insert(idx);
                }
            }
        }
        for (&cell, &id) in &self.cells {
            let same = |p| self.cells.get(&p) == Some(&id);
            let edges = |p| cell_edges(p, same);
            let left = edges(cell);
            if left & 1 == 0 && edges(cell - IVec3::X) & 12 == left & 12 { continue; }
            let mut end = cell;
            let mut right = left;
            while right & 2 == 0 {
                let next = edges(end + IVec3::X);
                if next & 12 != left & 12 { break; }
                end.x += 1;
                right = next;
            }
            self.strips.push((cell, end.x, (left & !2) | (right & 2), id + 1));
        }
    }
}

//只在区域占地、可见范围或支撑面变化时重算邻接关系，首个颜色保留给果园种植点。
pub fn zone_marks(
    marks: &mut MapMarks, cache: &mut ZoneCache,
    world: &GameWorld, frustum: &Frustum, cut: &MiningCut,
    buildings: &crate::terrain_vision::BuildingCut,
    paint_for: impl Fn(SelectedTarget, [u8; 3]) -> Option<Paint>,
) {
    cache.next.clear();
    cache.paints.clear();
    cache.paints.push(Paint::new([196, 255, 116], 95, 218, 0.1));
    for z in &world.stockpile_zones {
        let target = SelectedTarget::StockpileZone(z.id);
        if let Some(paint) = paint_for(target, STOCK) {
            cache.next.push((target, IVec3::ZERO, IVec3::ZERO, false));
            cache.paints.push(paint);
        }
    }
    let stock = !cache.next.is_empty();
    for field in &world.farm_zones {
        let target = SelectedTarget::FarmZone(field.id);
        let Some(paint) = paint_for(target, FARM) else { continue };
        let lo = IVec3::new(field.origin_xz.x, field.y, field.origin_xz.y);
        let hi = lo + IVec3::new(field.size_xz.x - 1, 0, field.size_xz.y - 1);
        let spaced = !field.underground && world.crops.layouts.get(field.layout as usize)
            .is_some_and(|shape| shape.border > 0 || shape.pattern.iter().any(|line| line.contains(&0)));
        cache.next.push((target, lo, hi, spaced));
        cache.paints.push(paint);
    }
    let before = cache.next.len();
    let pastures = world.pasture_zones.iter().map(|s| (SelectedTarget::PastureZone(s.id),
        IVec2::from_array(s.min_xz), IVec2::from_array(s.max_xz), s.center.y, PASTURE));
    let traps = world.trapping_zones.iter().map(|s| (SelectedTarget::TrappingZone(s.id), s.min_xz, s.max_xz, s.floor_y, TRAP));
    for (target, min, max, y, rgb) in pastures.chain(traps) {
        if let Some(paint) = paint_for(target, rgb) {
            cache.next.push((target, IVec3::new(min.x, y, min.y), IVec3::new(max.x, y, max.y), false));
            cache.paints.push(paint);
        }
    }
    if cache.next.is_empty() { return; }
    let layout = &world.spatial.layout;
    let revisions = [layout.plots, cut.visibility_revision, cut.designation_revision,
        if stock { layout.stockpiles } else { 0 }, if stock { buildings.visibility_revision } else { 0 },
        if before != cache.next.len() { world.terrain.nav_revision } else { 0 }];
    if cache.zones != cache.next || cache.revisions != revisions {
        std::mem::swap(&mut cache.next, &mut cache.zones);
        cache.revisions = revisions;
        cache.rebuild(world, cut, buildings);
    }
    for &(p, x, edges, id) in &cache.strips {
        let end = IVec3::new(x + 1, p.y + 1, p.z + 1);
        if frustum.intersects_aabb(p.as_vec3(), end.as_vec3()) {
            marks.ground(IVec2::new(p.x, p.z), IVec2::new(x, p.z), p.y as f32, edges, cache.paints[id]);
        }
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
            marks.ground(at, at, y as f32, edge, paint);
        }
    }
}
