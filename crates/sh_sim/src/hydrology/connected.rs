use std::collections::{BTreeMap, VecDeque};
use glam::{IVec2, IVec3};
use super::{GameWorld, HORIZ, MAX_WATER_MASS, blocked, enqueue_neighbors, enqueue_water, get_mass, set_mass};

//每个 16³ 区块用 512 字节记录访问状态，跨水文步保留队列和位图。
#[derive(Default)]
pub(super) struct Visited {
    pages: BTreeMap<[i32; 3], usize>,
    bits: Vec<Box<[u64; 64]>>,
}

impl Visited {
    //每行四个连续的十六格，一次取出一个字。
    fn address(p: IVec3) -> ([i32; 3], usize, u64) {
        let i = (p.x & 15) | ((p.z & 15) << 4) | ((p.y & 15) << 8);
        ([p.x >> 4, p.y >> 4, p.z >> 4], (i >> 6) as usize, 1 << (i & 63))
    }

    //查询不分配未访问的区块。
    pub fn contains(&self, p: IVec3) -> bool {
        let (key, word, mask) = Self::address(p);
        self.pages.get(&key).is_some_and(|&i| self.bits[i][word] & mask != 0)
    }

    //只在第一次进入区块时清空其位图。
    pub fn insert(&mut self, p: IVec3) -> bool {
        let (key, word, mask) = Self::address(p);
        let next = self.pages.len();
        let i = *self.pages.entry(key).or_insert_with(|| {
            if next == self.bits.len() { self.bits.push(Box::new([0; 64])); }
            else { self.bits[next].fill(0); }
            next
        });
        let slot = &mut self.bits[i][word];
        let fresh = *slot & mask == 0;
        *slot |= mask;
        fresh
    }

    //保留已分配的位图供下次搜索复用。
    pub fn clear(&mut self) { self.pages.clear(); }
}

//同一根连续水柱的最高含水格，不能跨越中途的空气层和顶板。
pub(super) fn top(world: &GameWorld, mut p: IVec3) -> IVec3 {
    while get_mass(world, p + IVec3::Y) > 0 { p += IVec3::Y; }
    p
}

//以十六分之一格比较水头。同一高度按坐标确定交换顺序。
fn head(world: &GameWorld, p: IVec3) -> i32 {
    p.y * i32::from(MAX_WATER_MASS) + i32::from(get_mass(world, p))
}

//只保存本轮能交换的最高、最低两组接口，避免大水池全量排序。
const PORTS: usize = 32;
const PRESSURE_LIMIT: usize = 256;

//只保留上一次在单个水文步内完成的连通搜索，跨步中的地形变化不会污染复用结果。
struct Channel {
    base: IVec3,
    lo: IVec2,
    hi: IVec2,
    revision: u64,
    cost: usize,
}

//记录暗渠两端的水位和还没搜索完的水柱。
#[derive(Default)]
pub(super) struct Survey {
    seen: Visited,
    open_surface: bool,
    channel: Option<Channel>,
    caps: Vec<IVec3>,
    queue: VecDeque<IVec3>,
    ascent: Option<IVec3>,
    descent: Option<IVec3>,
    high: Vec<(i32, IVec3)>,
    low: Vec<(i32, IVec3)>,
    pub root: Option<IVec3>,
}

impl Survey {
    //水路不变时也要读取最新水位，保留原来的同高接口顺序。
    fn surface(&mut self, world: &GameWorld, cap: IVec3) -> bool {
        let h = head(world, cap);
        Self::keep(&mut self.high, -h, cap);
        let covered = blocked(world, cap + IVec3::Y);
        if !covered || get_mass(world, cap) < MAX_WATER_MASS {
            Self::keep(&mut self.low, h, cap);
        }
        covered
    }

    //接口列表始终按水位排序，超出本轮交换量的部分留给后续水文步。
    fn keep(list: &mut Vec<(i32, IVec3)>, key: i32, p: IVec3) {
        let i = list.partition_point(|&(h, _)| h <= key);
        if i < PORTS {
            list.insert(i, (key, p));
            list.truncate(PORTS);
        }
    }

    //水格增删、深浅分类变化和施工都会更新局部导航版本。复用时仍计入相同的水文额度。
    pub fn scan(&mut self, world: &GameWorld, base: IVec3, budget: &mut usize) -> bool {
        let fresh = self.root.is_none();
        let before = *budget;
        if fresh {
            if let Some(c) = &self.channel && c.base == base && c.cost <= before
                && world.terrain.nav_area_revision(c.lo, c.hi) == c.revision {
                *budget -= c.cost;
                sh_assets::profile::count("sim.hydrology.hydraulic_restoration_grids", c.cost);
                for i in 0..self.caps.len() { self.surface(world, self.caps[i]); }
                return true;
            }
            self.channel = None;
            self.seen.clear();
            self.caps.clear();
            self.root = Some(base);
            self.queue.push_back(base);
        }
        if !self.advance(world, budget, fresh) { return false; }
        if fresh && before - *budget > self.caps.len() && !self.caps.is_empty() {
            //访问位图以 16 格分页。外扩一格，连通区相邻新开的入口也能使缓存失效。
            let mut lo = IVec2::MAX;
            let mut hi = IVec2::MIN;
            for &[x, _, z] in self.seen.pages.keys() {
                let p = IVec2::new(x, z) * 16;
                lo = lo.min(p - IVec2::ONE);
                hi = hi.max(p + IVec2::splat(16));
            }
            self.channel = Some(Channel {
                base, lo, hi, revision: world.terrain.nav_area_revision(lo, hi), cost: before - *budget,
            });
        }
        true
    }

    //按格推进竖井和暗渠，开放水面只参与交换，有顶水柱才向下探查侧面通道。
    fn advance(&mut self, world: &GameWorld, budget: &mut usize, fresh: bool) -> bool {
        while *budget > 0 {
            if let Some(p) = self.descent.take() {
                *budget -= 1;
                self.seen.insert(p);
                for d in HORIZ {
                    let q = p + d;
                    if !self.seen.contains(q) && get_mass(world, q) != 0 { self.queue.push_back(q); }
                }
                let below = p - IVec3::Y;
                if get_mass(world, below) > 0 { self.descent = Some(below); }
                continue;
            }
            let Some(p) = self.ascent.take().or_else(|| self.queue.pop_front()) else { return true; };
            *budget -= 1;
            if get_mass(world, p) == 0 || !self.seen.insert(p) { continue; }
            let above = p + IVec3::Y;
            if get_mass(world, above) > 0 { self.ascent = Some(above); }
            else {
                if fresh { self.caps.push(p); }
                if self.surface(world, p) { self.descent = Some(p); }
            }
        }
        self.ascent.is_none() && self.descent.is_none() && self.queue.is_empty()
    }

    //沿低水面的同层水格找补给，跨步保留队列。只穿过有水的截面，不越过干堤。
    fn scan_surface(&mut self, world: &GameWorld, base: IVec3, budget: &mut usize) -> bool {
        if self.root.is_none() {
            self.channel = None;
            self.seen.clear();
            self.open_surface = true;
            self.root = Some(base);
            self.seen.insert(base);
            self.queue.push_back(base);
        }
        while *budget > 0 {
            let Some(p) = self.queue.pop_front() else { return true };
            *budget -= 1;
            if get_mass(world, p) == 0 { continue; }
            self.surface(world, top(world, p));
            for d in HORIZ {
                let q = p + d;
                if !self.seen.contains(q) && get_mass(world, q) > 0 && self.seen.insert(q) {
                    self.queue.push_back(q);
                }
            }
            //已有足够的高水柱补给本轮最低点，先交换再从变化处继续。
            if self.high.len() == PORTS && !self.low.is_empty()
                && -self.high[PORTS - 1].0 - self.low[0].0 >= 2 { return true; }
        }
        self.queue.is_empty()
    }

    //水柱断开时不能沿旧通路抽水或传压。
    pub fn disconnect(&mut self, p: IVec3) {
        if self.root.is_some() && (self.seen.contains(p) || self.root == Some(p)
            || self.descent == Some(p) || self.ascent == Some(p)) { self.clear(); }
    }

    //清空本轮的水头。完成的连通区保留位图供相同入口复用。
    pub fn clear(&mut self) {
        self.root = None;
        self.open_surface = false;
        self.queue.clear();
        self.ascent = None;
        self.descent = None;
        self.high.clear();
        self.low.clear();
        if self.channel.is_none() { self.seen.clear(); }
    }

    //开放水面从相邻水柱一起抽水，先抽高处，同一高度轮流抽。
    pub fn drain(&mut self, world: &mut GameWorld, mut amount: u32) {
        let mut columns = [(IVec3::ZERO, 0u8); PORTS];
        let mut len = 0;
        for &(_, p) in &self.high {
            let p = top(world, p);
            //搜索期间两段水柱可能接通，同一水面只能扣一次。
            if columns[..len].iter().any(|&(q, _)| q == p) { continue; }
            columns[len] = (p, get_mass(world, p));
            len += 1;
        }
        if len == 1 {
            let p = columns[0].0;
            for d in HORIZ {
                if get_mass(world, p + d) > 0 {
                    let q = top(world, p + d);
                    columns[len] = (q, get_mass(world, q));
                    len += 1;
                }
            }
        }
        while amount > 0 {
            let Some(high) = columns[..len].iter().filter(|(_, m)| *m > 0)
                .map(|(p, m)| p.y * i32::from(MAX_WATER_MASS) + i32::from(*m)).max() else { break; };
            for (p, m) in columns[..len].iter_mut().rev() {
                if *m == 0 || p.y * i32::from(MAX_WATER_MASS) + i32::from(*m) != high { continue; }
                *m -= 1;
                amount -= 1;
                if *m == 0 {
                    let old = get_mass(world, *p);
                    set_mass(world, *p, old, 0);
                    enqueue_neighbors(world, *p);
                    *p -= IVec3::Y;
                    *m = get_mass(world, *p);
                }
                if amount == 0 { break; }
            }
        }
        for &(p, mass) in &columns[..len] {
            let old = get_mass(world, p);
            if mass != old {
                set_mass(world, p, old, mass);
                enqueue_water(world, p);
                enqueue_neighbors(world, p);
            }
        }
    }

    //提交前复核实际水头，只在两端仍连通且有压差时等量转移。
    fn transfer(&self, world: &mut GameWorld, root: IVec3) {
        let mut sources = self.high.iter();
        let mut moved = false;
        for &(low, p) in &self.low {
            let p = top(world, p);
            let surface = get_mass(world, p);
            let target = if surface == MAX_WATER_MASS { p + IVec3::Y } else { p };
            if surface == 0 || blocked(world, target) { continue; }
            let Some(&(high, source)) = sources.next() else { break; };
            if -high - low < 2 { break; }
            let source = top(world, source);
            if source == target { continue; }
            let from = get_mass(world, source);
            let to = if target == p { surface } else { 0 };
            let diff = (source.y - p.y) * i32::from(MAX_WATER_MASS) + i32::from(from) - i32::from(surface);
            let flow = world.resources.hydrology().pressure_flow(diff).min(from).min(MAX_WATER_MASS - to);
            if flow == 0 { continue; }
            set_mass(world, source, from, from - flow);
            set_mass(world, target, to, to + flow);
            enqueue_water(world, source);
            enqueue_water(world, target);
            enqueue_neighbors(world, source);
            enqueue_neighbors(world, target);
            moved = true;
        }
        if moved { enqueue_water(world, root); }
    }
}

//全图压力搜索共享预算。未完成的入口也留在普通水队列中，读档后仍能继续。
pub(super) fn equalize(world: &mut GameWorld, channels: &[IVec3]) {
    if channels.is_empty() && world.water_work.pressure.root.is_none() { return; }
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::equalize"));
    let mut scan = std::mem::take(&mut world.water_work.pressure);
    let mut budget = PRESSURE_LIMIT;
    let mut skip = [false; super::WATER_STEP_BUDGET];
    let pending = scan.root.map(|p| (None, p));
    let fresh = channels.iter().enumerate().map(|(i, &p)| (Some(i), p));
    for (i, cell) in pending.into_iter().chain(fresh) {
        if i.is_some_and(|idx| skip[idx]) { continue; }
        let open = !blocked(world, cell + IVec3::Y);
        if get_mass(world, cell) == 0 || (open && get_mass(world, cell + IVec3::Y) > 0) {
            if scan.root == Some(cell) { scan.clear(); }
            continue;
        }
        if scan.root == Some(cell) && scan.open_surface != open { scan.clear(); }
        if scan.root.is_some_and(|root| root != cell) || budget == 0 {
            if scan.root.is_none() || !scan.seen.contains(cell) { enqueue_water(world, cell); }
            continue;
        }
        let done = if open { scan.scan_surface(world, cell, &mut budget) }
            else { scan.scan(world, cell, &mut budget) };
        if !done {
            enqueue_water(world, cell);
            continue;
        }
        scan.transfer(world, cell);
        let next = i.map_or(0, |idx| idx + 1);
        for (flag, &q) in skip[next..].iter_mut().zip(&channels[next..]) {
            if !*flag { *flag = scan.seen.contains(q); }
        }
        scan.clear();
    }
    sh_assets::profile::count("sim.hydrology.number_water_pressure_search_cells", PRESSURE_LIMIT - budget);
    world.water_work.pressure = scan;
}
