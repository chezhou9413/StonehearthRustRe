use super::{REGION_SIZE, RegionKey};
use glam::Vec3;
use std::collections::BTreeMap;

//一次派工或网络同步共享同一份候选表。空白地带不分配桶。
pub struct RegionIndex<T> {
    buckets: BTreeMap<RegionKey, Vec<(usize, T)>>,
    len: usize,
}

impl<T> Default for RegionIndex<T> {
    //地图不需要预先指定边界。
    fn default() -> Self {
        Self { buckets: BTreeMap::new(), len: 0 }
    }
}

impl<T> RegionIndex<T> {
    //保留提交次序以便不同分区的同分任务按原顺序决胜。
    pub fn insert(&mut self, at: Vec3, item: T) {
        let key = RegionKey::at(at.floor().as_ivec3());
        self.buckets.entry(key).or_default().push((self.len, item));
        self.len += 1;
    }

    //无候选时宿主可省去评分。
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    //先按球体和区域包围盒相交做粗筛，宿主根据实时坐标与可达性精筛。
    pub fn candidates(&self, at: Vec3, radius_squared: f32) -> impl Iterator<Item = (usize, &T)> {
        let at = at.as_dvec3();
        self.buckets
            .iter()
            .filter(move |(key, _)| {
                let lo = key.origin().as_dvec3();
                let hi = lo + glam::DVec3::splat(f64::from(REGION_SIZE));
                at.distance_squared(at.clamp(lo, hi)) <= f64::from(radius_squared)
            })
            .flat_map(|(_, bucket)| bucket.iter().map(|(order, v)| (*order, v)))
    }
}
