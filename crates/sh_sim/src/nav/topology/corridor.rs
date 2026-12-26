use std::collections::{VecDeque, hash_map::Entry};

use super::{IVec3, TopologyRegions, VoxelWorld};
use crate::pathfinder::{FastMap, FastSet};

impl TopologyRegions {
    //沿真实的跨块通路找出一条分块路线，保留洞内、地表和梯段各自的高度。
    pub(crate) fn corridor(&self, world: &VoxelWorld, start: IVec3, goals: &[IVec3]) -> Option<FastSet<IVec3>> {
        let region = self.region_of(start);
        if region == 0 { return None; }
        let targets: FastSet<_> = goals.iter().copied()
            .filter(|&p| self.region_of(p) == region && world.is_walkable(p.x, p.y, p.z))
            .filter_map(|p| self.component_at(p)).collect();
        if targets.is_empty() { return None; }

        let first = self.component_at(start)?;
        let mut queue = VecDeque::from([first]);
        let mut parents = FastMap::default();
        parents.insert(first, first);
        let mut sources = Vec::with_capacity(8);
        while let Some(at @ (chunk, local)) = queue.pop_front() {
            if targets.contains(&at) {
                let mut route = FastSet::default();
                let mut node = at;
                loop {
                    let chunk = world.chunks()[node.0].coord;
                    route.insert(chunk);
                    //分块最短路可能沿河道穿过，给实际步价搜索保留两岸和相邻桥面的入口。
                    let center = chunk * crate::CHUNK_SIZE as i32 + IVec3::splat(crate::CHUNK_SIZE as i32 / 2);
                    if !world.is_dry_ground(center.x, center.z) {
                        route.extend([IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::Y]
                            .map(|side| chunk + side));
                    }
                    if node == first { return Some(route); }
                    node = parents[&node];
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
                    if let Entry::Vacant(entry) = parents.entry(next) {
                        entry.insert(at);
                        queue.push_back(next);
                    }
                }
            }
        }
        None
    }
}
