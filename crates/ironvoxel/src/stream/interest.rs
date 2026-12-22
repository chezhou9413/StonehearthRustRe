use super::RegionKey;
use std::collections::BTreeMap;

//多玩家、相机和远处实体都可以提出需求，优先级数值越小越先装入。
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Interest {
    pub center: RegionKey,
    pub radius: i32,
    pub vertical: i32,
    pub priority: u8,
}

impl Interest {
    //同级按离最近观察者的距离排序，共享区域只占一个名额。
    pub fn merge(sources: impl IntoIterator<Item = Self>) -> Vec<RegionKey> {
        let mut ranks = BTreeMap::new();
        for s in sources {
            for key in s.center.around(s.radius, s.vertical) {
                let distance = key.0.iter().zip(s.center.0).map(|(&a, b)| i64::from(a - b).pow(2)).sum::<i64>();
                let rank = (s.priority, distance);
                let best = ranks.entry(key).or_insert(rank);
                *best = rank.min(*best);
            }
        }
        let mut keys = ranks.into_iter().map(|(k, r)| (r, k)).collect::<Vec<_>>();
        keys.sort_unstable();
        keys.into_iter().map(|(_, k)| k).collect()
    }
}
