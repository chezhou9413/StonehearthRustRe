use std::collections::HashMap;
use glam::IVec3;
use serde_json::Value;
use super::{BlueprintFixture, BuildVoxelKind as Kind, CompiledBlueprint, parse_ivec3};
use crate::defs::ResourceCatalog;
use crate::vanilla::{fixtures::wall_rotation, items::FurnitureSpec};

//原版保存的边界已经转过方向，只有同尺寸且整格平移的配件才需要校正锚点。
pub(super) fn anchor_offset(catalog: &ResourceCatalog, uri: &str, data: &Value, angle: i32) -> IVec3 {
    let Some(spec) = catalog.find(uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { return IVec3::ZERO };
    //门窗的开孔按原图锚点裁切，不能单独平移窗框或门扇。
    let direction = parse_ivec3(data.get("direction"));
    if direction != IVec3::Y && (wall_rotation(direction).is_none() || spec.portal_cut.is_some()) { return IVec3::ZERO; }
    let Some((lo, hi)) = crate::vanilla::items::region_boxes(data.get("bounds"))
        .reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b))) else { return IVec3::ZERO };
    let (min, max) = spec.exact_bounds(angle);
    let shift = (lo - min).round();
    if lo == min + shift && hi == max + shift { shift.as_ivec3() } else { IVec3::ZERO }
}

impl CompiledBlueprint {
    //已导入的原版图纸按当前启用的家具定义重新对齐，仅调整内存中的副本。
    pub fn align_imported_fixtures(&mut self, catalog: &ResourceCatalog) {
        if self.fixtures.is_empty() || self.voxels.is_empty() { return; }
        let kinds: HashMap<_, _> = self.voxels.iter().map(|v| (v.local, v.kind)).collect();
        self.meta.fixture_conflicts = align(&mut self.fixtures, catalog, |p| kinds.get(&p).copied());
    }
}

//落地家具沿楼面移位，挂件贴回原墙。保留找不到支撑的原件供玩家选择是否跳过。
pub(super) fn align(fixtures: &mut [BlueprintFixture], catalog: &ResourceCatalog,
    kind: impl Fn(IVec3) -> Option<Kind>) -> Vec<usize> {
    let specs: Vec<_> = fixtures.iter().map(|f|
        catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())).collect();
    let windows: Vec<_> = fixtures.iter().filter_map(|f| f.window_frame(catalog)).collect();
    let supported = |f: &BlueprintFixture, s: &FurnitureSpec, at: IVec3| {
        let normal = f.support_normal();
        s.fixture_support(f.rotation_deg, normal).all(|d| {
            let p = at + d;
            if !f.wall_mounted { return matches!(kind(p), Some(Kind::Floor | Kind::Block)); }
            kind(p).is_some() || s.placeable_on_windows && windows.iter().any(|w| w.axis == normal.abs() && w.contains(p))
        })
    };
    let mut conflicts = Vec::new();
    for (i, f) in fixtures.iter().enumerate() {
        let Some(s) = specs[i] else { continue };
        if f.wall_mounted {
            if s.portal_cut.is_none() && !supported(f, s, f.local_pos) { conflicts.push(i); }
        } else if !s.is_portal && s.placeable_on_ground && s.blocks_walk
            && s.fixture_cells(f.rotation_deg).any(|d| kind(f.local_pos + d).is_some()) {
            conflicts.push(i);
        }
    }
    if conflicts.is_empty() { return conflicts; }

    //只有需要移动家具时才为周围配件建立占格索引。
    let mut occupied = HashMap::<IVec3, Vec<usize>>::new();
    for (i, f) in fixtures.iter().enumerate() {
        if let Some(s) = specs[i] {
            for d in s.fixture_cells(f.rotation_deg) { occupied.entry(f.local_pos + d).or_default().push(i); }
        } else {
            occupied.entry(f.local_pos).or_default().push(i);
        }
    }
    conflicts.retain(|&i| {
        let s = specs[i].unwrap();
        let f = &fixtures[i];
        let angle = f.rotation_deg;
        let pos = f.local_pos;
        let cells: Vec<_> = s.fixture_cells(angle).collect();
        let (lo, hi) = s.fixture_bounds(angle);
        let size = hi - lo;
        let (u, v, width, height) = if f.wall_mounted {
            let along = f.support_normal().cross(IVec3::Y).abs();
            (along, IVec3::Y, size.dot(along), size.y)
        } else {
            let radius = size.x.max(size.z);
            (IVec3::X, IVec3::Z, radius, radius)
        };
        //部分原版挂灯的锚点在背板边界，先按原高度向墙面贴近一格，再沿墙寻找空位。
        let flush = f.wall_mounted.then(|| -f.support_normal());
        let candidates = flush.into_iter().chain((-height..=height)
            .flat_map(|y| (-width..=width).map(move |x| u * x + v * y)));
        let nearest = candidates.filter(|&delta| {
            let at = pos + delta;
            if !supported(f, s, at) { return false; }
            //占格只用于粗筛。贴边配件和同层地毯沿用设计器的实际碰撞盒规则。
            cells.iter().all(|&d| kind(at + d).is_none() && occupied.get(&(at + d)).into_iter().flatten().all(|&j| {
                if i == j { return true; }
                let Some(other) = specs[j] else { return false };
                let placed = &fixtures[j];
                if at.y == placed.local_pos.y && s.shares_floor(other) { return true; }
                let offset = (placed.local_pos - at).as_vec3();
                !other.exact_regions(placed.rotation_deg).any(|(a, b)| s.exact_regions(angle)
                    .any(|(lo, hi)| (offset + a).cmplt(hi).all() && (offset + b).cmpgt(lo).all()))
            }))
        }).min_by_key(|d| (d.length_squared(), d.y.abs()));
        let Some(delta) = nearest else { return true };
        fixtures[i].local_pos += delta;
        for &d in &cells { occupied.get_mut(&(pos + d)).unwrap().retain(|&j| j != i); }
        for d in cells { occupied.entry(pos + delta + d).or_default().push(i); }
        false
    });
    conflicts
}
