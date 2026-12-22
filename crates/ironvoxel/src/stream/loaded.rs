use super::{GRID, Page, REGION_SIZE, RegionKey};
use crate::{CHUNK_SIZE, Chunk, World, region::REGION_SIDE};
use glam::IVec3;
use std::collections::BTreeMap;

//绘制与寻路可同时借用只读视图，无需共享后台任务接收器。
pub struct Loaded<T>(pub(super) BTreeMap<RegionKey, Page<T>>);

impl<T> Loaded<T> {
    //只返回当前实际驻留的区域。
    pub fn iter(&self) -> impl ExactSizeIterator<Item = (RegionKey, &World<Chunk<T>>)> {
        self.0.iter().map(|(&key, page)| (key, &page.world))
    }

    //区分未加载区域与已经生成的空地。
    pub fn contains(&self, key: RegionKey) -> bool {
        self.0.contains_key(&key)
    }

    //区块坐标相对当前区域，可落在相邻区域的外壳上。
    fn invalidate_neighbor(&mut self, key: RegionKey, coord: IVec3) {
        let side = REGION_SIDE as i32;
        let delta = coord.div_euclid(IVec3::splat(side));
        if delta == IVec3::ZERO {
            return;
        }
        let Some(next) = key.offset(delta) else { return };
        if let Some(page) = self.0.get_mut(&next) {
            page.world.invalidate(GRID.checked_index(coord - delta * side).unwrap());
        }
    }

    //区域加载或移除时只需重建邻接面、棱和角上的区块。
    pub(super) fn refresh_neighbors(&mut self, key: RegionKey) {
        let side = REGION_SIDE as i32;
        for y in -1..=side {
            for z in -1..=side {
                for x in -1..=side {
                    self.invalidate_neighbor(key, IVec3::new(x, y, z));
                }
            }
        }
    }
}

impl<T: Copy + Eq + Send> Loaded<T> {
    //世界坐标跨越分区时始终读取同一份权威数据。
    pub fn cell(&self, pos: IVec3) -> Option<T> {
        let key = RegionKey::at(pos);
        self.0.get(&key)?.world.cell(pos - key.origin())
    }

    //边界修改还会影响相邻区域的面剔除与角点遮蔽。
    pub(super) fn replace(&mut self, pos: IVec3, value: T) -> Option<T> {
        let key = RegionKey::at(pos);
        let local = pos - key.origin();
        let old = self.0.get_mut(&key)?.replace(local, value);
        if old == value || (local.min_element() > 0 && local.max_element() < REGION_SIZE - 1) {
            return Some(old);
        }
        let chunk = IVec3::splat(CHUNK_SIZE as i32);
        let lo = (local - IVec3::ONE).div_euclid(chunk);
        let hi = (local + IVec3::ONE).div_euclid(chunk);
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    self.invalidate_neighbor(key, IVec3::new(x, y, z));
                }
            }
        }
        Some(old)
    }
}
