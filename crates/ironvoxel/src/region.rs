use crate::{CHUNK_SIZE, ChunkGrid};
use glam::IVec3;

//每个方向按四个区块分区。一个完整区域覆盖 64 × 64 × 64 格。
pub const REGION_SIDE: usize = 4;

//区域可按需加载，地图边缘的区域只包含实际存在的区块。
#[derive(Clone, Copy)]
pub struct Region {
    grid: ChunkGrid,
    start: [usize; 3],
    end: [usize; 3],
}

impl Region {
    //区域的区块坐标原点。
    #[inline]
    pub fn key(self) -> [usize; 3] {
        self.start
    }

    //区域在世界中的半开体素范围。
    pub fn bounds(self) -> (IVec3, IVec3) {
        let cell = |p: [usize; 3]| IVec3::from_array(p.map(|n| (n * CHUNK_SIZE) as i32));
        (cell(self.start), cell(self.end))
    }

    //区域内沿用整图编号，卸载其他区域不会改变已有索引。
    pub fn indices(self) -> impl Iterator<Item = usize> {
        let [x, y, z] = self.start;
        let [right, top, back] = self.end;
        (y..top).flat_map(move |cy| (z..back).flat_map(move |cz| (x..right).map(move |cx| self.grid.index(cx, cy, cz))))
    }
}

impl ChunkGrid {
    //按区块编号定位所属区域，无需遍历其他区域。
    pub fn region_key(self, chunk: usize) -> [usize; 3] {
        self.coords(chunk).map(|n| n / REGION_SIDE * REGION_SIDE)
    }

    //按层遍历粗分区，视锥筛选在逐块读取之前完成。
    pub fn regions(self) -> impl Iterator<Item = Region> {
        (0..self.y).step_by(REGION_SIDE).flat_map(move |y| {
            (0..self.z).step_by(REGION_SIDE).flat_map(move |z| {
                (0..self.x).step_by(REGION_SIDE).map(move |x| Region {
                    grid: self,
                    start: [x, y, z],
                    end: [(x + REGION_SIDE).min(self.x), (y + REGION_SIDE).min(self.y), (z + REGION_SIDE).min(self.z)],
                })
            })
        })
    }
}
