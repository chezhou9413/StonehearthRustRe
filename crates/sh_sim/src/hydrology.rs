use glam::IVec3;

use crate::voxel_world::{NAV_BUILT_SOLID, NAV_TERRAIN_SOLID, VoxelMaterial};
use crate::world::GameWorld;

mod connected;
mod wetting;

//一格分为十六份。原版每十个游戏秒更新一次水体。
pub const MAX_WATER_MASS: u8 = 16;
pub const WATER_TICK: f32 = crate::calendar::SIM_SECONDS_PER_HOUR / 360.0;
pub const WATERFALL_MIN_FLOW: u8 = wetting::VOLUME;
const WATER_STEP_BUDGET: usize = 128;
const HORIZ: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
const DIRS: [IVec3; 6] = [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::NEG_Y];

//脚手架和干湿石可阻挡寻路，只有天然实心地形、建筑和地图边界阻水。
#[inline]
fn blocked(world: &GameWorld, cell: IVec3) -> bool {
    cell.y <= 0 || world.terrain.nav_flags(cell.x, cell.y, cell.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID) != 0
}

//未流动过的天然水体由深浅水材质确定初始体积。
#[inline]
pub fn get_mass(world: &GameWorld, cell: IVec3) -> u8 {
    if blocked(world, cell) { return 0; }
    if let Some(&m) = world.water_mass.get(&cell) {
        return m;
    }
    match world.terrain.get(cell.x, cell.y, cell.z) {
        VoxelMaterial::WaterDeep => MAX_WATER_MASS,
        VoxelMaterial::WaterShallow => 8,
        _ => 0,
    }
}

//同一深浅类别内的变化只刷新水面网格，邻块的侧面也依赖本格水位。
fn refresh_surface(world: &mut GameWorld, cell: IVec3) {
    let size = crate::CHUNK_SIZE as i32;
    let center = cell / size;
    world.terrain.invalidate_chunk_mesh(center);
    for d in HORIZ {
        let neighbor = (cell + d) / size;
        if neighbor != center { world.terrain.invalidate_chunk_mesh(neighbor); }
    }
}

//本机模拟和联机客端共用最终水位，接收差分时无需再次推算流向。
pub fn apply_voxel_level(world: &mut GameWorld, cell: IVec3, mat: VoxelMaterial, mass: u8) {
    if mat.is_water() {
        world.water_mass.insert(cell, mass);
    } else {
        world.water_mass.remove(&cell);
    }
    if !world.terrain.set_voxel(cell, mat) && mat.is_water() { refresh_surface(world, cell); }
    world.voxel_diffs.insert(cell, mat);
}

//体积和深浅分类一同存档和同步，只有改变分类才刷新寻路。
fn set_mass(world: &mut GameWorld, cell: IVec3, mass: u8) {
    if blocked(world, cell) { return; }
    let old = get_mass(world, cell);
    if old == mass { return; }
    debug_assert!(mass <= MAX_WATER_MASS);
    let mat = if mass == 0 { VoxelMaterial::Air }
        else if mass >= 10 { VoxelMaterial::WaterDeep }
        else { VoxelMaterial::WaterShallow };
    apply_voxel_level(world, cell, mat, mass);
    wetting::changed(world, cell, old, mass);
    if world.net_broadcast_active {
        world.pending_net_voxel_diffs.push((cell, mat));
    }
}

//只将含水格排队，单次结算限量，余下的变化按顺序留给下次水文更新。
fn enqueue_water(world: &mut GameWorld, cell: IVec3) {
    if get_mass(world, cell) > 0 && world.water_queued.insert(cell) {
        world.water_queue.push_back(cell);
    }
}

//水面变化也要唤醒下方水柱旁边的有顶通道。
fn enqueue_neighbors(world: &mut GameWorld, cell: IVec3) {
    for d in DIRS { enqueue_water(world, cell + d); }
    for d in HORIZ {
        let mut p = cell - IVec3::Y;
        let mut in_channel = false;
        while get_mass(world, p) == MAX_WATER_MASS {
            let side = p + d;
            let wet = get_mass(world, side) != 0;
            if wet && !in_channel {
                let cap = connected::top(world, side);
                if blocked(world, cap + IVec3::Y) { enqueue_water(world, cap); }
            }
            in_channel = wet;
            p -= IVec3::Y;
        }
    }
}

//普通和强化水石每次分别移动半格和两格水。
fn step_water_stones(world: &mut GameWorld) {
    use sh_assets::vanilla::geomancy::Geomancy;
    for index in 0..world.furniture.len() {
        let f = &world.furniture[index];
        if !f.built { continue; }
        let Some(Geomancy::Water { rate }) = world.resources.find(&f.uri)
            .and_then(|id| world.resources.get(id).meta.geomancy.as_ref()) else { continue; };
        let base = f.cell;
        if blocked(world, base) { continue; }
        let volume = (rate.abs() * f32::from(MAX_WATER_MASS)).round() as u32;
        if *rate < 0.0 {
            connected::drain(world, base, volume);
        } else {
            connected::fill(world, base, volume);
        }
    }
}

//加速时间时保留小数余量，同一帧可以结算多次。
pub(crate) fn step_water_hydrology(world: &mut GameWorld, dt: f32) {
    let _timing = sh_assets::profile::subsystem("水体", concat!(module_path!(), "::step_water_hydrology"));
    world.water_tick_accum += dt;
    while world.water_tick_accum >= WATER_TICK {
        world.water_tick_accum -= WATER_TICK;
        world.water_ticks += 1;
        step_water_stones(world);
        step_flow(world);
        wetting::evaporate(world);
    }
}

//水流模拟和落水特效共用同一落点，越过空气直达水面或河床上方。
pub fn waterfall_landing(world: &GameWorld, source: IVec3) -> Option<IVec3> {
    let mut below = source - IVec3::Y;
    if blocked(world, below) { return None; }
    while get_mass(world, below) == 0 && !blocked(world, below - IVec3::Y)
        && get_mass(world, below - IVec3::Y) < MAX_WATER_MASS {
        below -= IVec3::Y;
    }
    Some(below)
}

//下落和水平分流结束后，再按连通水面的高度差结算压力。
fn step_flow(world: &mut GameWorld) {
    let mut channels = Vec::new();
    //本轮新入队的格子下个水文步再计算，避免小水池一轮内反复交换。
    let mut budget = WATER_STEP_BUDGET.min(world.water_queue.len());
    while budget > 0 {
        let Some(cell) = world.water_queue.pop_front() else {
            break;
        };
        world.water_queued.remove(&cell);
        budget -= 1;
        let mut mass = get_mass(world, cell);
        if mass == 0 { continue; }
        if let Some(below) = waterfall_landing(world, cell) {
            let old = get_mass(world, below);
            let flow = mass.min(MAX_WATER_MASS - old);
            if flow > 0 {
                mass -= flow;
                set_mass(world, below, old + flow);
                set_mass(world, cell, mass);
                enqueue_water(world, below);
                enqueue_neighbors(world, cell);
                if cell.y - below.y > 1 && flow >= WATERFALL_MIN_FLOW {
                    let y = f32::from(old + flow) / f32::from(MAX_WATER_MASS);
                    let pos = below.as_vec3() + glam::Vec3::new(0.5, y, 0.5);
                    world.events.push(crate::SimEvent::Waterfall { pos, drop: cell.y as f32 + 0.5 - pos.y, mass: flow });
                }
                if mass == 0 { continue; }
                if below.y < cell.y - 1 {
                    enqueue_water(world, cell);
                    continue;
                }
            }
        }

        //向低于当前水位的开放邻格分流。
        let mut open_nbs: [(IVec3, u8); 4] = [(IVec3::ZERO, 0); 4];
        let mut open_cnt = 0usize;
        let mut total_m = u32::from(mass);

        for d in HORIZ {
            let nb = cell + d;
            if blocked(world, nb) { continue; }
            let nm = get_mass(world, nb);
            if nm == 0 && mass < wetting::VOLUME * 2 { continue; }
            if nm < mass {
                open_nbs[open_cnt] = (nb, nm);
                open_cnt += 1;
                total_m += u32::from(nm);
            }
        }

        if open_cnt > 0 {
            let avg = (total_m / (open_cnt as u32 + 1)) as u8;
            let mut moved_any = false;
            for &(nb, nm) in &open_nbs[..open_cnt] {
                if mass <= nm + 1 {
                    continue;
                }
                let want = avg.saturating_sub(nm).max(1).min(mass.saturating_sub(nm) / 2).max(1);
                let flow = if nm == 0 {
                    if mass < wetting::VOLUME * 2 { continue; }
                    want.max(wetting::VOLUME)
                } else { want.min(mass.saturating_sub(1)) };
                if flow > 0 {
                    mass -= flow;
                    set_mass(world, nb, nm + flow);
                    enqueue_water(world, nb);
                    moved_any = true;
                }
            }
            if moved_any {
                set_mass(world, cell, mass);
                enqueue_water(world, cell);
                enqueue_neighbors(world, cell);
                continue;
            }
        }

        if blocked(world, cell + IVec3::Y) {
            channels.push(cell);
        }
    }
    let mut checked = std::collections::HashSet::new();
    for cell in channels {
        if get_mass(world, cell) != 0 {
            connected::equalize(world, cell, &mut checked);
        }
    }
}

//拆墙和开挖都可能让静止水体重新连通。
pub(crate) fn notify_air_opened(world: &mut GameWorld, cell: IVec3) {
    enqueue_neighbors(world, cell);
}

//原版在施工实心块处直接扣除被占用的水格，邻水会在开挖和拆墙后重新流入。
pub(crate) fn terrain_changed(world: &mut GameWorld, cell: IVec3, mat: VoxelMaterial, prior: u8) {
    if prior > 0 {
        world.water_mass.remove(&cell);
        world.wetting.remove(&cell);
    }
    if mat.is_water() { enqueue_water(world, cell); }
    if mat.is_water() || prior > 0 { enqueue_neighbors(world, cell); }
}
