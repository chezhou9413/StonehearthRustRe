use std::{cmp::Reverse, collections::HashMap};
use glam::IVec3;
use sh_assets::{mechanical::{Process, Rule, Storage}, native::abi};
use crate::{GameWorld, PlacedFurniture, ResourceId, hydrology};

mod production;
mod storage;
mod wheel;
pub(crate) use wheel::Waterfalls;

//动力每五个模拟步分配一次，工时沿用世界步数。
const PERIOD: u32 = 5;

//设备停机保留未完成的进度，面板只读取上次已结算的同一份状态。
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Device {
    pub kind: ResourceId,
    pub enabled: bool,
    pub recipe: u16,
    pub progress: u32,
    partial: u16,
    pub completed: u64,
    pub status: i64,
    pub network: u32,
    pub supply: u64,
    pub demand: u64,
    pub used: u64,
    pub generated: u16,
    pub received: u16,
    pub flow: i32,
    pending_flow: i32,
}

impl Device {
    //安装与读档后首次结算前均不发放动力。
    pub(crate) fn new(kind: ResourceId) -> Self {
        Self { kind, enabled: true, recipe: 0, progress: 0, partial: 0, completed: 0, status: abi::MACHINE_IDLE,
            network: 0, supply: 0, demand: 0, used: 0, generated: 0, received: 0, flow: 0, pending_flow: 0 }
    }

    //停用时移出网络，保留本机生产记录。
    fn disconnect(&mut self) {
        self.network = 0;
        self.supply = 0;
        self.demand = 0;
        self.used = 0;
        self.generated = 0;
        self.received = 0;
        self.flow = 0;
        self.pending_flow = 0;
        self.status = abi::MACHINE_OFF;
    }
}

//记录家具索引，交换删除、迁址和转向都使对应城镇的连线失效。
#[derive(Clone, Copy, PartialEq)]
struct Node {
    index: usize,
    id: u32,
    cell: IVec3,
    yaw: f32,
    extensions: [u8; 6],
    kind: ResourceId,
    recipe: u16,
}

#[derive(Default)]
struct Grid {
    nodes: Vec<Node>,
    circuits: Vec<Circuit>,
}

#[derive(Default)]
pub(crate) struct Networks {
    grids: HashMap<u8, Grid>,
}

//分组只保存家具下标。编号用当前连通组中最小的实体编号。
#[derive(Default)]
struct Circuit {
    id: u32,
    members: Vec<usize>,
    processors: Vec<usize>,
    sources: Vec<usize>,
    sinks: Vec<usize>,
}

//端口与水轮取样点使用相同的局部坐标。
fn target(f: &PlacedFurniture, offset: [i16; 3]) -> IVec3 {
    f.cell + f.rotate_offset(IVec3::from_array(offset.map(i32::from)))
}

//取样位置出界或进水不足时水轮停转，不改变水体。
fn generate(world: &GameWorld, f: &PlacedFurniture, rule: &Rule) -> u16 {
    if let Some(w) = &rule.wheel {
        return wheel::output(world, f, w, rule.output);
    }
    let sample = |offset| {
        let p = target(f, offset);
        world.terrain.in_bounds(p.x, p.y, p.z).then(|| hydrology::get_mass(world, p))
    };
    if let Some(w) = &rule.water {
        let Some(level) = sample(w.cell) else { return 0 };
        if level < w.minimum || w.downstream.is_some_and(|d| sample(d).is_none_or(|n| n >= level)) {
            return 0;
        }
    }
    rule.output
}

//实体入网时已经校验了定义，同一存档只接受一致的设备目录。
fn rule(world: &GameWorld, i: usize) -> &Rule {
    &world.resources.mechanical[&world.furniture[i].mechanical.as_ref().unwrap().kind]
}

//参与分配的加工设备在建网和每次切换时都已核对配方下标。
fn process(world: &GameWorld, i: usize) -> &Process {
    let device = world.furniture[i].mechanical.as_ref().unwrap();
    &world.resources.mechanical[&device.kind].processes[usize::from(device.recipe)]
}

impl Grid {
    //端口按本地朝向旋转，双向匹配后才允许共享动力和库存。
    fn connect(&mut self, world: &GameWorld, nodes: Vec<Node>) {
        if self.nodes == nodes { return; }
        self.nodes = nodes;
        self.circuits.clear();
        let mut cells: HashMap<IVec3, Vec<usize>> = HashMap::new();
        for node in &self.nodes {
            for p in world.furniture[node.index].mechanical_cells(&world.resources) {
                cells.entry(p).or_default().push(node.index);
            }
        }
        let mut seen = std::collections::HashSet::new();
        for node in &self.nodes {
            if !seen.insert(node.index) { continue; }
            let mut net = Circuit { id: node.id, ..Default::default() };
            let mut pending = vec![node.index];
            while let Some(i) = pending.pop() {
                let f = &world.furniture[i];
                let def = rule(world, i);
                net.members.push(i);
                net.id = net.id.min(f.id);
                if !def.processes.is_empty() { net.processors.push(i); }
                if matches!(def.storage, Some(Storage::Input | Storage::Shared)) { net.sources.push(i); }
                if matches!(def.storage, Some(Storage::Output | Storage::Shared)) { net.sinks.push(i); }
                for origin in f.mechanical_cells(&world.resources) {
                    for &port in &def.ports {
                        let end = origin + f.rotate_offset(IVec3::from_array(port.map(i32::from)));
                        let Some(neighbors) = cells.get(&end) else { continue };
                        for &j in neighbors {
                            if seen.contains(&j) { continue; }
                            let other = &world.furniture[j];
                            if rule(world, j).ports.iter().any(|&p|
                                end + other.rotate_offset(IVec3::from_array(p.map(i32::from))) == origin) {
                                seen.insert(j);
                                pending.push(j);
                            }
                        }
                    }
                }
            }
            net.processors.sort_unstable_by_key(|&i|
                (Reverse(process(world, i).priority), world.furniture[i].id));
            net.sources.sort_unstable_by_key(|&i| world.furniture[i].id);
            net.sinks.sort_unstable_by_key(|&i| world.furniture[i].id);
            self.circuits.push(net);
        }
        self.circuits.sort_unstable_by_key(|net| net.id);
    }
}

impl GameWorld {
    //换配方清除未完成的工时。本轮之前未扣除原料，不需要退料或移交预约。
    pub fn set_machine_recipe(&mut self, owner: u8, id: u32, recipe: u16) {
        let Some(d) = self.furniture.iter_mut().find(|f| f.owner == owner && f.id == id && f.built)
            .and_then(|f| f.mechanical.as_mut()) else { return };
        if d.recipe == recipe || usize::from(recipe) >= self.resources.mechanical[&d.kind].processes.len() { return; }
        d.recipe = recipe;
        d.progress = 0;
        d.partial = 0;
        d.received = 0;
        if d.enabled { d.status = abi::MACHINE_IDLE; }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //宿主按调用方归属再次检查，关机立即停止本设备的连接和进度。
    pub fn set_machine_enabled(&mut self, owner: u8, id: u32, enabled: bool) {
        let Some(d) = self.furniture.iter_mut().find(|f| f.owner == owner && f.id == id && f.built)
            .and_then(|f| f.mechanical.as_mut()) else { return };
        if d.enabled == enabled { return; }
        d.enabled = enabled;
        if !enabled { d.disconnect(); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //只有权威端推进生产。没有设备定义的世界不遍历家具。
    pub(crate) fn step_mechanical(&mut self) {
        if self.resources.mechanical.is_empty() || self.tick_count % u64::from(PERIOD) != 0 { return; }
        let mut towns = std::collections::BTreeMap::<u8, Vec<Node>>::new();
        let mut changed = false;
        for index in 0..self.furniture.len() {
            let f = &self.furniture[index];
            let Some(d) = &f.mechanical else { continue };
            if !f.built || !d.enabled || f.should_restock || self.dismantling_fixture(f) || self.fixture_relocating(f.id) {
                if d.status != abi::MACHINE_OFF {
                    self.furniture[index].mechanical.as_mut().unwrap().disconnect();
                    changed = true;
                }
                continue;
            }
            towns.entry(f.owner).or_default().push(Node {
                index, id: f.id, cell: f.cell, yaw: f.yaw, kind: d.kind, recipe: d.recipe,
                extensions: f.extensions,
            });
        }
        let mut networks = std::mem::take(&mut self.mechanical);
        networks.grids.retain(|owner, _| towns.contains_key(owner));
        for (owner, nodes) in towns {
            let grid = networks.grids.entry(owner).or_default();
            grid.connect(self, nodes);
            let mut stock = production::Stock::new(self, owner, &grid.circuits);
            for net in &grid.circuits {
                let mut supply = 0;
                let mut demand = 0;
                for &i in &net.members {
                    let def = rule(self, i);
                    let amount = generate(self, &self.furniture[i], def);
                    supply += u64::from(amount);
                    if !def.processes.is_empty() { demand += u64::from(process(self, i).power); }
                    let d = self.furniture[i].mechanical.as_mut().unwrap();
                    changed |= d.generated != amount || d.flow != d.pending_flow;
                    d.flow = std::mem::take(&mut d.pending_flow);
                    d.generated = amount;
                }
                let used = stock.allocate(self, net, supply, &mut changed);
                for &i in &net.members {
                    let d = self.furniture[i].mechanical.as_mut().unwrap();
                    changed |= (d.network, d.supply, d.demand, d.used) != (net.id, supply, demand, used);
                    (d.network, d.supply, d.demand, d.used) = (net.id, supply, demand, used);
                    if d.status == abi::MACHINE_OFF { d.status = abi::MACHINE_IDLE; }
                }
            }
            stock.commit(self, owner);
        }
        self.mechanical = networks;
        if changed { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
    }
}
