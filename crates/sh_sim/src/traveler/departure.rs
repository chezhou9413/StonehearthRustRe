use glam::{IVec2, IVec3, Vec3};

use crate::pathfinder::find_path;
use crate::world::GameWorld;

//投影营地、建筑轮廓和标记领地的家具。移民只考虑接收方，旅人考虑所有城镇。
pub(crate) fn territory(world: &GameWorld, owner: Option<u8>) -> Vec<IVec2> {
    let project = |p: IVec3| IVec2::new(p.x, p.z);
    let mut points: Vec<_> = world.players.iter().filter(|p| p.is_camp_placed && owner.is_none_or(|id| p.player_id == id))
        .map(|p| project(Vec3::from_array(p.camp_center).floor().as_ivec3())).collect();
    for site in world.buildings.iter().filter(|s| owner.is_none_or(|id| id == s.owner)) {
        points.extend(site.voxels.iter().map(|v| project(v.world_cell)));
    }
    for f in world.furniture.iter().filter(|f| f.built && owner.is_none_or(|id| f.owner == id)) {
        if world.resources.find(&f.uri).is_some_and(|id| world.resources.get(id).meta.marks_territory) {
            points.push(project(f.cell));
        }
    }
    points.sort_unstable_by_key(|p| (p.x, p.y));
    points.dedup();
    points
}

//从领地外扩的方环抽取一个候选点。
pub(crate) fn sample_ring(world: &mut GameWorld, center: IVec2, radius: i32) -> IVec2 {
    let across = (world.next_rand_u32() % (radius * 2 + 1) as u32) as i32 - radius;
    center + match world.next_rand_u32() % 4 {
        0 => IVec2::new(radius, across),
        1 => IVec2::new(-radius, across),
        2 => IVec2::new(across, radius),
        _ => IVec2::new(across, -radius),
    }
}

//原版城外事件要求落脚点周围十五格见方地面连续、平整且无积水。
pub(crate) fn flat_ground(world: &GameWorld, cell: IVec3) -> bool {
    let y = cell.y - 1;
    let level = |x, z| world.terrain.surface_y(x, z) == Some(y);
    //先用高度缓存排除跨越山坡的四角，再按连续的地表行检查台阶和积水。
    if y <= 0 || ![-7, 7].into_iter().all(|dx| [-7, 7].into_iter().all(|dz| level(cell.x + dx, cell.z + dz))) {
        return false;
    }
    (cell.z - 7..=cell.z + 7).all(|z| (cell.x - 7..=cell.x + 7).all(|x|
        level(x, z) && !world.terrain.get(x, cell.y, z).is_water()))
}

//原版在全部城镇边缘向外二十至六十四格选平地，搜索失败时改在身边五至三十格内找落脚点。
pub(crate) fn route(world: &mut GameWorld, start: IVec3) -> (IVec3, Vec<IVec3>) {
    //没有可达点时留在原地，交给一小时离场计时器处理。
    choose(world, start, true).unwrap_or_else(|| (IVec3::splat(-1), Vec::new()))
}

//离场途中原路线受阻时，先重算通往原出口的路径，不可达再另选出口。
pub(crate) fn reroute(world: &mut GameWorld, start: IVec3, exit: IVec3) -> (IVec3, Vec<IVec3>) {
    if exit == IVec3::splat(-1) { return (exit, Vec::new()); }
    world.topology.ensure_fresh(&mut world.terrain);
    if world.topology.are_connected(start, exit)
        && let Some(path) = find_path(&world.terrain, start, exit)
    {
        return (exit, path);
    }
    route(world, start)
}

//牧羊人只去城外寻找动物，旅人离场还可以在附近临时落脚。
pub(crate) fn choose(world: &mut GameWorld, start: IVec3, traveler: bool) -> Option<(IVec3, Vec<IVec3>)> {
    world.topology.ensure_fresh(&mut world.terrain);
    let start_region = world.topology.region_of(start);
    if start_region == 0 { return None; }
    let points = territory(world, None);
    if points.is_empty() && !traveler { return None; }
    let origin = IVec2::new(start.x, start.z);
    let first = if points.is_empty() { 700 } else { 0 };
    for attempt in first..if traveler { 730 } else { 700 } {
        let outside = attempt < 700;
        let (center, radius) = if outside {
            (points[world.next_rand_u32() as usize % points.len()], 21 + (world.next_rand_u32() % 44) as i32)
        } else {
            (origin, 5 + (world.next_rand_u32() % 26) as i32)
        };
        let target = sample_ring(world, center, radius);
        let Some((pos, region)) = world.encounter_ground(target.x, target.y) else { continue };
        if start_region != region { continue; }
        let cell = Vec3::from_array(pos).floor().as_ivec3();
        if outside {
            if points.iter().any(|p| (*p - target).abs().max_element() <= 20) { continue; }
            if !flat_ground(world, cell) { continue; }
        }
        if let Some(path) = find_path(&world.terrain, start, cell) { return Some((cell, path)); }
    }
    None
}
