pub mod actors;
pub mod objects;
mod routes;
mod storage;
pub mod host;
mod terrain;

use actors::{Motion, Parts};
use glam::{DVec3, IVec3, Vec3};
use ironvoxel::{
    MapId, SimulationRate, WorldManager,
    ecs::{Entities, EntityId, Ids, Schedule},
    runtime::FixedStep,
    stream::{Interest, REGION_SIZE, RegionKey, Stream},
};
use ironvoxel_io::entity_regions::EntityRegions;
use std::{num::NonZeroU32, path::PathBuf, time::Duration};

const BELOW: MapId = MapId(1);
const REGION_LIMIT: usize = 160;
const TICK: FixedStep = FixedStep { seconds: 0.05, max_steps: 5, budget: Duration::from_millis(6) };

//零号为空气，颜色使用线性空间。
pub const MATERIALS: [(&str, [f32; 3]); 7] = [
    ("空气", [0.0; 3]),
    ("草地", [0.22, 0.50, 0.105]),
    ("砂岩", [0.68, 0.45, 0.22]),
    ("页岩", [0.26, 0.31, 0.40]),
    ("赤陶", [0.65, 0.17, 0.08]),
    ("积雪", [0.9, 0.93, 1.0]),
    ("松木", [0.29, 0.12, 0.042]),
];

//每个场景独立保存光照和材质。网格缓存由视图自行管理。
#[derive(Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Scene {
    pub name: String,
    pub colors: [[f32; 3]; 7],
    pub sun: f32,
}

//历史记录使用绝对格坐标，各地图有自己的焦点和撤销栈。
pub struct Level {
    id: MapId,
    pub stream: Stream<u8>,
    pub scene: Scene,
    pub objects: objects::Objects,
    pub registry: std::sync::Arc<ironvoxel_io::sdk::Registry>,
    pub focus: DVec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub actors: Entities<Parts>,
    pub regions: EntityRegions,
    pub notice: String,
    routes: [routes::Routes; 4],
    planning: ironvoxel::ai::Decisions,
    route_tick: u64,
    pub(crate) dirty: bool,
    history: Vec<(IVec3, u8)>,
    undo_pending: bool,
    requested: Vec<Interest>,
}

impl Level {
    //深井使用独立的垂直视距和光照。
    pub fn is_depth(&self) -> bool { self.id > BELOW }

    //以焦点所在区域作为渲染原点，绝对坐标不直接转为单精度。
    pub fn anchor(&self) -> IVec3 {
        RegionKey::at(self.focus.floor().as_ivec3()).origin()
    }

    //将投影与拾取保持在同一个局部坐标系中。
    pub fn target(&self) -> Vec3 {
        (self.focus - self.anchor().as_dvec3()).as_vec3()
    }

    //保留整型坐标边缘的邻格采样和射线长度。
    pub fn pan(&mut self, delta: Vec3) {
        let limit = DVec3::splat((i32::MAX - 2048) as f64);
        self.focus = (self.focus + delta.as_dvec3()).clamp(-limit, limit);
    }

    //优先保留操作区域和正在行进的实体，再加载镜头外围。切图后闲置地图可完全卸载。
    fn sync(&mut self, visible: bool, selected: Option<EntityId>, ids: &Ids, readonly: bool) -> Result<(), String> {
        let mut sources = Vec::new();
        if visible || self.undo_pending {
            let center = RegionKey::at(self.focus.floor().as_ivec3());
            sources.push(Interest { center, radius: 1, vertical: 1, priority: 0 });
            let radius = (self.distance / REGION_SIZE as f32).ceil() as i32 + 1;
            if self.is_depth() {
                //先保留井壁和视线下方的通道，避免远处水平分区挤掉井底。
                let [x, y, z] = RegionKey::at(self.focus.floor().as_ivec3() - IVec3::new(32, 0, 32)).0;
                for dx in 0..=1 {
                    for dz in 0..=1 {
                        let shaft = RegionKey([x + dx, y - 2, z + dz]);
                        sources.push(Interest { center: shaft, radius: 1, vertical: 4, priority: 3 });
                    }
                }
            }
            sources.push(Interest { center, radius, vertical: 0, priority: u8::MAX });
        }
        if let Some(pos) = selected.and_then(|id| self.actors.position(id)) {
            sources.push(Interest { center: RegionKey::at(pos), radius: 0, vertical: 0, priority: 0 });
        }
        let mut centers = std::collections::BTreeSet::new();
        for id in self.actors.column::<Motion>().keys() {
            let center = RegionKey::at(self.actors.positions()[id]);
            if centers.insert(center) {
                sources.push(Interest { center, radius: 1, vertical: 1, priority: centers.len().min(254) as u8 });
                if centers.len() == REGION_LIMIT { break; }
            }
        }
        let changed = self.requested != sources;
        if changed {
            self.stream.request_bounded(Interest::merge(sources.iter().copied()), REGION_LIMIT)?;
        }
        self.stream.poll(3)?;
        if self.regions.sleeping_regions() != 0 {
            for (key, _) in self.stream.loaded().iter() {
                if self.stream.requested(key) {
                    self.regions.wake(key, &mut self.actors, ids)?;
                }
            }
        }
        if !readonly && (changed || sources.is_empty() && !self.actors.positions().is_empty()) {
            let moving = self.actors.column::<Motion>().keys().copied().collect::<std::collections::BTreeSet<_>>();
            self.regions.sleep(&mut self.actors, |id, key| self.stream.requested(key) || moving.contains(&id))?;
        }
        self.requested = sources;
        if self.undo_pending
            && self.history.last().is_some_and(|(p, _)| self.stream.loaded().contains(RegionKey::at(*p)))
        {
            self.undo();
        }
        Ok(())
    }

    //把有效编辑记录到当前地图。
    pub fn paint(&mut self, pos: IVec3, value: u8) {
        if self.undo_pending || !self.stream.requested(RegionKey::at(pos)) || !self.editable(pos, value) {
            return;
        }
        if let Some(old) = self.stream.replace_cell(pos, value)
            && old != value
        {
            self.history.push((pos, old));
            self.invalidate_paths();
        }
    }

    //编辑点已卸载时先切回对应区域，加载完成后再撤销。
    pub fn undo(&mut self) {
        let Some(&(pos, old)) = self.history.last() else { return };
        if !self.editable(pos, old) {
            self.undo_pending = false;
            return;
        }
        if self.stream.requested(RegionKey::at(pos)) && self.stream.replace_cell(pos, old).is_some() {
            self.invalidate_paths();
            self.history.pop();
            self.undo_pending = false;
        } else {
            self.focus = pos.as_dvec3();
            self.undo_pending = true;
        }
    }
}

//所有地图共用实体编号池，选择状态跨切图保留，输入只作用于前台地图。
pub struct Project {
    pub path: PathBuf,
    pub active: MapId,
    pub selected: Option<(MapId, EntityId)>,
    pub paused: bool,
    pub single_step: bool,
    original: Option<Box<Project>>,
    seed: u64,
    ids: Ids,
    maps: WorldManager<Level>,
    systems: Schedule<Level>,
    elapsed: f32,
}

impl Project {
    //查看当前地图。
    pub fn level(&self) -> &Level {
        self.maps.get(self.active).unwrap()
    }

    //输入只作用于当前地图。
    pub fn level_mut(&mut self) -> &mut Level {
        self.maps.get_mut(self.active).unwrap()
    }

    //切换前台不销毁原来的模拟、视角和区域任务。
    pub fn switch(&mut self) {
        self.active = self.maps.iter().map(|(id, _)| id).find(|&id| id > self.active).unwrap_or(MapId::HOME);
    }

    //面板可直接选择地图，跨图迁移保留原来的选中实体。
    pub fn scenes(&self) -> impl Iterator<Item = (MapId, &str)> {
        self.maps.iter().map(|(id, level)| (id, level.scene.name.as_str()))
    }

    //前台 20 Hz，后台每四步集中逐步执行，没有移动任务的后台地图休眠。
    pub fn update(&mut self, seconds: f32) -> Result<bool, String> {
        for (id, level) in self.maps.iter_mut() {
            let selected = self.selected.filter(|(map, _)| *map == id).map(|(_, id)| id);
            level.sync(id == self.active, selected, &self.ids, self.original.is_some())?;
        }
        //最后一支队伍停下后再同步一次，释放沿途的预取区域。
        let moving = self.maps.iter().any(|(_, l)| !l.actors.column::<Motion>().is_empty());
        if self.paused && !self.single_step {
            return Ok(self.maps.iter().any(|(_, l)| l.stream.pending() != 0));
        }
        let elapsed = if std::mem::take(&mut self.single_step) { TICK.seconds } else { self.elapsed + seconds };
        let (remaining, _) = TICK.advance(elapsed, |_| {
            self.systems.run_fixed(&mut self.maps, TICK.seconds, |map, level| {
                if map == self.active {
                    SimulationRate::Full
                } else if level.actors.column::<Motion>().is_empty() {
                    SimulationRate::Sleeping
                } else {
                    SimulationRate::Reduced(NonZeroU32::new(4).unwrap())
                }
            });
        });
        self.elapsed = remaining;
        Ok(moving || self.maps.iter().any(|(_, l)| l.stream.pending() != 0))
    }

    //后台模拟和体素编辑都可能产生未写盘的数据。
    pub fn changed(&self) -> bool {
        self.maps.iter().any(|(_, l)| l.dirty || l.stream.changed())
    }
}
