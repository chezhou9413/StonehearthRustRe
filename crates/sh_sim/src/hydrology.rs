use glam::IVec3;

use crate::voxel_world::{NAV_BUILT_SOLID, NAV_TERRAIN_SOLID, VoxelMaterial};
use crate::world::GameWorld;

mod connected;
mod devices;
pub use devices::DeviceState;
mod stones;
mod wetting;
pub(crate) use stones::WaterWork;

pub use sh_assets::vanilla::hydrology::MAX_WATER_MASS;
pub const WATER_TICK: f32 = crate::calendar::SIM_SECONDS_PER_HOUR * sh_assets::vanilla::hydrology::TICK_SECONDS as f32 / 3600.0;
//只要仍有水量落下就显示瀑布，粒子密度按实际流量变化。
pub const WATERFALL_MIN_FLOW: u8 = 1;
const WATER_STEP_BUDGET: usize = 128;
const HORIZ: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];
const DIRS: [IVec3; 6] = [IVec3::Y, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::NEG_Y];

//关闭的水闸只阻水，不改变地形和寻路。
#[inline]
fn blocked(world: &GameWorld, cell: IVec3) -> bool {
    cell.y <= 0 || world.terrain.nav_flags(cell.x, cell.y, cell.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID) != 0
        || world.water_work.devices.closed.contains(&cell)
}

//整格深水和半格浅水直接由材质表示，稀疏表只记录偏离默认水位的格子。
#[inline]
fn material_mass(mat: VoxelMaterial) -> u8 {
    match mat {
        VoxelMaterial::WaterDeep => MAX_WATER_MASS,
        VoxelMaterial::WaterShallow => MAX_WATER_MASS / 2,
        _ => 0,
    }
}

//空地与固体没有水量，只有含水格才需要检查建筑占地。
#[inline]
pub fn get_mass(world: &GameWorld, cell: IVec3) -> u8 {
    let initial = material_mass(world.terrain.get(cell.x, cell.y, cell.z));
    if initial == 0 || blocked(world, cell) { return 0; }
    world.water_mass.get(&cell).copied().unwrap_or(initial)
}

//关闭闸门时水仍留在格内。联机和只读体积查询需要这份实际水量。
pub fn stored_mass(world: &GameWorld, cell: IVec3) -> u8 {
    let initial = material_mass(world.terrain.get(cell.x, cell.y, cell.z));
    if initial == 0 { return 0; }
    world.water_mass.get(&cell).copied().unwrap_or(initial)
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
    if mat.is_water() && mass != material_mass(mat) {
        world.water_mass.insert(cell, mass);
    } else {
        world.water_mass.remove(&cell);
    }
    if !world.terrain.set_voxel(cell, mat) && mat.is_water() { refresh_surface(world, cell); }
    world.remember_voxel(cell, mat);
}

//体积和深浅分类一同存档和同步，只有改变分类才刷新寻路。
fn set_mass(world: &mut GameWorld, cell: IVec3, old: u8, mass: u8) {
    if old == mass { return; }
    debug_assert_eq!(old, get_mass(world, cell));
    debug_assert!(!blocked(world, cell));
    debug_assert!(mass <= MAX_WATER_MASS);
    let mat = if mass == 0 { VoxelMaterial::Air }
        else if mass >= 10 { VoxelMaterial::WaterDeep }
        else { VoxelMaterial::WaterShallow };
    apply_voxel_level(world, cell, mat, mass);
    world.water_work.irrigation.changed(cell);
    if mass == 0 { world.water_work.disconnect(cell); }
    wetting::changed(world, cell, old, mass);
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
    let mut p = cell - IVec3::Y;
    let mut in_channel = [false; 4];
    while get_mass(world, p) == MAX_WATER_MASS {
        for (i, d) in HORIZ.into_iter().enumerate() {
            let side = p + d;
            let wet = get_mass(world, side) != 0;
            if wet && !in_channel[i] {
                let cap = connected::top(world, side);
                if blocked(world, cap + IVec3::Y) { enqueue_water(world, cap); }
            }
            in_channel[i] = wet;
        }
        p -= IVec3::Y;
    }
}

//加速时间时保留小数余量，同一帧可以结算多次。
pub(crate) fn step_water_hydrology(world: &mut GameWorld, dt: f32) {
    let _timing = sh_assets::profile::subsystem("sim.hydrology.water", concat!(module_path!(), "::step_water_hydrology"));
    world.water_tick_accum += dt;
    while world.water_tick_accum >= WATER_TICK {
        world.water_tick_accum -= WATER_TICK;
        world.water_ticks += 1;
        devices::step(world);
        step_flow(world);
        wetting::evaporate(world);
        //水石响应本轮水文更新完成事件，产生的水量从下一步开始流动。
        stones::step(world);
        //水流按原步长模拟，农田水量信号按房主设定合并处理。
        let interval = if world.ace_enabled() { u64::from(world.town(0).preferences.water_signal_update_frequency) } else { 1 };
        if world.water_ticks.is_multiple_of(interval) { world.refresh_irrigation(); }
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
    if world.water_queue.is_empty() && world.water_work.pressure.root.is_none() { return; }
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::step_flow"));
    let rules = world.resources.hydrology();
    let mut channels = [IVec3::ZERO; WATER_STEP_BUDGET];
    let mut falls = (!world.resources.mechanical.is_empty()).then(crate::mechanical::Waterfalls::default);
    let mut count = 0;
    //本轮新入队的格子下个水文步再计算，避免小水池一轮内反复交换。
    let mut budget = WATER_STEP_BUDGET.min(world.water_queue.len());
    sh_assets::profile::count("sim.hydrology.number_water_treatment_cells", budget);
    while budget > 0 {
        let Some(cell) = world.water_queue.pop_front() else {
            break;
        };
        world.water_queued.remove(&cell);
        budget -= 1;
        let mut mass = get_mass(world, cell);
        if mass == 0 { continue; }
        //没有基岩的列向世界外排水，避免在虚空底部堆积水层。
        if cell.y == 1 && !world.terrain.is_solid_support(cell.x, 0, cell.z) {
            set_mass(world, cell, mass, 0);
            enqueue_neighbors(world, cell);
            continue;
        }
        if let Some(below) = waterfall_landing(world, cell) {
            let old = get_mass(world, below);
            let flow = mass.min(MAX_WATER_MASS - old);
            if flow > 0 {
                set_mass(world, below, old, old + flow);
                set_mass(world, cell, mass, mass - flow);
                mass -= flow;
                enqueue_water(world, below);
                enqueue_neighbors(world, cell);
                if cell.y - below.y > 1 && let Some(falls) = &mut falls {
                    falls.record(cell, below, flow);
                }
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
        let mut open_nbs = [(IVec3::ZERO, 0u8, false); 4];
        let mut open_cnt = 0usize;
        let mut total_m = u32::from(mass);
        let mut higher_neighbor = false;
        let mut dry_front = false;

        for d in HORIZ {
            let nb = cell + d;
            if blocked(world, nb) { continue; }
            let nm = get_mass(world, nb);
            higher_neighbor |= nm > mass;
            if nm < mass {
                let lower = nm == 0 && !blocked(world, nb - IVec3::Y)
                    && get_mass(world, nb - IVec3::Y) < MAX_WATER_MASS;
                if nm == 0 && mass < rules.wetting && !lower {
                    //沟口尚不足以润湿下一格时，让连通湖面参与补水。
                    dry_front = true;
                    continue;
                }
                open_nbs[open_cnt] = (nb, nm, lower);
                open_cnt += 1;
                total_m += u32::from(nm);
            }
        }

        if open_cnt > 0 {
            let avg = (total_m / (open_cnt as u32 + 1)) as u8;
            let before = mass;
            for &(nb, nm, lower) in &open_nbs[..open_cnt] {
                if lower && mass <= rules.wetting {
                    //低处还有容量时，浅水也能越过沟沿，落入下一层后再横向铺开。
                    set_mass(world, nb, 0, mass);
                    enqueue_water(world, nb);
                    mass = 0;
                    break;
                }
                if mass <= nm + 1 {
                    continue;
                }
                let want = avg.saturating_sub(nm).max(1).min(rules.pressure_flow(i32::from(mass - nm)));
                let flow = if nm == 0 {
                    if want == 0 || mass < rules.wetting { continue; }
                    //平地保留一半给入口，避免刚流入的水又回流。瀑布口按设定流量注水。
                    let edge = if lower { rules.waterfall.min(mass - 1) } else { rules.wetting.min(mass / 2) };
                    want.max(edge)
                } else { want };
                if flow > 0 {
                    mass -= flow;
                    set_mass(world, nb, nm, nm + flow);
                    enqueue_water(world, nb);
                }
            }
            if before != mass {
                set_mass(world, cell, before, mass);
                enqueue_water(world, cell);
                enqueue_neighbors(world, cell);
                continue;
            }
        }

        //相邻水位只差一份时局部分流已经停止，但远处湖面可能仍有余量。
        if blocked(world, cell + IVec3::Y) || ((higher_neighbor || dry_front) && get_mass(world, cell + IVec3::Y) == 0) {
            channels[count] = cell;
            count += 1;
        }
    }
    if let Some(falls) = falls { falls.apply(world); }
    connected::equalize(world, &channels[..count]);
}

//拆墙和开挖都可能让静止水体重新连通。
pub(crate) fn notify_air_opened(world: &mut GameWorld, cell: IVec3) {
    world.water_work.wetting.disturb(cell);
    enqueue_neighbors(world, cell);
}

//在施工实心块处直接扣除被占用的水格，邻水会在开挖和拆墙后重新流入。
pub(crate) fn terrain_changed(world: &mut GameWorld, cell: IVec3, mat: VoxelMaterial, prior: u8) {
    world.water_work.irrigation.changed(cell);
    world.water_work.wetting.disturb(cell);
    if prior > 0 || mat.is_solid() { world.water_work.disconnect(cell); }
    if prior > 0 {
        world.water_mass.remove(&cell);
        world.wetting.remove(&cell.to_array());
    }
    if mat.is_water() { enqueue_water(world, cell); }
    if !mat.is_air() && (mat.is_water() || prior > 0) { enqueue_neighbors(world, cell); }
}
