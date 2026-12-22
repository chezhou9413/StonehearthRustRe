use glam::{IVec3, Vec3};

//射线命中的格子、进入面的法线和行进距离。
#[derive(Debug, Clone, Copy)]
pub struct VoxelRayHit {
    pub cell: IVec3,
    pub normal: IVec3,
    pub distance: f32,
}

//按穿越顺序访问体素，距离按世界单位计算。起点命中时法线为零。
pub fn trace_cells(origin: Vec3, dir: Vec3, max_dist: f32, mut hit: impl FnMut(IVec3) -> bool) -> Option<VoxelRayHit> {
    let dir = dir.normalize_or_zero();
    if dir.length_squared() < 1e-6 {
        return None;
    }

    let mut cell = IVec3::new(origin.x.floor() as i32, origin.y.floor() as i32, origin.z.floor() as i32);
    let step = IVec3::new(
        if dir.x >= 0.0 { 1 } else { -1 },
        if dir.y >= 0.0 { 1 } else { -1 },
        if dir.z >= 0.0 { 1 } else { -1 },
    );

    let inv = Vec3::new(
        if dir.x.abs() > 1e-7 { 1.0 / dir.x } else { f32::INFINITY },
        if dir.y.abs() > 1e-7 { 1.0 / dir.y } else { f32::INFINITY },
        if dir.z.abs() > 1e-7 { 1.0 / dir.z } else { f32::INFINITY },
    );
    let t_delta = Vec3::new(inv.x.abs(), inv.y.abs(), inv.z.abs());

    let next_boundary = |o: f32, c: i32, s: i32| -> f32 { if s > 0 { (c + 1) as f32 - o } else { o - c as f32 } };
    //射线平行于格面时，边界距离为零也不能与无穷相乘。
    let crossing = |o, c, s, delta: f32| if delta.is_infinite() { delta } else { next_boundary(o, c, s) * delta };
    let mut t_max = Vec3::new(
        crossing(origin.x, cell.x, step.x, t_delta.x),
        crossing(origin.y, cell.y, step.y, t_delta.y),
        crossing(origin.z, cell.z, step.z, t_delta.z),
    );

    let mut normal = IVec3::ZERO;
    let mut dist = 0.0;
    while dist <= max_dist {
        if hit(cell) {
            return Some(VoxelRayHit { cell, normal, distance: dist });
        }
        if t_max.x < t_max.y && t_max.x < t_max.z {
            dist = t_max.x;
            t_max.x += t_delta.x;
            cell.x += step.x;
            normal = IVec3::new(-step.x, 0, 0);
        } else if t_max.y < t_max.z {
            dist = t_max.y;
            t_max.y += t_delta.y;
            cell.y += step.y;
            normal = IVec3::new(0, -step.y, 0);
        } else {
            dist = t_max.z;
            t_max.z += t_delta.z;
            cell.z += step.z;
            normal = IVec3::new(0, 0, -step.z);
        }
    }
    None
}
