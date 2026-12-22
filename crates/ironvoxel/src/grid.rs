use crate::CHUNK_SIZE;
use glam::IVec3;

//有界地图的区块布局。每个轴的长度以区块为单位，区块数据由调用方持有。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ChunkGrid {
    pub x: usize,
    pub y: usize,
    pub z: usize,
}

impl ChunkGrid {
    //一层水平区块的数量，也是上下相邻区块的索引间距。
    #[inline]
    pub fn layer_len(self) -> usize {
        self.x * self.z
    }

    //整张地图的区块总数。
    #[inline]
    pub fn chunk_count(self) -> usize {
        self.layer_len() * self.y
    }

    //世界坐标的上界，不包含上界本身。
    #[inline]
    pub fn size(self) -> IVec3 {
        IVec3::new(self.x as i32, self.y as i32, self.z as i32) * CHUNK_SIZE as i32
    }

    //检查世界格是否落在地图内。
    #[inline]
    pub fn contains(self, cell: IVec3) -> bool {
        let size = self.size();
        cell.x >= 0 && cell.y >= 0 && cell.z >= 0 && cell.x < size.x && cell.y < size.y && cell.z < size.z
    }

    //已知有效的区块坐标按 X、Z、Y 顺序线性排列。
    #[inline]
    pub fn index(self, x: usize, y: usize, z: usize) -> usize {
        x + self.x * (z + self.z * y)
    }

    //查询可能越界的区块，避免越过行尾时误读下一行。
    #[inline]
    pub fn checked_index(self, coord: IVec3) -> Option<usize> {
        let [x, y, z] = coord.to_array().map(|v| v as usize);
        if x >= self.x || y >= self.y || z >= self.z {
            return None;
        }
        Some(self.index(x, y, z))
    }

    //将有效区块编号还原为三个轴上的区块坐标。
    #[inline]
    pub fn coords(self, index: usize) -> [usize; 3] {
        [index % self.x, index / self.layer_len(), index / self.x % self.z]
    }

    //一次定位到区块编号和块内坐标，越界格由游戏决定如何处理。
    #[inline]
    pub fn locate(self, cell: IVec3) -> Option<(usize, [usize; 3])> {
        if !self.contains(cell) {
            return None;
        }
        let [x, y, z] = cell.to_array().map(|v| v as usize);
        let index = self.index(x / CHUNK_SIZE, y / CHUNK_SIZE, z / CHUNK_SIZE);
        Some((index, [x % CHUNK_SIZE, y % CHUNK_SIZE, z % CHUNK_SIZE]))
    }

    //遍历采样范围覆盖此格的区块。面剔除读取邻格，四角遮蔽还会读取斜邻格。
    #[inline]
    pub fn mesh_chunks(self, cell: IVec3, mut visit: impl FnMut(usize)) {
        if !self.contains(cell) {
            return;
        }
        let side = CHUNK_SIZE as i32;
        let lo = (cell - IVec3::ONE).max(IVec3::ZERO) / side;
        let hi = (cell + IVec3::ONE).min(self.size() - IVec3::ONE) / side;
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                for x in lo.x..=hi.x {
                    visit(self.index(x as usize, y as usize, z as usize));
                }
            }
        }
    }
}
