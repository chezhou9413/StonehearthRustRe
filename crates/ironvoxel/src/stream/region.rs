use crate::{CHUNK_SIZE, Chunk, ChunkGrid, World, cell_index, region::REGION_SIDE};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const REGION_SIZE: i32 = (CHUNK_SIZE * REGION_SIDE) as i32;
pub const GRID: ChunkGrid = ChunkGrid { x: REGION_SIDE, y: REGION_SIDE, z: REGION_SIDE };

//带符号的区域坐标。整除向下取整，负一格位于负一区域的最后一格。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct RegionKey(pub [i32; 3]);

impl RegionKey {
    //按绝对格坐标定位，不通过浮点数计算。
    pub fn at(cell: IVec3) -> Self {
        Self(cell.to_array().map(|v| v.div_euclid(REGION_SIZE)))
    }

    //世界格坐标能表示的区域范围内，每个原点都可精确还原。
    pub fn origin(self) -> IVec3 {
        IVec3::from_array(self.0) * REGION_SIZE
    }

    //区内编号按 X、Z、Y 排列，地形文件与网络包使用同一布局。
    pub fn locate(cell: IVec3) -> (Self, u32) {
        let key = Self::at(cell);
        let p = cell - key.origin();
        (key, ((p.y * REGION_SIZE + p.z) * REGION_SIZE + p.x) as u32)
    }

    //解码输入时先核对区域和格号，防止坐标越界后回绕。
    pub fn cell(self, index: u32) -> Option<IVec3> {
        if index >= REGION_SIZE.pow(3) as u32 || self.0.iter().any(|v| v.checked_mul(REGION_SIZE).is_none()) {
            return None;
        }
        let i = index as i32;
        Some(
            self.origin() + IVec3::new(i % REGION_SIZE, i / (REGION_SIZE * REGION_SIZE), i / REGION_SIZE % REGION_SIZE),
        )
    }

    //先加载焦点附近的区域，同距离按区域编号排序。
    pub fn around(self, radius: i32, vertical: i32) -> Vec<Self> {
        let mut keys = Vec::new();
        for z in -radius..=radius {
            for y in -vertical..=vertical {
                for x in -radius..=radius {
                    let offset = IVec3::new(x, y, z);
                    if let Some(key) = self.offset(offset) {
                        keys.push((offset.length_squared(), key));
                    }
                }
            }
        }
        keys.sort_unstable();
        keys.into_iter().map(|(_, key)| key).collect()
    }

    //不让世界边界的一侧回绕到另一侧。
    pub(super) fn offset(self, delta: IVec3) -> Option<Self> {
        let mut next = self.0;
        for (v, offset) in next.iter_mut().zip(delta.to_array()) {
            *v = v.checked_add(offset)?;
            v.checked_mul(REGION_SIZE)?;
        }
        Some(Self(next))
    }
}

//局部索引沿 X、Z、Y 排列，持久化只保留实际编辑的格子。
pub type Edits<T> = BTreeMap<u32, T>;

//区域内的区块与修改集分开，上传网格不会清除未保存的修改。
pub struct Page<T> {
    pub(super) world: World<Chunk<T>>,
    pub(super) edits: Edits<T>,
    pub(super) changed: bool,
}

impl<T: Copy + Eq + Send> Page<T> {
    //生成函数接收每个区块的世界格原点。区块编号不受线程完成顺序影响。
    pub fn generate(
        key: RegionKey,
        edits: Edits<T>,
        generate: impl Fn(IVec3) -> Chunk<T> + Sync + Send,
    ) -> Result<Self, String> {
        let mut world = World::generate(GRID, |coord| {
            generate(key.origin() + IVec3::from_array(coord.map(|n| (n * CHUNK_SIZE) as i32)))
        });
        for (&id, &value) in &edits {
            let pos = key.cell(id).ok_or_else(|| format!("区域 {:?} 格子编号 {id} 越界", key.0))? - key.origin();
            let (chunk, [x, y, z]) = GRID.locate(pos).unwrap();
            world[chunk].replace(cell_index(x, y, z), value);
        }
        Ok(Self { world, edits, changed: false })
    }

    //保留最终材质，包括把非空原生地块挖成空气的修改。
    pub(super) fn replace(&mut self, pos: IVec3, value: T) -> T {
        let old = self.world.replace_cell(pos, value).unwrap();
        if old != value {
            self.edits.insert(RegionKey::locate(pos).1, value);
            self.changed = true;
        }
        old
    }
}
