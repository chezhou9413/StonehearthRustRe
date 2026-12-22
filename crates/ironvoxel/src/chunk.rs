mod rows;
use rows::PackedRows;

pub const CHUNK_SIZE: usize = 16;
pub const CHUNK_VOLUME: usize = CHUNK_SIZE * CHUNK_SIZE * CHUNK_SIZE;

//区块内沿 X 连续存储，同层按 Z 排行，各层按 Y 堆叠。
#[inline]
pub const fn cell_index(x: usize, y: usize, z: usize) -> usize {
    (y * CHUNK_SIZE + z) * CHUNK_SIZE + x
}

//一个区块存放一种数据。全空、纯色或标记相同的区块都只保存一个值。
pub enum Chunk<T> {
    Uniform(T),
    Dense(Box<[T; CHUNK_VOLUME]>),
    Packed(Box<PackedRows<T>>),
}

impl<T: Copy + Eq> Chunk<T> {
    //均匀块的数据已经包含在区块结构中，只计算实际分配的堆空间。
    pub fn heap_bytes(&self) -> usize {
        match self {
            Self::Uniform(_) => 0,
            Self::Dense(cells) => std::mem::size_of_val(cells.as_ref()),
            Self::Packed(rows) => rows.bytes(),
        }
    }

    //读取区块局部坐标上的值。
    #[inline]
    pub fn get(&self, x: usize, y: usize, z: usize) -> T {
        match self {
            Self::Uniform(value) => *value,
            Self::Dense(cells) => cells[cell_index(x, y, z)],
            Self::Packed(rows) => rows.get(cell_index(x, y, z)),
        }
    }

    //沿 X 轴读取一整行，供网格构建批量采样。
    #[inline]
    pub fn fill_row(&self, y: usize, z: usize, dst: &mut [T]) {
        match self {
            Self::Uniform(value) => dst.fill(*value),
            Self::Packed(rows) => rows.fill(y * CHUNK_SIZE + z, dst),
            Self::Dense(cells) => {
                let start = cell_index(0, y, z);
                dst.copy_from_slice(&cells[start..start + CHUNK_SIZE]);
            }
        }
    }

    //按局部索引替换一格，返回原值。首次写入不同值时才分配整块内存。
    #[inline]
    pub fn replace(&mut self, index: usize, value: T) -> T {
        match self {
            Self::Uniform(old) => {
                let old = *old;
                if old != value {
                    let mut cells = Box::new([old; CHUNK_VOLUME]);
                    cells[index] = value;
                    *self = Self::Dense(cells);
                }
                old
            }
            Self::Dense(cells) => std::mem::replace(&mut cells[index], value),
            Self::Packed(rows) => {
                let old = rows.get(index);
                if old != value {
                    let mut cells = Box::new([old; CHUNK_VOLUME]);
                    for (i, row) in cells.chunks_exact_mut(CHUNK_SIZE).enumerate() {
                        rows.fill(i, row);
                    }
                    cells[index] = value;
                    *self = Self::Dense(cells);
                }
                old
            }
        }
    }

    //释放不再频繁编辑的区块数组，只有真正写入不同材质时才重新展开。
    pub fn pack_rows(&mut self) {
        self.compact();
        if let Self::Dense(cells) = self
            && let Some(rows) = PackedRows::pack(cells)
        {
            *self = Self::Packed(rows);
        }
    }

    //批量写入结束后收拢均匀区块，避免逐格写入时反复扫描。
    pub fn compact(&mut self) {
        if let Self::Dense(cells) = self {
            let first = cells[0];
            if cells.iter().all(|&value| value == first) {
                *self = Self::Uniform(first);
            }
        }
    }
}
