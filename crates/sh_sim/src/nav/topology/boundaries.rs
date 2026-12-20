use super::{CHUNK_SIZE, TopologyRegions, VoxelWorld, can_step_between};
use glam::IVec3;

//只记分块和局部编号，其他分块的连通域数量变化不会使缓存失效。
#[derive(Clone, Copy, Eq, Ord, PartialEq, PartialOrd)]
pub(super) struct Boundary {
    pub from: u16,
    pub chunk: usize,
    pub to: u16,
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
        let sx = self.chunks_x;
        let sz = self.chunks_z;
        let p = world.chunks()[i].coord;
        indices.push(i);
        if p.x > 0 { indices.push(i - 1); }
        if p.z > 0 { indices.push(i - sx); }
        if p.y == 0 { return; }
        let below = i - sx * sz;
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
            if !world.in_bounds(b.x, b.y, b.z) { return; }
            let q = b / side;
            let chunk = q.x as usize + self.chunks_x * (q.z as usize + self.chunks_z * q.y as usize);
            let target = &self.chunk_data[chunk];
            if target.comp_count == 0 { return; }
            let rel = b - q * side;
            let to = target.comp[crate::voxel_world::VoxelChunk::idx(rel.x as usize, rel.y as usize, rel.z as usize)];
            if to == 0 { return; }
            let pass = if a.x == b.x && a.z == b.z {
                world.is_ladder(a.x, a.y, a.z) || world.is_ladder(b.x, b.y, b.z)
            } else {
                can_step_between(world, a, b)
            };
            if pass {
                let edge = Boundary { from, chunk, to };
                if links.last() != Some(&edge) { links.push(edge); }
            }
        };
        for u in 0..CHUNK_SIZE {
            for v in 0..CHUNK_SIZE {
                let end = CHUNK_SIZE - 1;
                for (x, y, z, dir) in [(end, u, v, IVec3::X), (u, v, end, IVec3::Z), (u, end, v, IVec3::Y)] {
                    let from = cr.comp[crate::voxel_world::VoxelChunk::idx(x, y, z)];
                    if from == 0 { continue; }
                    let a = origin + IVec3::new(x as i32, y as i32, z as i32);
                    if dir == IVec3::Y {
                        for offset in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                            connect(from, a, a + dir + offset);
                        }
                    } else {
                        connect(from, a, a + dir);
                        if y > 0 { connect(from, a, a + dir - IVec3::Y); }
                        if y < end { connect(from, a, a + dir + IVec3::Y); }
                    }
                }
            }
        }
        links.sort_unstable();
        links.dedup();
        links
    }
}
