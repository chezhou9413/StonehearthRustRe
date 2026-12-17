use super::{FACES, MapMarks, MarkFace, MiningCut, Paint};
use crate::camera::Frustum;
use glam::{IVec3, Vec3};
use sh_sim::MiningZone;

const GOLD: [u8; 3] = [255, 255, 0];


//固定隧道用深度测试，自定义刷印在遮挡处另有淡色边线。
pub fn mining_preview(marks: &mut MapMarks, min: IVec3, max: IVec3, custom: bool, subtract: bool) {
    let min = min.as_vec3() - Vec3::splat(0.001);
    let size = max.as_vec3() + Vec3::splat(1.001) - min;
    let color = if subtract { [255, 0, 0] } else { GOLD };
    for (corner, u, v, _) in FACES {
        let origin = min + corner.as_vec3() * size;
        let (u, v) = (u.as_vec3() * size, v.as_vec3() * size);
        if custom {
            marks.through.push(MarkFace::new(
                origin,
                u,
                v,
                15,
                Paint::new(color, 6, 24, 0.0),
            ));
        }
        let paint = if custom {
            Paint::new(color, 24, 192, 0.0)
        } else {
            Paint::new(color, 16, 128, 0.0)
        };
        marks.visible.push(MarkFace::new(origin, u, v, 15, paint));
    }
}

//只绘制尚待挖掘的并集外壳，连续共面的体素之间不画线。
pub fn mining_zones(
    marks: &mut MapMarks,
    zones: &[MiningZone],
    frustum: &Frustum,
    cut: &MiningCut,
    visible: impl Fn(u32) -> bool,
) {
    let clip = cut.clip_height();
    for zone in zones.iter().filter(|z| visible(z.id)) {
        let mut max = zone.max;
        if let Some(height) = clip {
            max.y = max.y.min(height);
        }
        if max.y < zone.min.y
            || !frustum.intersects_aabb(zone.min.as_vec3(), (max + IVec3::ONE).as_vec3())
        {
            continue;
        }
        let size = max - zone.min + IVec3::ONE;
        let index = |p: IVec3| {
            let q = p - zone.min;
            ((q.y * size.z + q.z) * size.x + q.x) as usize
        };
        let mut occupied = vec![false; (size.x * size.y * size.z) as usize];
        let remaining = zone.cells.iter().filter(|c| !c.done && c.cell.y <= max.y);
        for cell in remaining.clone() {
            occupied[index(cell.cell)] = true;
        }
        //紧邻或交叠的矿区共用外轮廓，区内先查紧凑索引。
        let contains = |p: IVec3| {
            (p.cmpge(zone.min).all() && p.cmple(max).all() && occupied[index(p)])
                || (clip.is_none_or(|y| p.y <= y) && cut.designated(p))
        };
        marks.voxel_shell(remaining.map(|cell| cell.cell), contains, Paint::new(GOLD, 40, 192, 0.0),
            Some(Paint::new(GOLD, 8, 24, 0.0)), 0.001);
    }
}
