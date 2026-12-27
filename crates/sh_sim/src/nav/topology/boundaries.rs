use super::{CHUNK_SIZE, TopologyRegions, VoxelWorld, can_step_between};
use glam::IVec3;
use ironvoxel::cell_index;

//只记分块和局部编号，其他分块的连通域数量变化不会使缓存失效。
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Boundary {
    pub from: u16,
    pub chunk: usize,
    pub to: u16,
    pub wet: bool,
}

impl Boundary {
    //水位变化只影响路线代价，不影响同一对区域的连通性。
    pub(super) fn endpoints(&self) -> (u16, usize, u16) { (self.from, self.chunk, self.to) }
}

impl TopologyRegions {
    //每条跨块边只由正向面记录。相邻层的横向台阶由下层分块负责。
    pub(super) fn affected_faces(&self, world: &VoxelWorld, changed: &[usize]) -> Vec<usize> {
        let mut indices = Vec::with_capacity(changed.len() * 8);
        for &i in changed {
            self.boundary_sources(world, i, &mut indices);
        }
        indices.sort_unstable();
        indices.dedup();
        indices
    }

    //更新边界和双向通行查询都要检查可能记录本块出入口的相邻分块。
    pub(super) fn boundary_sources(&self, world: &VoxelWorld, i: usize, indices: &mut Vec<usize>) {
        let sx = self.grid.x;
        let sz = self.grid.z;
        let p = world.chunks()[i].coord;
        indices.push(i);
        if p.x > 0 { indices.push(i - 1); }
        if p.z > 0 { indices.push(i - sx); }
        if p.y == 0 { return; }
        let below = i - self.grid.layer_len();
        indices.push(below);
        if p.x > 0 { indices.push(below - 1); }
        if p.z > 0 { indices.push(below - sx); }
        if p.x as usize + 1 < sx { indices.push(below + 1); }
        if p.z as usize + 1 < sz { indices.push(below + sx); }
    }

    //检查变更块的三个正向面。一个局部区域对只保留一条边。
    pub(super) fn boundary_links(&self, world: &VoxelWorld, i: usize) -> Vec<Boundary> {
        let mut links = Vec::new();
        let cr = &self.chunk_data[i];
        if cr.comp_count == 0 { return links; }
        let side = CHUNK_SIZE as i32;
        let origin = world.chunks()[i].coord * side;
        let mut connect = |from: u16, a: IVec3, b: IVec3| {
            let Some((chunk, [x, y, z])) = self.grid.locate(b) else { return; };
            let target = &self.chunk_data[chunk];
            if target.comp_count == 0 { return; }
            let to = target.comp[cell_index(x, y, z)];
            if to == 0 { return; }
            let pass = if a.x == b.x && a.z == b.z {
                world.is_ladder(a.x, a.y, a.z) || world.is_ladder(b.x, b.y, b.z)
            } else {
                can_step_between(world, a, b)
            };
            if pass {
                let wet = world.get(a.x, a.y, a.z).is_water() || world.get(b.x, b.y, b.z).is_water();
                let edge = Boundary { from, chunk, to, wet };
                if links.last() != Some(&edge) { links.push(edge); }
            }
        };
        for u in 0..CHUNK_SIZE {
            for v in 0..CHUNK_SIZE {
                let end = CHUNK_SIZE - 1;
                //跨两格上岸的下端也可能位于分块顶面下方一格。
                for (x, y, z, dir) in [(end, u, v, IVec3::X), (u, v, end, IVec3::Z),
                    (u, end, v, IVec3::Y), (u, end - 1, v, IVec3::Y)] {
                    let from = cr.comp[cell_index(x, y, z)];
                    if from == 0 { continue; }
                    let a = origin + IVec3::new(x as i32, y as i32, z as i32);
                    if dir == IVec3::Y {
                        if y == end { connect(from, a, a + dir); }
                        for offset in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                            if y == end { connect(from, a, a + dir + offset); }
                            connect(from, a, a + dir * 2 + offset);
                        }
                    } else {
                        connect(from, a, a + dir);
                        if y > 0 { connect(from, a, a + dir - IVec3::Y); }
                        if y < end { connect(from, a, a + dir + IVec3::Y); }
                        if y >= 2 { connect(from, a, a + dir - IVec3::Y * 2); }
                        if y + 2 <= end { connect(from, a, a + dir + IVec3::Y * 2); }
                    }
                }
            }
        }
        links.sort_unstable();
        //同一对区域只要有干燥的跨界格，就优先走该入口。
        links.dedup_by_key(|edge| edge.endpoints());
        links
    }
}
