use glam::Vec3;

const CELL_SHIFT: i32 = 3;

// 单类实体的 8x8 扁平空间哈希桶（复用内层 Vec 缓冲，零每帧堆分配）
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
        if self.buckets[bucket].is_empty() { self.occupied.push(bucket); }
        self.buckets[bucket].push(idx);
    }

    //移除单格登记的编号，最后一个编号离开时一并注销空桶。
    pub(crate) fn remove(&mut self, id: usize, x: i32, z: i32) {
        let bucket = self.bucket_at(x, z);
        let entries = &mut self.buckets[bucket];
        let slot = entries.iter().position(|&entry| entry == id).expect("待移除的采集点必须已登记");
        entries.swap_remove(slot);
        if entries.is_empty() { self.occupied.retain(|&b| b != bucket); }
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
                if self.buckets[bucket].is_empty() { self.occupied.push(bucket); }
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

//场景索引按版本和数组长度更新。插入、移动、拾取标记变更时更新版本，单独删除由长度变化识别。
#[derive(Default)]
pub struct LayoutRevisions {
    pub nodes: u64,
    pub items: u64,
    pub plots: u64,
    pub furniture: u64,
}

//动态实体使用附近查询，低频移动的物体按各自的布局更新。
#[derive(Default)]
pub struct SpatialGrid {
    pub layout: LayoutRevisions,
    //同一步的挖掘与地术施法结束后统一检查失去支撑的货位。
    pub(crate) opened_floors: std::collections::HashSet<glam::IVec3>,
    //战斗结算前重建一次，同一步内的飞行物和动作按实体编号共用。
    pub(crate) battle_citizens: super::EntityIndex,
    pub(crate) battle_hostiles: super::EntityIndex,
    //与当轮战斗索引同序，多名战士搜索目标时共用。
    pub(crate) battle_menace: Vec<f32>,
    //按本轮怪物下标记录感知半径，索敌、治疗和支援读取同一份物种数据。
    pub(crate) battle_sight: Vec<f32>,
    //近战选位和横扫共用主目标的实体半径。
    pub(crate) battle_radius: Vec<f32>,
    //同一模拟步的受击居民下标、敌人编号和实际伤害，居民移除前使用。
    pub(crate) battle_hits: Vec<(usize, u32, f32)>,
    //敌人受到的威胁在居民全部出手后按受击者汇总，战吼也会登记。
    pub(crate) enemy_hits: Vec<(usize, u32, f32)>,
    pub(crate) battle_wildlife: super::EntityIndex,
    pub citizens: SpatialLayer,
    pub hostiles: SpatialLayer,
    pub loose_items: SpatialLayer,
    pub furniture: SpatialLayer,
    //采集点以稳定的实体编号登记，交换删除不会让同一桶中的其他采集点失效。
    pub harvest_nodes: SpatialLayer,
    pub wild_critters: SpatialLayer,
}

impl SpatialGrid {
}
