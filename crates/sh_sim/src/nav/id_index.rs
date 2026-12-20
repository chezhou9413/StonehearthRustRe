use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

//按整数实体编号计算索引哈希。
#[derive(Default)]
pub struct FastIdHasher {
    state: u64,
}

impl Hasher for FastIdHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state = self.state.rotate_left(5) ^ (b as u64);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.state = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15);
    }
}

pub type FastIdMap<V> = HashMap<u32, V, BuildHasherDefault<FastIdHasher>>;

// O(1) 实体 ID -> Vec 下标索引表，配合 swap_remove 实现 O(1) 增删查
#[derive(Default)]
pub struct EntityIndex {
    by_id: FastIdMap<usize>,
}

impl EntityIndex {
    #[inline]
    pub fn get(&self, id: u32) -> Option<usize> {
        self.by_id.get(&id).copied()
    }

    #[inline]
    pub fn insert(&mut self, id: u32, idx: usize) {
        self.by_id.insert(id, idx);
    }

    //批量替换行时先撤回旧编号，再按新下标登记。
    pub(crate) fn remove(&mut self, id: u32) {
        self.by_id.remove(&id);
    }

    #[inline]
    pub fn clear(&mut self) {
        self.by_id.clear();
    }

    //交换移除后更新原尾部元素的索引。
    pub fn swap_remove_at<T>(&mut self, vec: &mut Vec<T>, idx: usize, id_fn: impl Fn(&T) -> u32) -> T {
        let removed_id = id_fn(&vec[idx]);
        self.by_id.remove(&removed_id);
        let removed = vec.swap_remove(idx);
        if idx < vec.len() {
            let moved_id = id_fn(&vec[idx]);
            self.by_id.insert(moved_id, idx);
        }
        removed
    }

    pub fn rebuild<T>(&mut self, vec: &[T], id_fn: impl Fn(&T) -> u32) {
        self.by_id.clear();
        self.by_id.reserve(vec.len());
        for (idx, item) in vec.iter().enumerate() {
            self.by_id.insert(id_fn(item), idx);
        }
    }
}
