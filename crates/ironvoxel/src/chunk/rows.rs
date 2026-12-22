use super::{CHUNK_SIZE, CHUNK_VOLUME};

const ROWS: usize = CHUNK_VOLUME / CHUNK_SIZE;
const SINGLE: u16 = 1 << 15;

//每个 X 行独立寻址。高位表示整行相同，低位是该行的首元素索引。
pub struct PackedRows<T> {
    offsets: [u16; ROWS],
    values: Box<[T]>,
}

impl<T: Copy + Eq> PackedRows<T> {
    //仅在压缩收益超过索引和指针开销时替换展开数组。
    pub(super) fn pack(cells: &[T; CHUNK_VOLUME]) -> Option<Box<Self>> {
        let mut offsets = [0u16; ROWS];
        let mut len = 0;
        for (i, row) in cells.chunks_exact(CHUNK_SIZE).enumerate() {
            let same = row[1..].iter().all(|v| *v == row[0]);
            offsets[i] = len as u16 | if same { SINGLE } else { 0 };
            len += if same { 1 } else { CHUNK_SIZE };
        }
        if std::mem::size_of::<Self>() + len * std::mem::size_of::<T>() >= std::mem::size_of_val(cells) {
            return None;
        }
        let mut values = Vec::with_capacity(len);
        for (offset, row) in offsets.iter().zip(cells.chunks_exact(CHUNK_SIZE)) {
            if offset & SINGLE != 0 {
                values.push(row[0]);
            } else {
                values.extend_from_slice(row);
            }
        }
        Some(Box::new(Self { offsets, values: values.into_boxed_slice() }))
    }

    //随机读取只查一次行索引，寻路和水流不需要解压整块。
    #[inline]
    pub(super) fn get(&self, index: usize) -> T {
        let offset = self.offsets[index / CHUNK_SIZE];
        let x = if offset & SINGLE != 0 { 0 } else { index % CHUNK_SIZE };
        self.values[(offset & !SINGLE) as usize + x]
    }

    //网格生成和展开写入共用整行读取。
    pub(super) fn fill(&self, row: usize, dst: &mut [T]) {
        let offset = self.offsets[row];
        let start = (offset & !SINGLE) as usize;
        if offset & SINGLE != 0 {
            dst.fill(self.values[start]);
        } else {
            dst.copy_from_slice(&self.values[start..start + CHUNK_SIZE]);
        }
    }

    //统计实际分配的行索引和有效值。
    pub(super) fn bytes(&self) -> usize {
        std::mem::size_of::<Self>() + std::mem::size_of_val(self.values.as_ref())
    }
}
