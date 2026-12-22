use crate::{Chunk, ChunkGrid, cell_index};
use glam::IVec3;
use rayon::prelude::*;
use std::ops::{Index, IndexMut};
use std::sync::atomic::{AtomicU64, Ordering};

//运行期地图身份只用于区分缓存，不写入存档，也不参与世界生成或联网校验。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct WorldId(u64);

//常驻的权威地图。编号顺序与生成任务的完成顺序无关，渲染只接收本轮变化。
pub struct World<T> {
    id: WorldId,
    grid: ChunkGrid,
    chunks: Box<[T]>,
    marked: Vec<bool>,
    dirty: Vec<usize>,
}

impl<T> World<T> {
    //各区块独立生成，按布局收集，初始时标记全部区块待同步。
    pub fn generate(grid: ChunkGrid, generate: impl Fn([usize; 3]) -> T + Sync + Send) -> Self
    where
        T: Send,
    {
        let count = grid.chunk_count();
        let chunks = (0..count).into_par_iter().map(|i| generate(grid.coords(i))).collect::<Vec<_>>();
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let id = WorldId(NEXT.fetch_add(1, Ordering::Relaxed));
        Self { id, grid, chunks: chunks.into_boxed_slice(), marked: vec![true; count], dirty: (0..count).collect() }
    }

    //不同地图即使尺寸相同，也不会误用上一张图的缓存。
    pub fn id(&self) -> WorldId {
        self.id
    }

    //地图布局与数据一起创建，之后保持一致。
    #[inline]
    pub fn grid(&self) -> ChunkGrid {
        self.grid
    }

    //按地图编号遍历区块。
    pub fn chunks(&self) -> &[T] {
        &self.chunks
    }

    //批量更新派生数据时保持区块数量不变。
    pub fn chunks_mut(&mut self) -> &mut [T] {
        &mut self.chunks
    }

    //同一次同步之前，每个区块只提交一次。
    #[inline]
    pub fn invalidate(&mut self, i: usize) {
        if !self.marked[i] {
            self.marked[i] = true;
            self.dirty.push(i);
        }
    }

    //材质表更换或整图重载后重建所有区块。
    pub fn invalidate_all(&mut self) {
        self.marked.fill(true);
        self.dirty.clear();
        self.dirty.extend(0..self.chunks.len());
    }

    //读取变更列表，待消费者处理后再确认。
    pub fn dirty(&self) -> &[usize] {
        &self.dirty
    }

    //无图形消费者时分批接收区块变更，处理后的区块可以再次进入队列。
    pub fn consume_dirty(&mut self, budget: usize, mut consume: impl FnMut(&mut T)) {
        let start = self.dirty.len().saturating_sub(budget);
        for i in self.dirty.drain(start..) {
            self.marked[i] = false;
            consume(&mut self.chunks[i]);
        }
    }

    //清空本轮变更，只访问实际更新的区块。
    pub fn finish_sync(&mut self) {
        for i in self.dirty.drain(..) {
            self.marked[i] = false;
        }
    }
}

impl<T: Copy + Eq> World<Chunk<T>> {
    //按世界格读取普通体素地图，越界格留给调用者判断。
    #[inline]
    pub fn cell(&self, pos: IVec3) -> Option<T> {
        let (i, [x, y, z]) = self.grid.locate(pos)?;
        Some(self[i].get(x, y, z))
    }

    //同时通知依赖这一格的相邻网格，返回被替换的材质。
    pub fn replace_cell(&mut self, pos: IVec3, value: T) -> Option<T> {
        let (i, [x, y, z]) = self.grid.locate(pos)?;
        let old = self[i].replace(cell_index(x, y, z), value);
        if old != value {
            self.grid.mesh_chunks(pos, |i| self.invalidate(i));
        }
        Some(old)
    }
}

impl<T> Index<usize> for World<T> {
    type Output = T;

    //按区块编号读取数据。
    #[inline]
    fn index(&self, i: usize) -> &T {
        &self.chunks[i]
    }
}

impl<T> IndexMut<usize> for World<T> {
    //更新模拟数据时由调用方决定是否重建表面。
    #[inline]
    fn index_mut(&mut self, i: usize) -> &mut T {
        &mut self.chunks[i]
    }
}
