use std::collections::HashSet;
use glam::IVec3;
use sh_assets::water::Device;
use super::{GameWorld, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

//零为停机或开闸，正负一分别表示正向和反向。流量使用同一方向约定。
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceState {
    pub mode: i8,
    pub moved: i8,
}

//仅在摆放或操作设备时解析家具位置，运行中直接使用世界坐标。
#[derive(Default)]
pub(super) struct Network {
    layout: Option<(u64, usize)>,
    pumps: Vec<Pump>,
    pub closed: HashSet<IVec3>,
}

#[derive(Clone, Copy)]
struct Pump {
    index: usize,
    source: IVec3,
    target: IVec3,
    flow: u8,
}

impl GameWorld {
    //服务端只接受本城已安装且属于调用包的水利设备。
    pub fn can_set_water_device(&self, owner: u8, ns: &str, id: u32, mode: i8) -> bool {
        let Some(f) = self.furniture.iter().find(|f| f.id == id && f.built && f.owner == owner
            && !f.should_restock && !self.fixture_relocating(id) && !self.dismantling_fixture(f)) else { return false };
        let Some((package, device)) = self.resources.find(&f.uri)
            .and_then(|rid| self.resources.water.devices.get(&rid)) else { return false };
        let valid = |offset| {
            let p = f.cell + f.rotate_offset(IVec3::from_array(offset));
            p.y > 0 && self.terrain.in_bounds(p.x, p.y, p.z)
        };
        package == ns && (mode == 0 || match *device {
            Device::Pump { intake, outlet, .. } => matches!(mode, -1 | 1) && valid(intake) && valid(outlet),
            Device::Gate { cell } => mode == 1 && valid(cell),
        })
    }

    //只改变模式，水量统一等到下一水文步结算。
    pub fn set_water_device(&mut self, owner: u8, ns: &str, id: u32, mode: i8) {
        if !self.can_set_water_device(owner, ns, id, mode) { return; }
        let f = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
        if f.water_device.mode == mode { return; }
        f.water_device = DeviceState { mode, moved: 0 };
        self.water_work.devices.layout = None;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

//重叠的闸门全部打开后才唤醒水格。按坐标唤醒，避免哈希顺序影响流动。
fn refresh(world: &mut GameWorld) {
    let layout = (world.spatial.layout.furniture, world.furniture.len());
    let network = &mut world.water_work.devices;
    if network.layout == Some(layout) { return; }
    network.layout = Some(layout);
    network.pumps.clear();
    let old = std::mem::take(&mut network.closed);
    for (index, f) in world.furniture.iter().enumerate() {
        let mode = f.water_device.mode;
        if !f.built || mode == 0 { continue; }
        let Some((_, device)) = world.resources.find(&f.uri)
            .and_then(|rid| world.resources.water.devices.get(&rid)) else { continue };
        let port = |v| f.cell + f.rotate_offset(IVec3::from_array(v));
        match *device {
            Device::Gate { cell } => { network.closed.insert(port(cell)); }
            Device::Pump { intake, outlet, flow } => {
                let (source, target) = if mode > 0 { (port(intake), port(outlet)) } else { (port(outlet), port(intake)) };
                network.pumps.push(Pump { index, source, target, flow });
            }
        }
    }
    network.pumps.sort_unstable_by_key(|pump| world.furniture[pump.index].id);
    let mut changed: Vec<_> = network.closed.symmetric_difference(&old).copied().collect();
    changed.sort_unstable_by_key(|p| p.to_array());
    for cell in changed {
        if world.water_work.devices.closed.contains(&cell) {
            world.water_work.lost_water(cell, true);
            world.water_work.wetting.disturb(cell);
            enqueue_neighbors(world, cell);
        } else {
            super::notify_air_opened(world, cell);
            enqueue_water(world, cell);
        }
    }
}

//每次只移动两端都能容纳的水量，禁止把泥土或实体建筑替换成水。
fn transfer(world: &mut GameWorld, pump: Pump) -> u8 {
    let Pump { source, target, flow, .. } = pump;
    if !world.terrain.in_bounds(target.x, target.y, target.z) || blocked(world, target) { return 0; }
    let mat = world.terrain.get(target.x, target.y, target.z);
    if !mat.is_air() && !mat.is_water() { return 0; }
    let supply = get_mass(world, source);
    let old = get_mass(world, target);
    let moved = flow.min(supply).min(MAX_WATER_MASS - old);
    if moved == 0 { return 0; }
    set_mass(world, source, supply, supply - moved);
    set_mass(world, target, old, old + moved);
    enqueue_neighbors(world, source);
    enqueue_water(world, target);
    moved
}

//超出预算的泵轮流运行，游标由已存档的水文步推导。
pub(super) fn step(world: &mut GameWorld) {
    if world.resources.water.devices.is_empty() { return; }
    refresh(world);
    let count = world.water_work.devices.pumps.len();
    let limit = count.min(super::WATER_STEP_BUDGET);
    for i in 0..limit {
        let start = (world.water_ticks as usize - 1) % count * limit;
        let pump = world.water_work.devices.pumps[(start + i) % count];
        let moved = transfer(world, pump) as i8;
        let state = &mut world.furniture[pump.index].water_device;
        if state.moved != moved * state.mode {
            state.moved = moved * state.mode;
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
    }
}
