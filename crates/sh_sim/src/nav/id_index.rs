use std::collections::HashMap;
use std::hash::{BuildHasherDefault, Hasher};

// 面向 u32 实体编号的轻量快速哈希器（消除 SipHash 在热点查表时的开销）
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

    #[inline]
    pub fn clear(&mut self) {
        self.by_id.clear();
    }

    // O(1) 从 Vec 中 swap_remove 指定下标并同步修复尾部元素索引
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
