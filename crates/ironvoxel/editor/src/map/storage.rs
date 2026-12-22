use super::{
    BELOW, Level, Project,
    actors::{self, Parts, Traveler},
    terrain,
};
use glam::DVec3;
use ironvoxel::{
    MapId, WorldManager,
    ecs::{Entities, Ids},
    stream::{REGION_SIZE, Stream},
};
use ironvoxel_io::{
    archive::{Archive, ArchiveError},
    entity_regions::{EntityRegions, PageIndex},
    regions::RegionStore,
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, path::Path, time::SystemTime};

const FORMAT: Archive = Archive { magic: *b"IVWM", version: 3 };

//只持久化相机参数、驻留实体和已卸载的分区索引，工作队列在启动时按需重建。
#[derive(Serialize, Deserialize)]
struct SavedLevel {
    scene: super::Scene,
    #[serde(default)]
    objects: super::objects::Objects,
    focus: DVec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
    actors: Entities<Parts>,
    regions: Vec<PageIndex>,
}

//所有分区和地图共用同一编号池。
#[derive(Serialize, Deserialize)]
struct SavedProject {
    active: MapId,
    ids: Ids,
    maps: WorldManager<SavedLevel>,
}

impl SavedProject {
    //两张图采用独立焦点和镜头，地下通道的中心高度较低。
    fn new() -> Self {
        let mut maps = WorldManager::default();
        for id in [MapId::HOME, BELOW] {
            let level = SavedLevel {
                scene: super::Scene {
                    name: if id == BELOW { "地下" } else { "地表" }.into(),
                    colors: super::MATERIALS.map(|(_, color)| color),
                    sun: if id == BELOW { 0.45 } else { 1.0 },
                },
                objects: Default::default(),
                focus: DVec3::new(0.0, if id == BELOW { 8.0 } else { 16.0 }, 0.0),
                yaw: 0.66,
                pitch: 0.64,
                distance: 95.0,
                actors: Entities::default(),
                regions: Vec::new(),
            };
            assert!(maps.mount(id, level).is_ok());
        }
        Self { active: MapId::HOME, ids: Ids::default(), maps }
    }
}

impl Project {
    //恢复每张地图的独立时钟，打开文件时不把历史探索过的地形全部加载进来。
    pub fn open(path: &Path) -> Result<Self, String> {
        let exists = path.try_exists().map_err(|e| e.to_string())?;
        let (seed, saved) = if exists {
            let (seed, crc, file) = FORMAT.read_header::<u64>(path).map_err(|e| match e {
                ArchiveError::Version(2) => "第二版场景请用 IronVoxel 0.7.0 打开".to_string(),
                ArchiveError::Version(1) => "请用 IronVoxel 0.3.0 打开第一版地图".to_string(),
                _ => format!("{e:?}"),
            })?;
            (seed, FORMAT.read_payload(file, crc).map_err(|e| format!("{e:?}"))?)
        } else {
            let seed =
                SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|e| e.to_string())?.as_nanos() as u64;
            (seed, SavedProject::new())
        };
        if saved.maps.iter().len() != 2
            || saved.maps.get(MapId::HOME).is_none()
            || saved.maps.get(BELOW).is_none()
            || saved.maps.get(saved.active).is_none()
        {
            return Err("地图编号无效".into());
        }
        let registry = std::sync::Arc::new(ironvoxel_io::sdk::Registry::load(&path.with_extension("mods"))?);
        let mut project = Self::restore(path, seed, saved, registry, None)?;
        if !exists { project.save()?; }
        Ok(project)
    }

    //复用存档的场景恢复逻辑，试运行时借用编辑中的增量和扩展，不改动原场景。
    fn restore(path: &Path, seed: u64, saved: SavedProject,
        registry: std::sync::Arc<ironvoxel_io::sdk::Registry>, source: Option<&Project>) -> Result<Self, String> {
        let mut seen = BTreeSet::new();
        let root = path.with_extension("regions");
        let maps = saved.maps.try_map(|id, level| {
            if level.focus.abs().max_element() > f64::from(i32::MAX - 2048)
                || !(0.06..=1.55).contains(&level.pitch)
                || !(3.0..=235.0).contains(&level.distance)
            {
                return Err(format!("地图 {} 的相机参数越界", id.0));
            }
            level.actors.validate(&saved.ids, &mut seen)?;
            if level.actors.positions().len() != level.actors.column::<Traveler>().len()
                || level.actors.positions().values().any(|p| !(1..REGION_SIZE - 1).contains(&p.y))
            {
                return Err(format!("地图 {} 的角色数据无效", id.0));
            }
            let regions = EntityRegions::open(&root, id, seed, &level.regions, &saved.ids, &mut seen)?;
            let store = RegionStore::new(&root, id, seed);
            let preview = source.map(|p| std::sync::Mutex::new(p.maps.get(id).unwrap().stream.pending_edits()));
            level.objects.validate()?;
            Ok(Level {
                registry: registry.clone(),
                scene: level.scene.clone(),
                objects: level.objects.clone(),
                stream: Stream::new(terrain::Source { id, seed, store, preview }),
                focus: level.focus,
                yaw: level.yaw,
                pitch: level.pitch,
                distance: level.distance,
                actors: level.actors.clone(),
                regions,
                routes: Default::default(),
                notice: String::new(),
                dirty: false,
                history: Vec::new(),
                undo_pending: false,
                requested: Vec::new(),
            })
        })?;
        Ok(Self {
            path: path.to_owned(),
            seed,
            active: saved.active,
            selected: None,
            paused: false,
            single_step: false,
            original: None,
            ids: saved.ids,
            maps,
            systems: actors::schedule(),
            elapsed: 0.0,
        })
    }

    //试运行从内存中的当前状态开始，停止时直接交还原对象和撤销历史。
    pub fn toggle_play(&mut self) -> Result<(), String> {
        if let Some(original) = self.original.take() {
            *self = *original;
        } else {
            let mut run = Self::restore(&self.path, self.seed, self.snapshot()?, self.level().registry.clone(), Some(self))?;
            run.selected = self.selected;
            let original = std::mem::replace(self, run);
            self.original = Some(Box::new(original));
        }
        Ok(())
    }

    //暂停时仍处于临时副本内。
    pub fn playing(&self) -> bool { self.original.is_some() }

    //整组加载成功后才切换资源，地图中的运行状态不随热加载重置。
    pub fn reload(&mut self) -> Result<(), String> {
        let registry = std::sync::Arc::new(ironvoxel_io::sdk::Registry::load(&self.path.with_extension("mods"))?);
        for (_, level) in self.maps.iter_mut() {
            level.registry = registry.clone();
        }
        Ok(())
    }

    //提取跨图时钟、相机、物体和实体，不强制刷新尚未保存的编辑。
    fn snapshot(&self) -> Result<SavedProject, String> {
        let maps = self.maps.try_map(|_, l| {
            Ok(SavedLevel {
                scene: l.scene.clone(),
                objects: l.objects.snapshot(),
                focus: l.focus,
                yaw: l.yaw,
                pitch: l.pitch,
                distance: l.distance,
                actors: l.actors.clone(),
                regions: l.regions.index(),
            })
        })?;
        Ok(SavedProject { active: self.active, ids: self.ids, maps })
    }

    //先等待地形写回，再原子提交主索引，最后才回收不再引用的实体版本。
    pub fn save(&mut self) -> Result<(), String> {
        if self.playing() { return Err("试运行期间不能保存，请先停止并还原场景".into()); }
        for (_, level) in self.maps.iter_mut() { level.stream.flush()?; }
        let saved = self.snapshot()?;
        FORMAT.write_atomic(&self.path, &self.seed, &saved).map_err(|e| format!("{e:?}"))?;
        for (_, level) in self.maps.iter_mut() {
            level.regions.collect()?;
            level.dirty = false;
        }
        Ok(())
    }
}
