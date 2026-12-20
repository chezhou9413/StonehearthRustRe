use sh_assets::i18n::ExpectText as _;
use std::collections::BTreeMap;
use std::sync::Arc;
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use crate::GameWorld;

const MAX_POINTS: u32 = 700;

//城外选点只关心水平投影，楼层、地下室和屋顶共用同一块领地。
fn xz(cell: IVec3) -> IVec2 {
    IVec2::new(cell.x, cell.z)
}

//按方形外扩距离计算到最近边界的间隔。
fn distance(point: IVec2, (lo, hi): (IVec2, IVec2)) -> i32 {
    (point - point.clamp(lo, hi)).abs().max_element()
}

//半开矩形按累计面积排列，抽到同一格的概率不随附近建筑数量变化。
#[derive(Debug)]
struct Strip {
    start: IVec2,
    width: i32,
    end: u32,
}

//每次遇到地块的上下边缘才更新覆盖次数。第一层是本城的远界，第二层是所有城镇的禁入区。
fn perimeter(plots: &[(u8, (IVec2, IVec2))], owner: u8, near: i32, far: i32, lo: IVec2, hi: IVec2) -> Vec<Strip> {
    let mut edges = Vec::with_capacity(plots.len() * 4);
    for &(town, (a, b)) in plots {
        for (layer, reach) in [far, near].into_iter().enumerate() {
            if layer == 0 && town != owner { continue; }
            let left = (a - IVec2::splat(reach)).max(lo);
            let right = (b + IVec2::splat(reach + 1)).min(hi);
            if left.cmpge(right).any() { continue; }
            edges.push((left.y, left.x, right.x, layer, 1));
            edges.push((right.y, left.x, right.x, layer, -1));
        }
    }
    edges.sort_unstable_by_key(|e| e.0);
    let mut active = BTreeMap::<i32, [i32; 2]>::new();
    let mut strips = Vec::new();
    let mut end = 0;
    let mut edges = edges.into_iter().peekable();
    while let Some((z, left, right, layer, delta)) = edges.next() {
        for (x, value) in [(left, delta), (right, -delta)] {
            let counts = active.entry(x).or_default();
            counts[layer] += value;
            if *counts == [0, 0] { active.remove(&x); }
        }
        let Some(&(next, ..)) = edges.peek() else { break };
        if next == z { continue; }
        let (mut outer, mut inner, mut start) = (0, 0, 0);
        for (&x, &[a, b]) in &active {
            let before = outer > 0 && inner == 0;
            outer += a;
            inner += b;
            let after = outer > 0 && inner == 0;
            if before && !after {
                end += ((x - start) * (next - z)) as u32;
                strips.push(Strip { start: IVec2::new(start, z), width: x - start, end });
            } else if !before && after { start = x; }
        }
    }
    strips
}

//等待中的袭击保存剩余次数和可见备选位置。矩形可按当前领地重建，不写入存档或联机快照。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct OutskirtsSearch {
    remaining: u32,
    visible: Option<(i32, IVec2)>,
    #[serde(skip)]
    strips: Arc<[Strip]>,
}

impl OutskirtsSearch {
    //城外事件沿用七百次上限。
    pub(crate) fn new() -> Self {
        Self { remaining: MAX_POINTS, visible: None, strips: Arc::default() }
    }

    //上一轮未找到位置时，仅保留仍有候选次数的波次。
    pub(crate) fn pending(&self) -> bool { self.remaining > 0 }

    //来自不同城镇的袭击共用本步的四次检查。
    pub(crate) fn entrance(&mut self, world: &mut GameWorld, owner: u8, range: [i32; 2], spread: i32) -> Option<IVec3> {
        self.sample(world, owner, range, spread, 4, |world, cell, _| crate::traveler::departure::flat_ground(world, cell))
    }
}

impl GameWorld {
    //开工后才计入城镇，按图纸投影收集地块，避免每次选址扫描建筑体素。
    fn settlement_plots(&self) -> Vec<(u8, (IVec2, IVec2))> {
        let mut plots = Vec::new();
        for town in self.players.iter().filter(|t| t.is_camp_placed) {
            let p = xz(Vec3::from_array(town.camp_center).floor().as_ivec3());
            plots.push((town.player_id, (p, p)));
        }
        for b in &self.buildings {
            if b.phase == crate::ConstructionPhase::Designing { continue; }
            plots.extend(b.territory.iter().map(|&rect| (b.owner, rect)));
        }
        plots.extend(self.farm_zones.iter().map(|f| (f.owner, (f.origin_xz, f.origin_xz + f.size_xz - IVec2::ONE))));
        plots.extend(self.pasture_zones.iter().map(|p| (p.owner, (IVec2::from(p.min_xz), IVec2::from(p.max_xz)))));
        plots.extend(self.furniture.iter().filter(|f| f.built).filter_map(|f| {
            let (lo, hi) = f.territory_bounds(&self.resources)?;
            Some((f.owner, (xz(lo), xz(hi))))
        }));
        let mut stores = std::collections::HashMap::new();
        for slot in &self.stockpile_slots {
            let p = xz(slot.cell);
            let (lo, hi) = stores.entry(slot.zone_id).or_insert((p, p));
            *lo = (*lo).min(p);
            *hi = (*hi).max(p);
        }
        for zone in &self.stockpile_zones {
            if let Some(&bounds) = stores.get(&zone.id) { plots.push((zone.owner, bounds)); }
        }
        plots
    }

    //对话需要当场决定剧情分支，按面积分层检查，避免重复抽到同一块地面。
    pub(crate) fn outside_town(&mut self, owner: u8, range: [i32; 2], spread: i32,
        accepts: impl Fn(&Self, IVec3, u32) -> bool) -> Option<IVec3> {
        OutskirtsSearch::new().sample(self, owner, range, spread, MAX_POINTS, accepts)
    }
}

impl OutskirtsSearch {
    //所有候选都必须与营地相连。分步搜索期间居民和建筑可能移动，真正入场前复查安全距离。
    fn sample(&mut self, world: &mut GameWorld, owner: u8, [near, far]: [i32; 2], spread: i32, steps: u32,
        accepts: impl Fn(&GameWorld, IVec3, u32) -> bool) -> Option<IVec3> {
        let _timing = sh_assets::profile::system("sim.encounter_ground.team_site_outside_city");
        let data = world.resources.vanilla.as_ref().expect_text("sim.encounter_ground.need_distance_attack_site");
        let clearance = spread + data.tribute.orders.sight_radius.ceil() as i32;
        let near = near.max(clearance);
        let first = self.strips.is_empty() && self.visible.is_none();
        if self.strips.is_empty() {
            let lo = IVec2::splat(spread);
            let hi = IVec2::new(world.terrain.size_x(), world.terrain.size_z()) - lo;
            if lo.cmplt(hi).all() && far > near {
                self.strips = perimeter(&world.settlement_plots(), owner, near, far, lo, hi).into();
            }
            self.remaining = self.remaining.min(self.strips.last().map_or(0, |s| s.end));
        }
        let total = self.strips.last()?.end;
        world.topology.ensure_fresh(&mut world.terrain);
        let Some((_, _, region)) = world.arrival_ground(owner) else {
            self.remaining = 0;
            return None;
        };
        let observers: Vec<_> = world.citizens.iter().filter(|c| !world.on_expedition(c))
            .map(|c| xz(c.cell_pos())).collect();
        let nearest = |point: IVec2| observers.iter().map(|&p| (p - point).abs().max_element()).min().unwrap_or(i32::MAX);
        if let Some((_, p)) = self.visible {
            let d = nearest(p);
            self.visible = (d > clearance).then_some((d, p));
        }
        let mut plots = None;
        let mut allowed = |world: &GameWorld, point: IVec2| {
            if first { return true; }
            let mut close = false;
            for &(town, plot) in plots.get_or_insert_with(|| world.settlement_plots()).iter() {
                let d = distance(point, plot);
                if d <= near { return false; }
                close |= town == owner && d <= far;
            }
            close
        };
        let ground = |world: &GameWorld, p: IVec2| {
            let (pos, area) = world.encounter_ground(p.x, p.y)?;
            let cell = Vec3::from_array(pos).floor().as_ivec3();
            (area == region && !world.is_plot_blocked_by_obstacle(cell)).then_some(cell)
        };
        //末轮已有可见候选时，为复查留一个名额。
        let checks = steps - u32::from(self.remaining == steps && self.visible.is_some());
        let mut current = None;
        let strata = self.remaining;
        let mut order = if steps == MAX_POINTS { (0..strata).collect::<Vec<_>>() } else { Vec::new() };
        for _ in 0..checks.min(self.remaining) {
            self.remaining -= 1;
            let roll = if order.is_empty() {
                world.loot_count([0, total - 1])
            } else {
                let band = order.swap_remove(world.loot_count([0, self.remaining]) as usize);
                let edge = |i| (u64::from(total) * u64::from(i) / u64::from(strata)) as u32;
                world.loot_count([edge(band), edge(band + 1) - 1])
            };
            let i = self.strips.partition_point(|s| s.end <= roll);
            let strip = &self.strips[i];
            let n = (roll - if i == 0 { 0 } else { self.strips[i - 1].end }) as i32;
            let p = strip.start + IVec2::new(n % strip.width, n / strip.width);
            let Some(cell) = ground(world, p) else { continue; };
            let seen = world.formation_in_sight(p, spread);
            //迷雾下先排除悬崖、积水和无效占地，合格后才检查附近居民。
            if !seen {
                if accepts(world, cell, region) && nearest(p) > clearance && allowed(world, p) { return Some(cell); }
                continue;
            }
            let observer = nearest(p);
            if observer <= clearance || self.visible.is_some_and(|(d, _)| observer <= d) { continue; }
            if !accepts(world, cell, region) || !allowed(world, p) { continue; }
            self.visible = Some((observer, p));
            current = Some(cell);
        }
        if self.pending() { return None; }
        //短程任务可能全在视野内，选距居民最远且仍然安全的一处。
        let (_, p) = self.visible.take()?;
        if current.is_some() { return current; }
        let cell = ground(world, p)?;
        (nearest(p) > clearance && allowed(world, p) && accepts(world, cell, region)).then_some(cell)
    }
}
