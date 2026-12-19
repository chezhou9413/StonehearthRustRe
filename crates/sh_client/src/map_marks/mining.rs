use std::collections::HashSet;

use super::{FACES, MapMarks, MarkFace, Paint};
use crate::camera::Frustum;
use glam::IVec3;
use sh_sim::MiningZone;

const GOLD: [u8; 3] = [255, 255, 0];

//所有面共用整数格角点，贴地面靠管线的深度偏移防闪，转角不会因各自外推而裂开。
fn mining_box(marks: &mut MapMarks, min: IVec3, max: IVec3, paint: Paint, hidden: Option<Paint>) {
    let size = max - min + IVec3::ONE;
    for (corner, u, v, _) in FACES {
        let origin = (min + corner * size).as_vec3();
        let (u, v) = ((u * size).as_vec3(), (v * size).as_vec3());
        if let Some(faint) = hidden {
            marks.through.push(MarkFace::new(origin, u, v, 15, faint));
        }
        marks.visible.push(MarkFace::new(origin, u, v, 15, paint));
    }
}

//拖动选框与已下达的挖掘区域共用切层高度，自定义刷在遮挡处保留淡色轮廓。
pub(crate) fn mining_preview(marks: &mut MapMarks, min: IVec3, mut max: IVec3,
    clip: Option<i32>, custom: bool, subtract: bool) {
    if let Some(height) = clip { max.y = max.y.min(height); }
    if max.y < min.y { return; }
    let color = if subtract { [255, 0, 0] } else { GOLD };
    let (fill, line) = if custom { (24, 192) } else { (16, 128) };
    mining_box(marks, min, max, Paint::new(color, fill, line, 0.0),
        custom.then(|| Paint::new(color, 6, 24, 0.0)));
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
        clip: Option<i32>, visible: impl Fn(u32) -> bool) {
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
        marks.visible.extend_from_slice(&self.shell.visible);
        marks.through.extend_from_slice(&self.shell.through);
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
        let faint = Some(Paint::new(GOLD, 8, 24, 0.0));
        if (max - min + IVec3::ONE).as_i64vec3().element_product() == occupied.len() as i64 {
            mining_box(&mut self.shell, min, max, paint, faint);
        } else {
            self.shell.voxel_shell(occupied.iter().copied(), |p| occupied.contains(&p), paint, faint, 0.0);
        }
    }
}
