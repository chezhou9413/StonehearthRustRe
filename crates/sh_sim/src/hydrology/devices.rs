use sh_assets::i18n as lang;
use std::collections::HashSet;
use glam::IVec3;
use sh_assets::water::Device;
use super::{GameWorld, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

//零为停机或开闸，正负一分别表示正向和反向。流量使用同一方向约定。
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct DeviceState {
    pub mode: i8,
    pub moved: i8,
    pub length: u8,
    pub direction: u8,
    pub stored: u16,
}

impl DeviceState {
    //方向 0 向上，其余四项按局部坐标每次转九十度。
    pub fn axis(self) -> IVec3 {
        [IVec3::Y, IVec3::NEG_Z, IVec3::NEG_X, IVec3::Z, IVec3::X][self.direction as usize]
    }
}

impl crate::PlacedFurniture {
    //每段管道和末端排水口共用同一条旋转后的轴线。
    pub fn pipe_axis(&self) -> IVec3 {
        self.rotate_offset(self.water_device.axis())
    }

    //静止和工作中的管道共用模型。
    pub fn pipe_model<'a>(&self, resources: &'a sh_assets::defs::ResourceCatalog) -> Option<&'a str> {
        if !self.built || self.water_device.length == 0 { return None; }
        let pipe = resources.water.pipes.get(&resources.find(&self.uri)?)?;
        Some(if self.water_device.direction == 0 { &pipe.vertical } else { &pipe.horizontal })
    }

    //快照中的方向、长度与存水不能超过设备定义。
    pub(crate) fn valid_pipe(&self, world: &GameWorld) -> bool {
        let state = self.water_device;
        if state.length == 0 && state.direction == 0 && state.stored == 0 { return true; }
        state.direction <= 4 && world.resources.find(&self.uri).and_then(|rid| world.resources.water.pipes.get(&rid))
            .is_some_and(|p| state.length <= p.max_length && state.stored <= p.capacity)
    }
}

//闸门从局部左下角开始逐列展开，随家具整体旋转。
fn gate_cells([x, y, z]: [i32; 3], [w, h]: [u8; 2]) -> impl Iterator<Item = [i32; 3]> {
    (0..i32::from(w)).flat_map(move |dx| (0..i32::from(h)).map(move |dy| [x + dx, y + dy, z]))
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
    capacity: u16,
    discharge: u8,
}

impl GameWorld {
    //拆泵时把储水还给现场的空格，搬运时不把同一份水带到下一个位置。
    pub(crate) fn empty_pump(&mut self, fixture: &mut crate::PlacedFurniture) {
        let mut left = std::mem::take(&mut fixture.water_device.stored);
        if left == 0 { return; }
        for dy in [0, -1, 1] {
            for dx in -2..=2 {
                for dz in -2..=2 {
                    let p = fixture.cell + IVec3::new(dx, dy, dz);
                    if !self.terrain.in_bounds(p.x, p.y, p.z) || blocked(self, p) { continue; }
                    let old = get_mass(self, p);
                    let n = left.min(u16::from(MAX_WATER_MASS - old));
                    if n == 0 { continue; }
                    set_mass(self, p, old, old + n as u8);
                    enqueue_water(self, p);
                    left -= n;
                    if left == 0 { return; }
                }
            }
        }
        log::warn!("{}", lang::trf("sim.hydrology.dismantling_pumps_s_full_s", &[format_args!("{}", fixture.id), format_args!("{left}")]));
    }

    //伸管和缩管在房主端重新检查归属、长度、边界和沿途实心格。
    pub fn can_set_water_pipe(&self, owner: u8, ns: &str, id: u32, direction: u8, length: u8) -> bool {
        if direction > 4 || !self.can_set_water_device(owner, ns, id, 0) { return false; }
        let f = self.furniture.iter().find(|f| f.id == id).unwrap();
        let Some(pipe) = self.resources.find(&f.uri).and_then(|rid| self.resources.water.pipes.get(&rid)) else { return false };
        if length == 0 { return direction == 0; }
        if length > pipe.max_length { return false; }
        let axis = f.rotate_offset(DeviceState { direction, ..Default::default() }.axis());
        (1..=i32::from(length) + 1).all(|n| {
            let p = f.cell + axis * n;
            self.terrain.in_bounds(p.x, p.y, p.z) && !blocked(self, p)
        })
    }

    //调整管路保留当前开关、换向与存水。
    pub fn set_water_pipe(&mut self, owner: u8, ns: &str, id: u32, direction: u8, length: u8) {
        if !self.can_set_water_pipe(owner, ns, id, direction, length) { return; }
        let f = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
        f.water_device.direction = direction;
        f.water_device.length = length;
        f.water_device.moved = 0;
        self.water_work.devices.layout = None;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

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
            Device::Gate { cell, size } => mode == 1 && gate_cells(cell, size).all(valid),
        })
    }

    //只改变模式，水量统一等到下一水文步结算。
    pub fn set_water_device(&mut self, owner: u8, ns: &str, id: u32, mode: i8) {
        if !self.can_set_water_device(owner, ns, id, mode) { return; }
        let f = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
        if f.water_device.mode == mode { return; }
        f.water_device.mode = mode;
        f.water_device.moved = 0;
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
        let Some(rid) = world.resources.find(&f.uri) else { continue };
        let Some((_, device)) = world.resources.water.devices.get(&rid) else { continue };
        let port = |v| f.cell + f.rotate_offset(IVec3::from_array(v));
        match *device {
            Device::Gate { cell, size } => network.closed.extend(gate_cells(cell, size).map(port)),
            Device::Pump { intake, outlet, flow } => {
                let pipe = world.resources.water.pipes.get(&rid);
                let outlet = if f.water_device.length == 0 { port(outlet) } else {
                    f.cell + f.pipe_axis() * (i32::from(f.water_device.length) + 1)
                };
                let (source, target) = if mode > 0 { (port(intake), outlet) } else { (outlet, port(intake)) };
                let (capacity, discharge) = pipe.map_or((0, flow), |p| (p.capacity, p.discharge));
                network.pumps.push(Pump { index, source, target, flow, capacity, discharge });
            }
        }
    }
    network.pumps.sort_unstable_by_key(|pump| world.furniture[pump.index].id);
    let mut changed: Vec<_> = network.closed.symmetric_difference(&old).copied().collect();
    changed.sort_unstable_by_key(|p| p.to_array());
    for cell in changed {
        if world.water_work.devices.closed.contains(&cell) {
            world.water_work.disconnect(cell);
            world.water_work.wetting.disturb(cell);
            enqueue_neighbors(world, cell);
        } else {
            super::notify_air_opened(world, cell);
            enqueue_water(world, cell);
        }
    }
}

//出水先使用已有存水，再从水源补充。无储水槽的泵只取两端都能接受的水量。
fn transfer(world: &mut GameWorld, pump: Pump) -> u8 {
    let Pump { index, source, target, flow, capacity, discharge } = pump;
    let f = &world.furniture[index];
    if f.water_device.length > 0 {
        let axis = f.pipe_axis();
        if (1..=i32::from(f.water_device.length)).any(|n| blocked(world, f.cell + axis * n)) { return 0; }
    }
    let old = get_mass(world, target);
    let room = if world.terrain.in_bounds(target.x, target.y, target.z) && !blocked(world, target)
        && (old > 0 || world.terrain.get(target.x, target.y, target.z).is_air()) {
        discharge.min(MAX_WATER_MASS - old)
    } else { 0 };
    let supply = get_mass(world, source);
    let stored = world.furniture[index].water_device.stored;
    let take = u16::from(flow.min(supply)).min(capacity - stored + u16::from(room)) as u8;
    let give = u16::from(room).min(stored + u16::from(take)) as u8;
    if take > 0 {
        set_mass(world, source, supply, supply - take);
        enqueue_neighbors(world, source);
    }
    if give > 0 {
        set_mass(world, target, old, old + give);
        enqueue_water(world, target);
    }
    if take != give {
        world.furniture[index].water_device.stored = stored + u16::from(take) - u16::from(give);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    give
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
