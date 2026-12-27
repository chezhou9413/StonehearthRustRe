use std::{cmp::Reverse, collections::BinaryHeap};

use super::{IVec3, TopologyRegions, VoxelWorld};
use crate::pathfinder::{FastMap, FastSet};

impl TopologyRegions {
    //跨块时按通路代价选路，桥面与岸上的干路可以赢过穿湖的近道。
    pub(crate) fn corridor(&self, world: &VoxelWorld, start: IVec3, goals: &[IVec3]) -> Option<FastSet<IVec3>> {
        let region = self.region_of(start);
        if region == 0 { return None; }
        let targets: FastSet<_> = goals.iter().copied()
            .filter(|&p| self.region_of(p) == region && world.is_walkable(p.x, p.y, p.z))
            .filter_map(|p| self.component_at(p)).collect();
        if targets.is_empty() { return None; }

        let first = self.component_at(start)?;
        let mut queue = BinaryHeap::from([Reverse((0u32, first))]);
        let mut parents = FastMap::default();
        parents.insert(first, (0u32, first));
        let mut sources = Vec::with_capacity(8);
        while let Some(Reverse((cost, at @ (chunk, local)))) = queue.pop() {
            if cost > parents[&at].0 { continue; }
            if targets.contains(&at) {
                let mut route = FastSet::default();
                let mut node = at;
                loop {
                    let chunk = world.chunks()[node.0].coord;
                    route.insert(chunk);
                    //河岸分块额外保留两侧和上层，允许细搜选择附近的窄桥。
                    let center = chunk * crate::CHUNK_SIZE as i32 + IVec3::splat(crate::CHUNK_SIZE as i32 / 2);
                    if !world.is_dry_ground(center.x, center.z) {
                        route.extend([IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y]
                            .map(|side| chunk + side));
                    }
                    if node == first { return Some(route); }
                    node = parents[&node].1;
                }
            }
            //跨块边只存一次，去程和回程都可以用同一条边。
            sources.clear();
            self.boundary_sources(world, chunk, &mut sources);
            for &source in &sources {
                for edge in &self.links[source] {
                    let next = if source == chunk && edge.from == local {
                        (edge.chunk, edge.to)
                    } else if edge.chunk == chunk && edge.to == local {
                        (source, edge.from)
                    } else { continue };
                    //一段浅水的步价约是同长度干路的四倍，细搜再逐格计算水深。
                    let total = cost + if edge.wet { 4 } else { 1 };
                    if parents.get(&next).is_none_or(|(best, _)| total < *best) {
                        parents.insert(next, (total, at));
                        queue.push(Reverse((total, next)));
                    }
                }
            }
        }
        None
    }
}
