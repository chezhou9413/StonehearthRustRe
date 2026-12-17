use glam::IVec3;

use super::{CHUNK_SIZE, CHUNK_VOLUME, VoxelChunk, VoxelWorld};

impl VoxelChunk {
    //普通分块不分配颜色表，网格合并只需检查当前分块。
    #[inline]
    pub fn landmark_color(&self, x: usize, y: usize, z: usize) -> Option<[u8; 3]> {
        self.landmark_colors.as_ref()?[Self::idx(x, y, z)]
    }

    //地标颜色只覆盖外观，挖掉方块时由材质写入逻辑一同清除。
    pub(super) fn set_landmark_color(&mut self, local: usize, color: Option<[u8; 3]>) -> bool {
        if self.landmark_colors.as_ref().and_then(|row| row[local]) == color { return false; }
        let table = self.landmark_colors.get_or_insert_with(|| Box::new([None; CHUNK_VOLUME]));
        table[local] = color;
        true
    }
}

impl VoxelWorld {
    //返回世界格所在分块及颜色下标。
    fn color_index(&self, p: IVec3) -> Option<(usize, usize)> {
        if !self.in_bounds(p.x, p.y, p.z) { return None; }
        let [x, y, z] = p.to_array().map(|n| n as usize);
        let chunk = self.chunk_index(x / CHUNK_SIZE, y / CHUNK_SIZE, z / CHUNK_SIZE);
        Some((chunk, VoxelChunk::idx(x % CHUNK_SIZE, y % CHUNK_SIZE, z % CHUNK_SIZE)))
    }

    //存档与联机差分按最终材质读取这一格的外观。
    pub fn landmark_color(&self, p: IVec3) -> Option<[u8; 3]> {
        let (chunk, local) = self.color_index(p)?;
        self.chunks[chunk].landmark_colors.as_ref()?[local]
    }

    //同一材质换色只更新网格，保留寻路和水流状态。
    pub fn set_landmark_color(&mut self, p: IVec3, color: Option<[u8; 3]>) -> bool {
        let Some((chunk, local)) = self.color_index(p) else { return false; };
        if !self.chunks[chunk].set_landmark_color(local, color) { return false; }
        self.mark_chunk_dirty(chunk);
        true
    }
}
