use std::collections::HashMap;
use ironvoxel::CHUNK_SIZE;
use super::terrain::{Rows, includes, mining_rows};

use super::{MapMarks, Paint};
use crate::camera::Frustum;
use glam::IVec3;
use sh_sim::MiningZone;

const GOLD: [u8; 3] = [209, 165, 85];

//遮挡部分仅保留淡轮廓，不让半透明填充叠成一片。
fn outline(marks: &mut MapMarks, start: usize, color: [u8; 3]) {
    marks.through.extend(marks.visible[start..].iter().map(|face| {
        let mut edge = *face;
        edge.fill = [0; 4];
        edge.line = [color[0], color[1], color[2], 125];
        edge
    }));
}

//框选矿区时透过岩层标出前后两面的边界。
pub(crate) fn mining_preview(marks: &mut MapMarks, min: IVec3, mut max: IVec3,
    clip: Option<i32>, custom: bool, subtract: bool) {
    if let Some(height) = clip { max.y = max.y.min(height); }
    if max.y < min.y { return; }
    let color = if subtract { [255, 0, 0] } else { GOLD };
    let (fill, line) = if custom { (24, 192) } else { (16, 128) };
    let start = marks.visible.len();
    marks.draft_box(min, max, Paint::new(color, fill, line, 0.0));
    outline(marks, start, color);
}

//按块缓存待挖矿区的并集表面，预约和相机移动都不改变形状。
#[derive(Default)]
pub(crate) struct MiningShells {
    rows: Rows,
    scratch: Rows,
    shells: HashMap<IVec3, MapMarks>,
}

impl MiningShells {
    //先合并所有显示中的矿区，再按分块裁剪，镜头边界不会切出假内壁。
    pub(crate) fn draw(&mut self, marks: &mut MapMarks, zones: &[MiningZone], frustum: &Frustum,
        clip: Option<i32>, through: bool, visible: impl Fn(u32) -> bool) {
        let mut shown = zones.iter().filter(|z| visible(z.id) && clip.is_none_or(|h| z.min.y <= h));
        let Some(zone) = shown.next() else { return };
        let paint = Paint::new(GOLD, 40, 192, 0.0);
        if shown.clone().next().is_none()
            && (zone.max - zone.min + IVec3::ONE).as_i64vec3().element_product() == zone.remaining_count() as i64 {
            let start = marks.visible.len();
            marks.draft_box(zone.min, zone.max.with_y(clip.map_or(zone.max.y, |h| h.min(zone.max.y))), paint);
            if through { outline(marks, start, GOLD); }
            return;
        }
        mining_rows(&mut self.scratch, std::iter::once(zone).chain(shown), clip);
        if self.rows != self.scratch {
            self.invalidate();
            std::mem::swap(&mut self.rows, &mut self.scratch);
        }
        let side = CHUNK_SIZE as i32;
        for (&chunk, rows) in &self.rows {
            let base = chunk * side;
            if !frustum.intersects_aabb(base.as_vec3(), (base + IVec3::splat(side)).as_vec3()) { continue; }
            let shell = self.shells.entry(chunk).or_insert_with(|| {
                let mut mesh = MapMarks::default();
                let cells = rows.iter().enumerate().flat_map(|(i, &row)| {
                    let mut bits = row;
                    std::iter::from_fn(move || {
                        if bits == 0 { return None; }
                        let x = bits.trailing_zeros() as i32;
                        bits &= bits - 1;
                        Some(base + IVec3::new(x, i as i32 / side, i as i32 % side))
                    })
                });
                mesh.voxel_shell(cells, |p| {
                    let q = p - base;
                    if q.min_element() < 0 || q.max_element() >= side { return includes(&self.rows, p); }
                    rows[(q.y * side + q.z) as usize] & (1 << q.x) != 0
                }, paint, None);
                outline(&mut mesh, 0, GOLD);
                mesh
            });
            if through { marks.through.extend_from_slice(&shell.through); }
            marks.visible.extend_from_slice(&shell.visible);
        }
    }

    //面和内凹边只依赖一格邻域，变化触及块边界时才让相邻块失效。
    fn invalidate(&mut self) {
        let empty = [0u16; CHUNK_SIZE * CHUNK_SIZE];
        let side = CHUNK_SIZE as i32;
        for &chunk in self.rows.keys().chain(self.scratch.keys().filter(|p| !self.rows.contains_key(*p))) {
            let old = self.rows.get(&chunk).map_or(&empty, Box::as_ref);
            let new = self.scratch.get(&chunk).map_or(&empty, Box::as_ref);
            if old == new { continue; }
            let mut lo = IVec3::ZERO;
            let mut hi = IVec3::ZERO;
            for (i, (a, b)) in old.iter().zip(new).enumerate() {
                let bits = a ^ b;
                if bits == 0 { continue; }
                let (y, z) = (i as i32 / side, i as i32 % side);
                if bits & 1 != 0 { lo.x = -1; }
                if bits >> (side - 1) != 0 { hi.x = 1; }
                if y == 0 { lo.y = -1; }
                if y == side - 1 { hi.y = 1; }
                if z == 0 { lo.z = -1; }
                if z == side - 1 { hi.z = 1; }
            }
            for y in lo.y..=hi.y {
                for z in lo.z..=hi.z {
                    for x in lo.x..=hi.x {
                        self.shells.remove(&(chunk + IVec3::new(x, y, z)));
                    }
                }
            }
        }
    }
}
