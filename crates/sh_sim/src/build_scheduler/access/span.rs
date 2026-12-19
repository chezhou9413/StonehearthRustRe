use std::collections::VecDeque;

use glam::IVec3;
use crate::pathfinder::{FastMap, FastSet};

use super::{Access, Column, SIDES, hammer_path};

impl Access<'_> {
    //从工位反向找可接出的楼板或平台，能比竖向搭设更早通行就从楼层直接铺出。
    pub(super) fn span(&self, stands: impl Iterator<Item = (IVec3, usize)>, home: u32, steps: i32)
        -> Option<(Column, Vec<IVec3>)> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::span"));
        let t = &self.world.terrain;
        let (lo, hi) = self.site.bounds_xz();
        let free = |p: IVec3| {
            p.x >= lo.x - 2 && p.x <= hi.x + 2 && p.z >= lo.y - 2 && p.z <= hi.y + 2
                && p.y > 0 && t.in_bounds(p.x, p.y + 3, p.z)
                && self.open(p) && !self.unavailable.contains(&(p - IVec3::Y))
                && !t.is_ladder(p.x, p.y - 1, p.z)
                && !t.is_blocked(p.x, p.y + 1, p.z) && !t.is_blocked(p.x, p.y + 2, p.z)
        };
        //横向铺板不改变高度，若本层外围没有能走到的格子，整层都不可能接入。
        let mut floors = FastMap::default();
        let mut seeds: Vec<_> = stands.filter_map(|(stand, jobs)| {
            let p = stand - IVec3::Y;
            if !free(p) { return None; }
            let reachable = floors.entry(stand.y).or_insert_with(|| self.world.topology.touches_box(home,
                IVec3::new(lo.x - 3, stand.y, lo.y - 3), IVec3::new(hi.x + 3, stand.y, hi.y + 3)));
            reachable.then_some((p, jobs))
        }).collect();
        if seeds.is_empty() { return None; }
        seeds.sort_unstable_by_key(|&(p, jobs)| (std::cmp::Reverse(jobs), (p - self.feet).length_squared(), p.y, p.z, p.x));
        let mut seen: FastSet<_> = seeds.iter().map(|&(p, _)| p).collect();
        let mut queue: VecDeque<_> = seeds.into_iter().map(|(p, _)| (p, 1)).collect();
        while let Some((p, distance)) = queue.pop_front() {
            for normal in SIDES {
                let base = p - normal;
                let stand = base + IVec3::Y;
                if t.is_solid_support(base.x, base.y, base.z) {
                    if !self.unavailable.contains(&base) && self.world.topology.region_of(stand) == home
                        && hammer_path(t, stand, p) {
                        return Some((Column { next: p, normal, height: 1, ladder: false, landing: None }, vec![stand]));
                    }
                } else if distance < steps && seen.insert(base) && free(base) {
                    queue.push_back((base, distance + 1));
                }
            }
        }
        None
    }
}
