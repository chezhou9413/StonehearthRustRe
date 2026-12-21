use sh_assets::i18n::ExpectText as _;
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

    //单点查询直接借用所在桶，空城不分配网格。
    pub(crate) fn at(&self, x: i32, z: i32) -> &[usize] {
        if self.buckets.is_empty() { return &[]; }
        &self.buckets[self.bucket_at(x, z)]
    }

    //只细查可能比当前结果更近的非空桶。等距时沿用物品原来的数组顺序。
    pub(crate) fn nearest(&self, pos: Vec3, distance_sq: impl Fn(usize) -> Option<f32>) -> Option<usize> {
        let mut best = (f32::INFINITY, usize::MAX);
        let size = (1 << CELL_SHIFT) as f32;
        for &bucket in &self.occupied {
            let x = (bucket % self.grid_w) as f32 * size;
            let z = (bucket / self.grid_w) as f32 * size;
            let dx = pos.x - pos.x.clamp(x, x + size);
            let dz = pos.z - pos.z.clamp(z, z + size);
            if dx * dx + dz * dz > best.0 { continue; }
            for &i in &self.buckets[bucket] {
                if let Some(d) = distance_sq(i) && (d, i) < best { best = (d, i); }
            }
        }
        (best.1 != usize::MAX).then_some(best.1)
    }

    //合并矩形相交的桶，跨桶对象只返回一次，结果保持原数组顺序。
    pub(crate) fn in_rect(&self, lo: glam::IVec2, hi: glam::IVec2) -> Vec<usize> {
        if self.buckets.is_empty() { return Vec::new(); }
        let a = self.bucket_at(lo.x, lo.y);
        let b = self.bucket_at(hi.x, hi.y);
        if a == b { return self.buckets[a].clone(); }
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
    pub(crate) fn remove(&mut self, id: usize, x: i32, z: i32) {
        let bucket = self.bucket_at(x, z);
        let entries = &mut self.buckets[bucket];
        let slot = entries.iter().position(|&entry| entry == id).expect_text("sim.nav.collection_points_removed_must_registered");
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
    pub sight: u64,
    pub buildings: u64,
    pub nodes: u64,
    pub items: u64,
    pub plots: u64,
    pub furniture: u64,
}

//守军只能前往同一连通区域的目击点，优先接应已经遭到攻击的居民。
pub(crate) struct RaidContact {
    pub id: u32,
    pub point: Vec3,
    pub engaged: bool,
}

//动态实体使用附近查询，低频移动的物体按各自的布局更新。
#[derive(Default)]
pub struct SpatialGrid {
    pub layout: LayoutRevisions,
    //下一次刷新时复用的地形视野，不随快照存储。
    pub(crate) next_visible: Vec<u32>,
    pub(crate) buildings: crate::building::BuildingIndex,
    //同一步的挖掘与地术施法结束后统一检查失去支撑的货位。
    pub(crate) opened_floors: std::collections::HashSet<glam::IVec3>,
    //各在建工地上次核对地基时的地形版本。
    pub(crate) foundation_revision: Option<u64>,
    //战斗结算前重建一次，同一步内的飞行物和动作按实体编号共用。
    pub(crate) battle_citizens: super::EntityIndex,
    pub(crate) battle_hostiles: super::EntityIndex,
    //按城镇和连通区域记录最近一次目击的来袭者。
    pub(crate) raid_contacts: Vec<super::FastIdMap<RaidContact>>,
    //与当轮战斗索引同序，多名战士搜索目标时共用。
    pub(crate) battle_menace: Vec<f32>,
    //按本轮怪物下标记录感知半径，索敌、治疗和支援读取同一份物种数据。
    pub(crate) battle_sight: Vec<f32>,
    //敌军追击按怪物下标轮转，未轮到的单位下一步重新核对当前目标。
    pub(crate) hostile_route_cursor: usize,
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
    //服务端派工按物品变化更新散货和堆场目录。
    pub(crate) cargo: std::sync::OnceLock<crate::hauling::GroundCargo>,
    pub furniture: SpatialLayer,
    pub(crate) appeal_items: Option<(u64, usize)>,
    //地面餐食按物品布局维护下标，份数、归属、预订和过期状态在取餐时判断。
    pub(crate) meal_revision: Option<(u64, usize)>,
    pub(crate) meal_items: Vec<usize>,
    //有餐食却走不到时，按居民记录出发格、通行版本和下次检查时间。
    pub(crate) blocked_meals: super::FastIdMap<(glam::IVec3, u64, u64)>,
    pub(crate) meal_search_started: super::FastIdMap<u64>,
    pub(crate) appeal_furniture: Option<(u64, usize)>,
    //床位和座椅共用已安装且未搬迁的索引，占用情况在使用时核对。
    pub(crate) rest_revision: Option<(u64, usize)>,
    pub(crate) rest_fixtures: std::collections::HashMap<u32, usize>,
    //床椅的预约和实际占用共用一个反向索引，交接时替换使用者。
    pub(crate) occupied_fixtures: super::FastIdMap<usize>,
    pub(crate) beds: Vec<usize>,
    pub(crate) chairs: Vec<usize>,
    pub(crate) conversation_ids: super::EntityIndex,
    //采集点以稳定的实体编号登记，交换删除不会让同一桶中的其他采集点失效。
    pub harvest_nodes: SpatialLayer,
    pub wild_critters: SpatialLayer,
}
