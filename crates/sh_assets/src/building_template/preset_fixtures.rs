use std::collections::HashMap;
use glam::IVec3;
use serde_json::Value;
use super::{BlueprintFixture, BuildVoxelKind as Kind, VoxelMap, parse_ivec3};
use crate::defs::ResourceCatalog;

//原版保存的占地已经转过方向。只用完整的整数格对齐锚点，半格装饰保留模型原点。
pub(super) fn anchor_offset(catalog: &ResourceCatalog, uri: &str, data: &Value, angle: i32) -> IVec3 {
    if parse_ivec3(data.get("direction")) != IVec3::Y { return IVec3::ZERO; }
    let Some(spec) = catalog.find(uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { return IVec3::ZERO };
    let Some(boxes) = data["bounds"].as_array() else { return IVec3::ZERO };
    let (mut lo, mut hi) = (IVec3::MAX, IVec3::MIN);
    for b in boxes {
        for key in ["min", "max"] {
            let p = &b[key];
            if ["x", "y", "z"].iter().any(|&axis| !p[axis].is_i64()) { return IVec3::ZERO; }
            let corner = parse_ivec3(Some(p));
            lo = lo.min(corner);
            hi = hi.max(corner);
        }
    }
    let (min, max) = spec.fixture_bounds(angle);
    if !boxes.is_empty() && hi - lo == max - min { lo - min } else { IVec3::ZERO }
}

//仅在导入预设时处理与墙柱相交的落地家具。平移后仍须留在原楼面，避开门窗和其他家具。
pub(super) fn clear_walls(voxels: &VoxelMap, fixtures: &mut [BlueprintFixture], catalog: &ResourceCatalog) {
    let spec = |f: &BlueprintFixture| catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref());
    let mut occupied = HashMap::<IVec3, usize>::new();
    for f in fixtures.iter() {
        if let Some(s) = spec(f) {
            for d in s.fixture_cells(f.rotation_deg) { *occupied.entry(f.local_pos + d).or_default() += 1; }
        }
    }
    for f in fixtures {
        let Some(s) = spec(f) else { continue };
        if f.wall_mounted || s.is_portal || !s.placeable_on_ground { continue; }
        let angle = f.rotation_deg;
        let pos = f.local_pos;
        if !s.fixture_cells(angle).any(|d| voxels.get(&(pos + d)).is_some_and(|v| matches!(v.1, Kind::Wall | Kind::Column))) { continue; }
        let cells: Vec<_> = s.fixture_cells(angle).collect();
        for &d in &cells { *occupied.get_mut(&(pos + d)).unwrap() -= 1; }
        let (lo, hi) = s.fixture_bounds(angle);
        let radius = (hi.x - lo.x).max(hi.z - lo.z);
        let candidates = (-radius..=radius).flat_map(|z| (-radius..=radius).map(move |x| IVec3::new(x, 0, z)));
        if let Some(delta) = candidates.filter(|&delta| {
            let at = pos + delta;
            cells.iter().all(|&d| !voxels.contains_key(&(at + d)) && occupied.get(&(at + d)).is_none_or(|&n| n == 0))
                && s.fixture_support(angle, IVec3::Y).all(|d| voxels.get(&(at + d)).is_some_and(|v| matches!(v.1, Kind::Floor | Kind::Block)))
        }).min_by_key(|d| d.length_squared()) {
            f.local_pos += delta;
        }
        for d in cells { *occupied.entry(f.local_pos + d).or_default() += 1; }
    }
}
