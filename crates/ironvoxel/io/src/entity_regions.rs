use crate::regions::{RegionStore, Revision};
use ironvoxel::{
    MapId,
    ecs::{Columns, Entities, EntityId, Ids},
    stream::RegionKey,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

//主索引只保存休眠实体的编号和所在版本，无须在打开项目时读遍所有组件。
#[derive(Clone, Serialize, Deserialize)]
pub struct PageIndex {
    revision: Revision,
    ids: Vec<EntityId>,
}

//休眠分区与地形文件分目录，世界索引提交成功前不删除上一版数据。
pub struct EntityRegions {
    store: RegionStore,
    pages: BTreeMap<RegionKey, PageIndex>,
}

impl EntityRegions {
    //同时核对全世界驻留和休眠编号，拒绝同一实体出现在两张地图中。
    pub fn open(
        root: &Path,
        map: MapId,
        seed: u64,
        index: &[PageIndex],
        ids: &Ids,
        seen: &mut BTreeSet<EntityId>,
    ) -> Result<Self, String> {
        let mut pages = BTreeMap::new();
        for page in index {
            let key = page.revision.0;
            if page.ids.is_empty() || pages.insert(key, page.clone()).is_some() {
                return Err(format!("地图 {} 的实体区域 {:?} 无效或重复", map.0, key.0));
            }
            for &id in &page.ids {
                if id == 0 || id > ids.last() || !seen.insert(id) {
                    return Err(format!("无效或重复的休眠实体编号 {id}"));
                }
            }
        }
        Ok(Self { store: RegionStore::new(&root.join("entities"), map, seed), pages })
    }

    //观察者只读休眠快照，不能改变地图的驻留状态。
    pub fn snapshot<C: Columns + DeserializeOwned>(&self, key: RegionKey, ids: &Ids)
        -> Result<Option<Entities<C>>, String> {
        let Some(page) = self.pages.get(&key) else { return Ok(None) };
        let group: Entities<C> = self.store.read(page.revision)?;
        group.validate(ids, &mut BTreeSet::new())?;
        if group.positions().keys().ne(page.ids.iter())
            || group.positions().values().any(|&p| RegionKey::at(p) != key) {
            return Err(format!("区域 {:?} 的实体与索引不一致", key.0));
        }
        Ok(Some(group))
    }

    //整个区域的休眠实体一次取回。读取或校验失败时保持原索引。
    pub fn wake<C: Columns + DeserializeOwned>(
        &mut self,
        key: RegionKey,
        target: &mut Entities<C>,
        ids: &Ids,
    ) -> Result<(), String> {
        let Some(mut group) = self.snapshot::<C>(key, ids)? else { return Ok(()) };
        let moves: Vec<_> = group.positions().iter().map(|(&id, &p)| (id, p)).collect();
        group
            .transfer(target, &moves, |_, pos| RegionKey::at(pos) == key)
            .map_err(|id| format!("实体 {id} 重复或位于错误的区域"))?;
        self.pages.remove(&key);
        Ok(())
    }

    //只迁出允许休眠的实体。失败时归还当前整组，之前已提交的分区仍由本索引持有。
    pub fn sleep<C: Columns + Serialize>(
        &mut self,
        source: &mut Entities<C>,
        mut keep: impl FnMut(EntityId, RegionKey) -> bool,
    ) -> Result<(), String> {
        let mut groups = BTreeMap::new();
        for (&id, &pos) in source.positions().iter() {
            let key = RegionKey::at(pos);
            if !keep(id, key) {
                groups.entry(key).or_insert_with(Vec::new).push((id, pos));
            }
        }
        for (key, moves) in groups {
            if self.pages.contains_key(&key) {
                return Err(format!("区域 {:?} 尚有未唤醒的实体", key.0));
            }
            let mut group = Entities::default();
            source.transfer(&mut group, &moves, |_, _| true).expect("迁出列表来自当前地图");
            let saved = serde_json::to_value(&group)
                .map_err(|e| e.to_string())
                .and_then(|data| self.store.snapshot(key, &data));
            let revision = match saved {
                Ok(revision) => revision,
                Err(error) => {
                    group.transfer(source, &moves, |_, _| true).expect("迁出过程中源地图保持独占");
                    return Err(error);
                }
            };
            self.pages.insert(key, PageIndex { revision, ids: moves.into_iter().map(|(id, _)| id).collect() });
        }
        Ok(())
    }

    //主存档和当前驻留实体一起提交此索引。
    pub fn index(&self) -> Vec<PageIndex> {
        self.pages.values().cloned().collect()
    }

    //统计未驻留的区域，常规帧不扫描全部休眠实体。
    pub fn sleeping_regions(&self) -> usize {
        self.pages.len()
    }

    //只在主存档原子替换成功后调用。
    pub fn collect(&self) -> Result<(), String> {
        self.store.retain_snapshots(&self.pages.values().map(|p| p.revision).collect::<Vec<_>>())
    }
}
