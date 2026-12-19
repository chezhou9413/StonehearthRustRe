use std::sync::LazyLock;

use glam::{IVec3, Vec3};
use sh_assets::vanilla::construction::HammerReach;

use crate::voxel_world::{NAV_BUILT_SOLID, VoxelWorld};

//安装、搭架和拆卸保持近距离操作，只有砌筑采用核心包给出的范围。
pub(super) const TOOL: HammerReach = HammerReach { radius: 2, up: 3, through_one_block: false };

//从脚下格计算水平圆盘和向上高度，向下只允许一格。
pub(super) fn in_range(stand: IVec3, target: IVec3, reach: HammerReach) -> bool {
    let d = target - stand;
    (-1..=reach.up).contains(&d.y) && d.x * d.x + d.z * d.z <= reach.radius * reach.radius
}

//由近及远按同心圆排列，派工、续砌和搭架使用同一组落脚点。
pub(super) fn stands(target: IVec3, reach: HammerReach) -> impl Iterator<Item = IVec3> {
    const ROW: [(i32, i32); 29] = [
        (0, 0), (1, 0), (-1, 0), (0, 1), (0, -1),
        (1, 1), (-1, 1), (1, -1), (-1, -1),
        (2, 0), (-2, 0), (0, 2), (0, -2),
        (2, 1), (-2, 1), (2, -1), (-2, -1),
        (1, 2), (-1, 2), (1, -2), (-1, -2),
        (2, 2), (-2, 2), (2, -2), (-2, -2),
        (3, 0), (-3, 0), (0, 3), (0, -3),
    ];
    let row = &ROW[..[0, 5, 13, 29][reach.radius as usize]];
    [0, -1, 1, -2, -3, -4].into_iter().take(reach.up as usize + 2).flat_map(move |dy|
        row.iter().map(move |&(x, z)| target + IVec3::new(x, dy, z)))
}

//预计算允许范围内的手部射线，索引覆盖横向正负三格、纵向负一到正四格。
fn index(d: IVec3) -> usize {
    ((d.y + 1) * 49 + (d.z + 3) * 7 + d.x + 3) as usize
}

//只允许穿过一格已建结构，山体、水体和第二层墙仍会挡住锤路。
pub(super) fn allows(terrain: &VoxelWorld, stand: IVec3, target: IVec3, reach: HammerReach) -> bool {
    static PATHS: LazyLock<[Vec<IVec3>; 294]> = LazyLock::new(|| {
        let mut paths = std::array::from_fn(|_| Vec::new());
        let hand = Vec3::new(0.5, 1.25, 0.5);
        let max = HammerReach { radius: 3, up: 4, through_one_block: false };
        for end in stands(IVec3::ZERO, max).map(|p| -p) {
            let offsets = &mut paths[index(end)];
            let delta = end.as_vec3() + Vec3::splat(0.5) - hand;
            VoxelWorld::trace_cells(hand, delta, delta.length(), |cell| {
                if cell == end { return true; }
                offsets.push(cell);
                false
            });
        }
        paths
    });
    if !in_range(stand, target, reach) { return false; }
    let mut through = reach.through_one_block;
    for &offset in &PATHS[index(target - stand)] {
        let p = stand + offset;
        if !terrain.get(p.x, p.y, p.z).is_air() { return false; }
        if terrain.nav_flags(p.x, p.y, p.z) & NAV_BUILT_SOLID != 0 {
            if !through { return false; }
            through = false;
        }
    }
    true
}

//普通工序要求从手到目标之间无遮挡。
pub(super) fn hammer_path(terrain: &VoxelWorld, stand: IVec3, target: IVec3) -> bool {
    allows(terrain, stand, target, TOOL)
}
