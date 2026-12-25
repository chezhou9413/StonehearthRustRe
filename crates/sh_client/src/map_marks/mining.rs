use std::collections::HashSet;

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

//保留实际可见的待挖格，预约变化不需要重建轮廓，同格数的剪裁和回填也能识别。
#[derive(Default)]
pub(crate) struct MiningShells {
    cells: Vec<IVec3>,
    shell: MapMarks,
}

impl MiningShells {
    //只在可见形状变化时生成并集外壳，避免每帧按整块包围盒分配空间和重复查邻格。
    pub(crate) fn draw(&mut self, marks: &mut MapMarks, zones: &[MiningZone], frustum: &Frustum,
        clip: Option<i32>, through: bool, visible: impl Fn(u32) -> bool) {
        let height = clip.unwrap_or(i32::MAX);
        let cells = zones.iter().filter(|z| {
            if !visible(z.id) || z.min.y > height { return false; }
            let max = z.max.with_y(z.max.y.min(height));
            frustum.intersects_aabb(z.min.as_vec3(), (max + IVec3::ONE).as_vec3())
        }).flat_map(|z| &z.cells).filter(|c| !c.done && c.cell.y <= height).map(|c| c.cell);
        if !self.cells.iter().copied().eq(cells.clone()) {
            self.cells.clear();
            self.cells.extend(cells);
            self.rebuild();
        }
        if through { marks.through.extend_from_slice(&self.shell.through); }
        marks.visible.extend_from_slice(&self.shell.visible);
    }

    //完整长方体只画六个面。不规则矿区保留内凹边缘，紧邻或交叠的矿区共用轮廓。
    fn rebuild(&mut self) {
        self.shell.visible.clear();
        self.shell.through.clear();
        if self.cells.is_empty() { return; }
        let occupied: HashSet<_> = self.cells.iter().copied().collect();
        let (min, max) = occupied.iter().fold((IVec3::MAX, IVec3::MIN),
            |(lo, hi), &p| (lo.min(p), hi.max(p)));
        let paint = Paint::new(GOLD, 40, 192, 0.0);
        if (max - min + IVec3::ONE).as_i64vec3().element_product() == occupied.len() as i64 {
            self.shell.draft_box(min, max, paint);
        } else {
            self.shell.voxel_shell(occupied.iter().copied(), |p| occupied.contains(&p), paint, None);
        }
        outline(&mut self.shell, 0, GOLD);
    }
}
