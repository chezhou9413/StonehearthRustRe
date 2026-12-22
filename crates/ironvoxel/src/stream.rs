mod columns;
pub use columns::{Column, ColumnSource, Landscape};
mod index;
mod interest;
mod journal;
mod loaded;
mod region;

use glam::IVec3;
pub use index::RegionIndex;
pub use interest::Interest;
pub use journal::{Journal, RegionBatch};
pub use loaded::Loaded;
pub use region::{Edits, GRID, Page, REGION_SIZE, RegionKey};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

//每个数据源只对应一张地图。加载在工作线程执行，保存成功后才能释放内存。
pub trait RegionSource<T>: Send + Sync + 'static {
    fn load(&self, key: RegionKey) -> Result<Page<T>, String>;
    fn save(&self, key: RegionKey, edits: &Edits<T>) -> Result<(), String>;
}

//生成耗时包含从磁盘读取增量并重放编辑的时间。
#[derive(Default, Clone, Copy)]
pub struct StreamStats {
    pub loaded: u64,
    pub released: u64,
    pub writes: u64,
    pub last_load: Duration,
    pub last_save: Duration,
}

//完成消息携带提交时的编辑快照，用来识别写盘期间发生的新编辑。
enum Ready<T> {
    Loaded(RegionKey, Result<Page<T>, String>, Duration),
    Saved(RegionKey, Edits<T>, Result<(), String>, Duration),
}

//每张地图使用自己的队列，切图前提交的任务不会写入另一张地图。
pub struct Stream<T> {
    source: Arc<dyn RegionSource<T>>,
    loaded: Loaded<T>,
    wanted: BTreeSet<RegionKey>,
    queue: VecDeque<RegionKey>,
    running: BTreeSet<RegionKey>,
    saving: BTreeSet<RegionKey>,
    leaving: VecDeque<RegionKey>,
    limit: usize,
    sender: mpsc::Sender<Ready<T>>,
    receiver: mpsc::Receiver<Ready<T>>,
    stats: StreamStats,
}

impl<T: Copy + Eq + Send + 'static> Stream<T> {
    //构造时不申请地形，视野或模拟活动首次提出需求才生成。
    pub fn new(source: impl RegionSource<T>) -> Self {
        let (sender, receiver) = mpsc::channel();
        Self {
            source: Arc::new(source),
            loaded: Loaded(BTreeMap::new()),
            wanted: BTreeSet::new(),
            queue: VecDeque::new(),
            running: BTreeSet::new(),
            saving: BTreeSet::new(),
            leaving: VecDeque::new(),
            limit: usize::MAX,
            sender,
            receiver,
            stats: StreamStats::default(),
        }
    }

    //按输入顺序分配优先级，允许合并相机与远方活动实体的需求。
    pub fn request(&mut self, keys: impl IntoIterator<Item = RegionKey>) -> Result<(), String> {
        self.request_bounded(keys, usize::MAX)
    }

    //优先保留排在前面的不同区域。未完成保存的旧页占用预算，不挤占额外内存生成新页。
    pub fn request_bounded(&mut self, keys: impl IntoIterator<Item = RegionKey>, limit: usize) -> Result<(), String> {
        let mut wanted = BTreeSet::new();
        let mut queue = VecDeque::new();
        for key in keys {
            if wanted.len() == limit {
                break;
            }
            if key.0.iter().any(|v| v.checked_mul(REGION_SIZE).is_none()) {
                return Err(format!("区域 {:?} 超出世界格范围", key.0));
            }
            if wanted.insert(key) && !self.loaded.contains(key) && !self.running.contains(&key) {
                queue.push_back(key);
            }
        }
        self.limit = limit;
        self.leaving.clear();
        let mut clean = Vec::new();
        for (&key, page) in &self.loaded.0 {
            if wanted.contains(&key) || self.saving.contains(&key) {
                continue;
            }
            if page.changed {
                self.leaving.push_back(key);
            } else {
                clean.push(key);
            }
        }
        for key in clean {
            self.release(key);
        }
        self.wanted = wanted;
        self.queue = queue;
        self.start();
        Ok(())
    }

    //释放已提交的页面并通知邻区更新边沿网格。
    fn release(&mut self, key: RegionKey) {
        self.loaded.0.remove(&key);
        self.loaded.refresh_neighbors(key);
        self.stats.released += 1;
    }

    //限制读写并发，不阻塞镜头移动，同一页同时最多写一次。
    fn start(&mut self) {
        while self.saving.len() < 2 {
            let Some(key) = self.leaving.pop_front() else { break };
            let edits = self.loaded.0[&key].edits.clone();
            self.saving.insert(key);
            let source = self.source.clone();
            let sender = self.sender.clone();
            rayon::spawn(move || {
                let begin = Instant::now();
                let result = source.save(key, &edits);
                let _ = sender.send(Ready::Saved(key, edits, result, begin.elapsed()));
            });
        }
        while self.running.len() < 4 && self.loaded.0.len() + self.running.len() < self.limit {
            let Some(key) = self.queue.pop_front() else { break };
            self.running.insert(key);
            let source = self.source.clone();
            let sender = self.sender.clone();
            rayon::spawn(move || {
                let begin = Instant::now();
                let page = source.load(key);
                let _ = sender.send(Ready::Loaded(key, page, begin.elapsed()));
            });
        }
    }

    //已经离开的加载结果直接丢弃。写盘期间返回同一页时保留驻留数据。
    fn accept(&mut self, ready: Ready<T>) -> Result<bool, String> {
        match ready {
            Ready::Loaded(key, page, elapsed) => {
                self.running.remove(&key);
                if !self.wanted.contains(&key) {
                    return Ok(false);
                }
                self.loaded.0.insert(key, page?);
                self.loaded.refresh_neighbors(key);
                self.stats.last_load = elapsed;
                self.stats.loaded += 1;
                Ok(true)
            }
            Ready::Saved(key, edits, result, elapsed) => {
                self.saving.remove(&key);
                result?;
                self.stats.last_save = elapsed;
                self.stats.writes += 1;
                let page = self.loaded.0.get_mut(&key).unwrap();
                page.changed = page.edits != edits;
                if !self.wanted.contains(&key) {
                    if page.changed {
                        self.leaving.push_back(key);
                    } else {
                        self.release(key);
                    }
                }
                Ok(false)
            }
        }
    }

    //每帧只接收有限数量的完成消息，返回实际装入的区域数。
    pub fn poll(&mut self, budget: usize) -> Result<usize, String> {
        let mut count = 0;
        for _ in 0..budget {
            let Ok(ready) = self.receiver.try_recv() else { break };
            count += usize::from(self.accept(ready)?);
        }
        self.start();
        Ok(count)
    }

    //区分当前请求与为了写盘暂时保留的区域。
    pub fn requested(&self, key: RegionKey) -> bool {
        self.wanted.contains(&key)
    }

    //供并行寻路检查整段路线的驻留需求，不共享后台接收队列。
    pub fn requested_regions(&self) -> &BTreeSet<RegionKey> { &self.wanted }

    //只读地图快照不包含工作队列，可直接用于并行生成网格。
    pub fn loaded(&self) -> &Loaded<T> {
        &self.loaded
    }

    //未加载的格子不接受编辑，避免把未知区域误当成空气。
    pub fn replace_cell(&mut self, pos: IVec3, value: T) -> Option<T> {
        self.loaded.replace(pos, value)
    }

    //所有网格消费者接收变更后，确认区块的绘制版本。
    pub fn finish_sync(&mut self) {
        for page in self.loaded.0.values_mut() {
            page.world.finish_sync();
        }
    }

    //失败时保留修改集合和驻留数据，调用者可在排除写入错误后再次保存。
    fn save(&mut self, key: RegionKey) -> Result<(), String> {
        let page = self.loaded.0.get_mut(&key).unwrap();
        if page.changed {
            let start = Instant::now();
            self.source.save(key, &page.edits)?;
            self.stats.last_save = start.elapsed();
            self.stats.writes += 1;
            page.changed = false;
        }
        Ok(())
    }

    //显式保存先等在途写入完成，再提交最新编辑，避免旧快照晚到覆盖新内容。
    pub fn flush(&mut self) -> Result<(), String> {
        while !self.saving.is_empty() {
            let ready = self.receiver.recv().map_err(|e| e.to_string())?;
            self.accept(ready)?;
        }
        self.leaving.clear();
        let updates: Vec<_> = self.loaded.0.iter().filter_map(|(&key, p)| p.changed.then_some(key)).collect();
        for key in updates {
            self.save(key)?;
            if !self.wanted.contains(&key) {
                self.release(key);
            }
        }
        Ok(())
    }

    //包含读盘、生成、待保存和写盘的工作量。
    pub fn pending(&self) -> usize {
        self.running.len() + self.queue.len() + self.saving.len() + self.leaving.len()
    }

    //只取尚未落盘的编辑增量，试运行不需要复制所有驻留区块。
    pub fn pending_edits(&self) -> BTreeMap<RegionKey, Edits<T>> {
        self.loaded.0.iter().filter(|(_, page)| page.changed)
            .map(|(&key, page)| (key, page.edits.clone())).collect()
    }

    //驻留的区域中是否存在未提交的修改。
    pub fn changed(&self) -> bool {
        self.loaded.0.values().any(|page| page.changed)
    }

    //读取最近一次生成与写盘耗时。
    pub fn stats(&self) -> StreamStats {
        self.stats
    }
}
