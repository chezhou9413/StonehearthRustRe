use super::EntityId;
use crate::{coords::FastMap, maps::Entity};
use serde::{Deserialize, Deserializer, Serialize};
use std::ops::{Deref, Index, IndexMut};

//必备组件按模拟顺序连续存放。实体编号是只读身份，增删和迁移时同时更新编号索引。
#[derive(Clone, Debug, Serialize, PartialEq)]
#[serde(transparent)]
pub struct Dense<T> {
    rows: Vec<T>,
    #[serde(skip)]
    slots: FastMap<EntityId, usize>,
}

impl<T> Default for Dense<T> {
    //空表无需预先分配行。
    fn default() -> Self {
        Self { rows: Vec::new(), slots: FastMap::default() }
    }
}

impl<'de, T: Entity + Deserialize<'de>> Deserialize<'de> for Dense<T> {
    //存档只包含实体行，重复身份在安装到世界之前拒绝。
    fn deserialize<D: Deserializer<'de>>(input: D) -> Result<Self, D::Error> {
        Self::from_rows(Vec::deserialize(input)?).map_err(|id| serde::de::Error::custom(format!("实体编号 {id} 重复")))
    }
}

impl<T: Entity> Dense<T> {
    //从持久数据或网络快照一次构建。
    pub fn from_rows(rows: Vec<T>) -> Result<Self, EntityId> {
        let mut slots = FastMap::default();
        slots.reserve(rows.len());
        for (i, row) in rows.iter().enumerate() {
            let id = row.entity_id();
            if slots.insert(id, i).is_some() {
                return Err(id);
            }
        }
        Ok(Self { rows, slots })
    }

    //只有当前结构版本内的行号有效，跨步引用持久编号。
    #[inline]
    pub fn index_of(&self, id: impl Into<EntityId>) -> Option<usize> {
        self.slots.get(&id.into()).copied()
    }

    //直接按身份读取组件。
    pub fn by_id(&self, id: impl Into<EntityId>) -> Option<&T> {
        Some(&self.rows[self.index_of(id)?])
    }

    //允许修改组件内容，身份在实体整个生命周期内不变。
    pub fn by_id_mut(&mut self, id: impl Into<EntityId>) -> Option<&mut T> {
        let i = self.index_of(id)?;
        Some(&mut self.rows[i])
    }

    //按原顺序附加已分配好唯一编号的实体。
    pub fn push(&mut self, row: T) {
        let id = row.entity_id();
        let std::collections::hash_map::Entry::Vacant(entry) = self.slots.entry(id) else {
            panic!("重复实体编号 {id}")
        };
        entry.insert(self.rows.len());
        self.rows.push(row);
    }

    //在队列中插入已分配持久编号的行。
    pub fn insert(&mut self, index: usize, row: T) {
        assert!(!self.slots.contains_key(&row.entity_id()), "重复实体编号 {}", row.entity_id());
        self.rows.insert(index, row);
        self.reindex(index);
    }

    //调整生产次序只更新两条索引。
    pub fn swap(&mut self, a: usize, b: usize) {
        self.rows.swap(a, b);
        for i in [a, b] {
            self.slots.insert(self.rows[i].entity_id(), i);
        }
    }

    //同步同一批行允许交换身份。先校验全部位置与编号，再一次更新受影响的索引。
    pub fn patch(&mut self, len: usize, rows: Vec<(usize, T)>) -> Result<(), &'static str> {
        let mut next = self.len().min(len);
        let mut previous = None;
        let mut changed = crate::coords::FastSet::default();
        for (i, row) in &rows {
            if *i >= len || *i > next || previous.is_some_and(|p| p >= *i) {
                return Err("实体增量位置无效");
            }
            if *i == next { next += 1; }
            previous = Some(*i);
            let id = row.entity_id();
            if self.index_of(id) == Some(*i) { continue; }
            if !changed.insert(id) || self.index_of(id).is_some_and(|old| old < len &&
                rows.binary_search_by_key(&old, |entry| entry.0).map_or(true, |n| rows[n].1.entity_id() == id)) {
                return Err("实体增量编号重复");
            }
        }
        if next != len { return Err("实体增量缺少新增行"); }
        for row in self.rows.drain(next.min(self.rows.len())..) {
            self.slots.remove(&row.entity_id());
        }
        for (i, row) in &rows {
            if let Some(old) = self.rows.get(*i).filter(|old| old.entity_id() != row.entity_id()) {
                self.slots.remove(&old.entity_id());
            }
        }
        for (i, row) in rows {
            if i == self.len() {
                self.push(row);
            } else {
                if self.rows[i].entity_id() != row.entity_id() {
                    self.slots.insert(row.entity_id(), i);
                }
                self.rows[i] = row;
            }
        }
        Ok(())
    }

    //只修正被移动行的下标，保持其余实体的结算顺序。
    fn reindex(&mut self, from: usize) {
        for (i, row) in self.rows.iter().enumerate().skip(from) {
            self.slots.insert(row.entity_id(), i);
        }
    }

    //按行移除，交还所有权。
    pub fn remove(&mut self, index: usize) -> T {
        let old = self.rows.remove(index);
        self.slots.remove(&old.entity_id());
        self.reindex(index);
        old
    }

    //不要求稳定行号的单位移除时，只需要重定位末尾那一行。
    pub fn swap_remove(&mut self, index: usize) -> T {
        let old = self.rows.swap_remove(index);
        self.slots.remove(&old.entity_id());
        if let Some(moved) = self.rows.get(index) {
            self.slots.insert(moved.entity_id(), index);
        }
        old
    }

    //批量清理只重建一次索引。
    pub fn retain(&mut self, keep: impl FnMut(&T) -> bool) {
        self.rows.retain(keep);
        if self.rows.len() != self.slots.len() {
            self.slots.clear();
            self.reindex(0);
        }
    }

    //批量带走满足条件的行。遍历前完成压实和索引更新，不让外部持有部分删除的实体表。
    pub fn extract_if(&mut self, range: impl std::ops::RangeBounds<usize>, take: impl FnMut(&mut T) -> bool) -> Vec<T> {
        let group: Vec<_> = self.rows.extract_if(range, take).collect();
        if !group.is_empty() {
            self.slots.clear();
            self.reindex(0);
        }
        group
    }

    //先核验整组，按行号逆序交接，保持队首与跨图编号稳定。
    pub fn transfer(&mut self, to: &mut Self, ids: &[EntityId]) -> Result<(), EntityId> {
        let mut taken = crate::coords::FastSet::default();
        for &id in ids {
            if self.index_of(id).is_none() || to.index_of(id).is_some() || !taken.insert(id) {
                return Err(id);
            }
        }
        if taken.is_empty() {
            return Ok(());
        }
        let mut group = self.extract_if(.., |row| taken.contains(&row.entity_id()));
        group.reverse();
        to.extend(group);
        Ok(())
    }
}

impl<T> Dense<T> {
    //清空实体并保留容量供下一批使用。
    pub fn clear(&mut self) {
        self.rows.clear();
        self.slots.clear();
    }

    //可变迭代不暴露向量的结构操作。
    pub fn get_mut(&mut self, index: usize) -> Option<&mut T> {
        self.rows.get_mut(index)
    }

    //依照现有行序访问各实体组件。
    pub fn iter_mut(&mut self) -> std::slice::IterMut<'_, T> {
        self.rows.iter_mut()
    }

    //并行系统仅借用互不重叠的行，合并结果时仍可沿用原顺序。
    pub fn par_iter_mut(&mut self) -> rayon::slice::IterMut<'_, T>
    where
        T: Send,
    {
        use rayon::prelude::*;
        self.rows.par_iter_mut()
    }

    //用于补全刚刚加入的实体。
    pub fn last_mut(&mut self) -> Option<&mut T> {
        self.rows.last_mut()
    }
}

impl<T: Entity> Extend<T> for Dense<T> {
    //整队归来时一次预留容量。
    fn extend<I: IntoIterator<Item = T>>(&mut self, items: I) {
        let items = items.into_iter();
        let count = items.size_hint().0;
        self.rows.reserve(count);
        self.slots.reserve(count);
        for item in items {
            self.push(item);
        }
    }
}

impl<T> Deref for Dense<T> {
    type Target = [T];
    //只读切片与连续存储共用内存。
    fn deref(&self) -> &Self::Target {
        &self.rows
    }
}

impl<T> Index<usize> for Dense<T> {
    type Output = T;
    //模拟循环以当前行号访问。
    fn index(&self, i: usize) -> &T {
        &self.rows[i]
    }
}

impl<T> IndexMut<usize> for Dense<T> {
    //行内组件可原地修改。
    fn index_mut(&mut self, i: usize) -> &mut T {
        &mut self.rows[i]
    }
}

impl<T> IntoIterator for Dense<T> {
    type Item = T;
    type IntoIter = std::vec::IntoIter<T>;
    //解散地图时直接交还行。
    fn into_iter(self) -> Self::IntoIter {
        self.rows.into_iter()
    }
}

impl<'a, T> IntoIterator for &'a Dense<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;
    //按模拟顺序读取。
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter()
    }
}

impl<'a, T> IntoIterator for &'a mut Dense<T> {
    type Item = &'a mut T;
    type IntoIter = std::slice::IterMut<'a, T>;
    //按模拟顺序写入。
    fn into_iter(self) -> Self::IntoIter {
        self.rows.iter_mut()
    }
}
