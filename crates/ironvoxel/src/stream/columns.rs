use super::{Edits, Page, REGION_SIZE, RegionKey, RegionSource};
use crate::{CHUNK_SIZE, Chunk, cell_index};
use std::sync::Arc;

//高度为世界格坐标，表层以下按厚度填充，空列由另一张地图负责。
#[derive(Clone, Copy)]
pub struct Column<T> {
    pub height: i32,
    pub surface: T,
    pub soil: T,
    pub depth: u8,
    pub rock: T,
}

pub type Columns<T> = Arc<[Option<Column<T>>]>;

//一次调用产生一整个水平区域，同一张高度图可供不同垂直分区使用。
pub trait ColumnSource<T>: Send + Sync {
    fn columns(&self, x: i32, z: i32) -> Result<Columns<T>, String>;
}

//把宿主的列数据展开为带有邻接信息的只读体素页。
pub struct Landscape<T> {
    pub source: Arc<dyn ColumnSource<T>>,
    pub air: T,
}

impl<T: Copy + Send + Sync + Eq + 'static> RegionSource<T> for Landscape<T> {
    //对不相交的区块只分配统一材质。
    fn load(&self, key: RegionKey) -> Result<Page<T>, String> {
        let base = key.origin();
        let cols = self.source.columns(base.x, base.z)?;
        let side = REGION_SIZE as usize;
        if cols.len() != side * side { return Err("区域列数与尺寸不符".into()); }
        Page::generate(key, Edits::new(), |origin| {
            let mut chunk = Chunk::Uniform(self.air);
            let offset = (origin.x - base.x) as usize + side * (origin.z - base.z) as usize;
            for z in 0..CHUNK_SIZE {
                for x in 0..CHUNK_SIZE {
                    let Some(c) = cols[offset + z * side + x] else { continue };
                    let height = i64::from(c.height) - i64::from(origin.y);
                    for y in 0..(height + 1).clamp(0, CHUNK_SIZE as i64) as usize {
                        let depth = height - y as i64;
                        let mat = if depth == 0 { c.surface } else if depth <= i64::from(c.depth) { c.soil } else { c.rock };
                        chunk.replace(cell_index(x, y, z), mat);
                    }
                }
            }
            chunk.compact();
            chunk
        })
    }

    //只读图层不应接收持久写入。
    fn save(&self, _: RegionKey, _: &Edits<T>) -> Result<(), String> {
        Err("只读图层不支持保存编辑".into())
    }
}
