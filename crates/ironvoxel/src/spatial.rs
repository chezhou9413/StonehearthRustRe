use glam::Vec3;

const CELL_SHIFT: i32 = 3;

//按水平坐标划分八格宽的空间桶，复用各桶内的实体编号数组。
#[derive(Default)]
pub struct SpatialLayer {
    grid_w: usize,
    grid_h: usize,
    buckets: Vec<Vec<usize>>,
    occupied: Vec<usize>,
}

impl SpatialLayer {
    //地图尺寸不变时只清空上一轮写过的桶。
    pub fn reset(&mut self, world_x: i32, world_z: i32) {
        let gw = ((world_x + (1 << CELL_SHIFT) - 1) >> CELL_SHIFT).max(1) as usize;
        let gh = ((world_z + (1 << CELL_SHIFT) - 1) >> CELL_SHIFT).max(1) as usize;
        if self.grid_w != gw || self.grid_h != gh {
            self.grid_w = gw;
            self.grid_h = gh;
            self.buckets = vec![Vec::new(); gw * gh];
            self.occupied.clear();
        } else {
            for idx in self.occupied.drain(..) {
                self.buckets[idx].clear();
            }
        }
    }

    //分桶使用与半径查询相同的边界。
    fn bucket_at(&self, x: i32, z: i32) -> usize {
        let bx = (x >> CELL_SHIFT).clamp(0, self.grid_w as i32 - 1) as usize;
        let bz = (z >> CELL_SHIFT).clamp(0, self.grid_h as i32 - 1) as usize;
        bx + bz * self.grid_w
    }

    //同一格内的多个单位只登记一次桶下标。
    #[inline]
    pub fn insert(&mut self, idx: usize, x: i32, z: i32) {
        if self.buckets.is_empty() {
            return;
        }
        let bucket = self.bucket_at(x, z);
        if self.buckets[bucket].is_empty() {
            self.occupied.push(bucket);
        }
        self.buckets[bucket].push(idx);
    }

    //单点查询直接借用所在桶，空城不分配网格。
    pub fn at(&self, x: i32, z: i32) -> &[usize] {
        if self.buckets.is_empty() {
            return &[];
        }
        &self.buckets[self.bucket_at(x, z)]
    }

    //只细查可能比当前结果更近的非空桶。等距时沿用物品原来的数组顺序。
    pub fn nearest(&self, pos: Vec3, distance_sq: impl Fn(usize) -> Option<f32>) -> Option<usize> {
        let mut best = (f32::INFINITY, usize::MAX);
        let size = (1 << CELL_SHIFT) as f32;
        for &bucket in &self.occupied {
            let x = (bucket % self.grid_w) as f32 * size;
            let z = (bucket / self.grid_w) as f32 * size;
            let dx = pos.x - pos.x.clamp(x, x + size);
            let dz = pos.z - pos.z.clamp(z, z + size);
            if dx * dx + dz * dz > best.0 {
                continue;
            }
            for &i in &self.buckets[bucket] {
                if let Some(d) = distance_sq(i)
                    && (d, i) < best
                {
                    best = (d, i);
                }
            }
        }
        (best.1 != usize::MAX).then_some(best.1)
    }

    //合并矩形相交的桶，跨桶对象只返回一次，结果保持原数组顺序。
    pub fn in_rect(&self, lo: glam::IVec2, hi: glam::IVec2) -> Vec<usize> {
        if self.buckets.is_empty() {
            return Vec::new();
        }
        let a = self.bucket_at(lo.x, lo.y);
        let b = self.bucket_at(hi.x, hi.y);
        if a == b {
            return self.buckets[a].clone();
        }
        let mut out = Vec::new();
        for row in a / self.grid_w..=b / self.grid_w {
            for col in a % self.grid_w..=b % self.grid_w {
                out.extend_from_slice(&self.buckets[row * self.grid_w + col]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    //移除单格登记的编号，最后一个编号离开时一并注销空桶。
    pub fn remove(&mut self, id: usize, x: i32, z: i32) {
        let bucket = self.bucket_at(x, z);
        let entries = &mut self.buckets[bucket];
        let slot = entries.iter().position(|&entry| entry == id).expect("移除的空间条目尚未登记");
        entries.swap_remove(slot);
        if entries.is_empty() {
            self.occupied.retain(|&b| b != bucket);
        }
    }

    //快速移动的角色可能跨过整个门框，将位移段所跨的桶都纳入查询。
    pub fn insert_span(&mut self, idx: usize, from: Vec3, to: Vec3) {
        let lo = from.min(to).floor().as_ivec3();
        let hi = from.max(to).floor().as_ivec3();
        let bx = |x: i32| (x >> CELL_SHIFT).clamp(0, self.grid_w as i32 - 1) as usize;
        let bz = |z: i32| (z >> CELL_SHIFT).clamp(0, self.grid_h as i32 - 1) as usize;
        for z in bz(lo.z)..=bz(hi.z) {
            for x in bx(lo.x)..=bx(hi.x) {
                let bucket = x + z * self.grid_w;
                if self.buckets[bucket].is_empty() {
                    self.occupied.push(bucket);
                }
                self.buckets[bucket].push(idx);
            }
        }
    }

    //查询以 (pos.x, pos.z) 为中心、半径 radius 格矩形覆及桶内的候选实体下标。
    pub fn query_radius(&self, pos: Vec3, radius: f32, out: &mut Vec<usize>) {
        out.clear();
        if self.buckets.is_empty() {
            return;
        }
        let min_x = (((pos.x - radius).floor() as i32) >> CELL_SHIFT).clamp(0, self.grid_w as i32 - 1) as usize;
        let max_x = (((pos.x + radius).ceil() as i32) >> CELL_SHIFT).clamp(0, self.grid_w as i32 - 1) as usize;
        let min_z = (((pos.z - radius).floor() as i32) >> CELL_SHIFT).clamp(0, self.grid_h as i32 - 1) as usize;
        let max_z = (((pos.z + radius).ceil() as i32) >> CELL_SHIFT).clamp(0, self.grid_h as i32 - 1) as usize;
        for bz in min_z..=max_z {
            let row = bz * self.grid_w;
            for bx in min_x..=max_x {
                out.extend_from_slice(&self.buckets[row + bx]);
            }
        }
    }
}
