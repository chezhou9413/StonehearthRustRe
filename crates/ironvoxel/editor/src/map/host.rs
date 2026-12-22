use super::{Project, Scene, TICK, actors::{Motion, Parts, Traveler}};
use ironvoxel::{SimulationRate, ecs::{EntityId, Entities}, stream::Edits};
use ironvoxel_io::{regions::RegionStore, replication::Address};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

//地图编号和世界种子共同确定原始地形，网络只传改动和本区实体。
#[derive(Serialize, Deserialize, PartialEq)]
pub struct Snapshot {
    pub seed: u64,
    pub scene: Scene,
    pub edits: Edits<u8>,
    pub actors: BTreeMap<EntityId, ([i32; 3], Traveler)>,
}

impl Project {
    //无窗口模式只装入行进所需区域，模拟结果只保留在当前会话。
    pub fn advance_server(&mut self, elapsed: f32) -> Result<(), String> {
        for (_, level) in self.maps.iter_mut() {
            level.sync(false, None, &self.ids, true)?;
        }
        let (remaining, _) = TICK.advance(self.elapsed + elapsed, |_| {
            self.systems.run_fixed(&mut self.maps, TICK.seconds, |_, level| {
                if level.actors.column::<Motion>().is_empty() { SimulationRate::Sleeping }
                else { SimulationRate::Full }
            });
        });
        self.elapsed = remaining;
        Ok(())
    }

    //只读订阅不唤醒休眠实体，也不影响编辑器的镜头。
    pub fn capture(&self, wanted: &BTreeSet<Address>) -> Result<BTreeMap<Address, Snapshot>, String> {
        let mut result = BTreeMap::new();
        let root = self.path.with_extension("regions");
        for &address in wanted {
            let Address { map, key } = address;
            let level = self.maps.get(map).ok_or("订阅的地图不存在")?;
            if key.cell(0).is_none() { return Err("订阅区域超出世界格范围".into()); }
            let store = RegionStore::new(&root, map, self.seed);
            let edits = store.edits::<Edits<u8>>(key)?.unwrap_or_default();
            let mut actors = BTreeMap::new();
            let mut collect = |group: &Entities<Parts>| -> Result<(), String> {
                for (&id, &at) in group.positions().iter() {
                    if ironvoxel::stream::RegionKey::at(at) != key { continue; }
                    let body = group.column::<Traveler>().get(&id).ok_or("场景实体缺少组件")?;
                    actors.insert(id, (at.to_array(), body.clone()));
                }
                Ok(())
            };
            collect(&level.actors)?;
            if let Some(sleeping) = level.regions.snapshot(key, &self.ids)? { collect(&sleeping)?; }
            result.insert(address, Snapshot { seed: self.seed, scene: level.scene.clone(), edits, actors });
        }
        Ok(result)
    }
}
