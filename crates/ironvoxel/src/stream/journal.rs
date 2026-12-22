use super::{Edits, RegionKey};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

//一次快照只复制区域引用。主线程继续编辑时仅复制被触及且仍有读者的分区。
#[derive(Clone, Debug)]
pub struct Journal<T> {
    pages: BTreeMap<RegionKey, Arc<Edits<T>>>,
}

impl<T> Default for Journal<T> {
    //未编辑过的地图不分配任何分区。
    fn default() -> Self {
        Self { pages: BTreeMap::new() }
    }
}

impl<T> Journal<T> {
    //空日志无需传输。
    pub fn is_empty(&self) -> bool {
        self.pages.is_empty()
    }

    //结束一次同步后释放此日志的区域引用。
    pub fn clear(&mut self) {
        self.pages.clear();
    }

    //判断是否覆盖了生成器给定的原始格。
    pub fn contains_key(&self, cell: &IVec3) -> bool {
        let (key, i) = RegionKey::locate(*cell);
        self.pages.get(&key).is_some_and(|p| p.contains_key(&i))
    }

    //按固定顺序遍历全部已编辑区域。
    pub fn pages(&self) -> impl ExactSizeIterator<Item = (RegionKey, &Edits<T>)> {
        self.pages.iter().map(|(&k, v)| (k, v.as_ref()))
    }

    //遍历时才恢复世界坐标。
    pub fn iter(&self) -> impl Iterator<Item = (IVec3, &T)> {
        self.pages().flat_map(|(key, page)| page.iter().map(move |(&i, v)| (key.cell(i).unwrap(), v)))
    }

    //主机可在发送前合并当前水位等派生数据。
    pub fn batches<U>(&self, mut encode: impl FnMut(IVec3, &T) -> U) -> Vec<RegionBatch<U>> {
        self.pages()
            .map(|(key, page)| {
                let cells = page.iter().map(|(&i, v)| (i, encode(key.cell(i).unwrap(), v))).collect();
                RegionBatch { key, cells }
            })
            .collect()
    }
}

impl<T: Clone> Journal<T> {
    //同一轮内对同一格多次写入只保留最终值。
    pub fn insert(&mut self, cell: IVec3, value: T) {
        let (key, index) = RegionKey::locate(cell);
        Arc::make_mut(self.pages.entry(key).or_default()).insert(index, value);
    }

    //慢连接仅合并落后的区域，首次收到的整页可与其他连接共享。
    pub fn merge(&mut self, newer: &Self) {
        for (&key, page) in &newer.pages {
            self.pages
                .entry(key)
                .and_modify(|prior| {
                    Arc::make_mut(prior).extend(page.iter().map(|(&i, v)| (i, v.clone())));
                })
                .or_insert_with(|| page.clone());
        }
    }
}

//每个网络分区只传一次绝对坐标，区内使用有序格号。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RegionBatch<T> {
    key: RegionKey,
    cells: Vec<(u32, T)>,
}

impl<T> RegionBatch<T> {
    //整批校验后再写回，非法或重复坐标不会留下半张地图。
    pub fn apply(
        pages: &[Self],
        mut valid: impl FnMut(IVec3, &T) -> bool,
        mut apply: impl FnMut(IVec3, &T),
    ) -> Result<(), RegionKey> {
        let mut last = None;
        for page in pages {
            let key = page.key;
            if page.cells.is_empty() || last.is_some_and(|k| k >= key) {
                return Err(key);
            }
            last = Some(key);
            let mut previous = None;
            for (i, value) in &page.cells {
                let p = key.cell(*i).ok_or(key)?;
                if previous.is_some_and(|n| n >= *i) || !valid(p, value) {
                    return Err(key);
                }
                previous = Some(*i);
            }
        }
        for page in pages {
            for (i, value) in &page.cells {
                apply(page.key.cell(*i).unwrap(), value);
            }
        }
        Ok(())
    }
}
