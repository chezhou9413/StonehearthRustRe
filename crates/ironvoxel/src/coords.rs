use std::collections::{HashMap, HashSet};
use std::hash::{BuildHasherDefault, Hasher};
use std::ops::BitXor;

//面向内部整数坐标的散列器，运行时复用访问表。
#[derive(Default)]
pub struct FastCoordHasher {
    state: u64,
}

impl Hasher for FastCoordHasher {
    #[inline]
    fn finish(&self) -> u64 {
        self.state
    }

    #[inline]
    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.state = self.state.rotate_left(5).bitxor(b as u64).wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline]
    fn write_u32(&mut self, i: u32) {
        self.write_i32(i as i32);
    }

    #[inline]
    fn write_i32(&mut self, i: i32) {
        self.state = self.state.rotate_left(7).bitxor(i as u32 as u64).wrapping_mul(0x517cc1b727220a95);
    }
}

type FastHashBuilder = BuildHasherDefault<FastCoordHasher>;
pub type FastMap<K, V> = HashMap<K, V, FastHashBuilder>;
pub type FastSet<K> = HashSet<K, FastHashBuilder>;
