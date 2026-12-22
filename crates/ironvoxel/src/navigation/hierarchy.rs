use super::OpenNode;
use crate::coords::FastMap;
use glam::IVec3;
use std::collections::BinaryHeap;

type Tile = (i32, i32);

//在水平粗网格寻找分段目标。地表高度、障碍与通行附加代价由游戏决定。
#[derive(Default)]
pub struct Hierarchy {
    open: BinaryHeap<OpenNode>,
    reached: FastMap<Tile, (i32, Tile, IVec3)>,
}

impl Hierarchy {
    //每次正交移动基础代价为十。返回的路标不含起点，每一段仍须细搜确认可达。
    pub fn waypoints(
        &mut self,
        start: IVec3,
        goal: IVec3,
        size: i32,
        limit: usize,
        mut sample: impl FnMut(i32, i32) -> Option<IVec3>,
        mut extra: impl FnMut(IVec3, IVec3) -> Option<u32>,
    ) -> Option<Vec<IVec3>> {
        assert!(size > 0);
        let tile = |p: IVec3| (p.x.div_euclid(size), p.z.div_euclid(size));
        let (origin, end) = (tile(start), tile(goal));
        if origin == end {
            return Some(vec![goal]);
        }
        let estimate = |(x, z): Tile| {
            let distance = end.0.abs_diff(x).saturating_add(end.1.abs_diff(z));
            distance.saturating_mul(10).min(i32::MAX as u32) as i32
        };
        self.open.clear();
        self.reached.clear();
        self.reached.insert(origin, (0, origin, start));
        self.open.push(OpenNode { pos: IVec3::new(origin.0, 0, origin.1), g_score: 0, f_score: estimate(origin) });
        let mut expanded = 0;
        while let Some(node) = self.open.pop() {
            let key = (node.pos.x, node.pos.z);
            let (cost, _, at) = self.reached[&key];
            if cost != node.g_score {
                continue;
            }
            if key == end {
                let mut path = Vec::new();
                let mut k = end;
                while k != origin {
                    let (_, parent, pos) = self.reached[&k];
                    path.push(pos);
                    k = parent;
                }
                path.reverse();
                return Some(path);
            }
            if expanded == limit {
                break;
            }
            expanded += 1;
            for (dx, dz) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
                let (Some(x), Some(z)) = (key.0.checked_add(dx), key.1.checked_add(dz)) else { continue };
                let next = (x, z);
                let Some(pos) = (if next == end { Some(goal) } else { sample(x, z) }) else { continue };
                let Some(penalty) = extra(at, pos) else { continue };
                let total = i64::from(cost) + 10 + i64::from(penalty);
                let Ok(g) = i32::try_from(total) else { continue };
                if self.reached.get(&next).is_some_and(|r| r.0 <= g) {
                    continue;
                }
                self.reached.insert(next, (g, key, pos));
                self.open.push(OpenNode {
                    pos: IVec3::new(x, 0, z),
                    g_score: g,
                    f_score: g.saturating_add(estimate(next)),
                });
            }
        }
        None
    }
}
