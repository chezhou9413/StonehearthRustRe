use super::*;
use std::collections::HashSet;
use crate::{hydrology::get_mass, storage::ItemQuality};
use sh_assets::activities::Fishing;

//岸边设施记录入水点和计时，水域本身随挖掘、闸门及水位重新计算。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trap {
    pub installed: bool,
    pub water: IVec3,
    pub volume: u32,
    pub conflicts: u32,
    pub due: Option<u64>,
    pub capture: bool,
    pub lure: u8,
}

//预览只传递水面格和结算数据，深层连通格仍计入总水量。
pub struct TrapPreview {
    pub surface: Vec<(IVec3, bool)>,
    pub volume: u32,
    pub conflicts: u32,
    pub enough: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point { cell: IVec3 }

impl PlacedFurniture {
    //未布置的鱼笼不占用城镇名额。
    pub fn fish_trap(&self) -> Option<&Trap> {
        self.fishery().filter(|t| !t.installed)
    }

    //岸边工作台也是渔场，但拥有自己的摆放物和拆除流程。
    pub fn fishery(&self) -> Option<&Trap> {
        match self.activity.as_deref()? { Activity::Fishing(t) => Some(t), _ => None }
    }
}

//沿岸边垂直下探，遇到实体地形就停止。
fn surface(w: &GameWorld, mut p: IVec3) -> Option<IVec3> {
    while w.terrain.in_bounds(p.x, p.y, p.z) {
        if get_mass(w, p) != 0 { return Some(p); }
        if !w.terrain.get(p.x, p.y, p.z).is_air() { break; }
        p.y -= 1;
    }
    None
}

//水域仅包括同一连通体，隔岸的池塘不增加产量。
fn region(w: &GameWorld, root: IVec3, radius: i32) -> HashSet<IVec3> {
    let mut seen = HashSet::from([root]);
    let mut fringe = vec![root];
    while let Some(p) = fringe.pop() {
        for delta in [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z] {
            let q = p + delta;
            if (q.x - root.x).abs() <= radius && (q.z - root.z).abs() <= radius
                && w.terrain.in_bounds(q.x, q.y, q.z) && get_mass(w, q) != 0 && seen.insert(q) {
                fringe.push(q);
            }
        }
    }
    seen
}

impl GameWorld {
    //同城在职捕兽师的名额相加，外派和远征期间不再提供名额。
    pub fn fish_trap_slots(&self, owner: u8) -> (usize, usize) {
        let count = self.furniture.iter().filter(|f| f.owner == owner && f.fish_trap().is_some()).count();
        let limit = self.citizens.iter().filter(|c| c.owner == owner && c.working_for.is_none() && !self.on_expedition(c))
            .map(|c| usize::from(self.job_benefits(c).fish_traps)).sum();
        (count, limit)
    }

    //脚本只传入岸上选点，服务端选择相邻水面并验证归属、职业和名额。
    pub fn fish_trap_site(&self, owner: u8, actor: u32, key: &str, text: &str) -> Option<IVec3> {
        if text.len() > 160 { return None; }
        let [Point { cell }] = serde_json::from_str::<[Point; 1]>(text).ok()?;
        self.fish_trap_water(owner, actor, key, cell).map(|_| cell)
    }

    //预览和落点确认共用岸格、职业、领地和名额检查。
    pub fn fish_trap_water(&self, owner: u8, actor: u32, key: &str, p: IVec3) -> Option<IVec3> {
        let rule = self.resources.activities.fishing.get(key)?;
        let c = self.citizens.by_id(actor)?;
        if rule.bank_radius != 0 || c.owner != owner || c.working_for.is_some() || self.on_expedition(c)
            || c.is_incapacitated() || c.job_level < 1 || c.job.alias(&self.resources) != rule.job
            || !self.terrain.in_bounds(p.x, p.y, p.z) || !self.terrain.is_walkable(p.x, p.y, p.z)
            || !self.terrain.get(p.x, p.y, p.z).is_air() || self.territory_at(p.as_vec3() + glam::Vec3::splat(0.5)) != owner
            || self.furniture.iter().any(|f| f.cell == p) { return None; }
        let (used, max) = self.fish_trap_slots(owner);
        if used >= max { return None; }
        self.trap_water(p)
    }

    //按照正式结算的连通范围和分摊规则预估新笼的水量。
    pub fn fish_trap_preview(&self, owner: u8, actor: u32, key: &str, cell: IVec3) -> Option<TrapPreview> {
        let root = self.fish_trap_water(owner, actor, key, cell)?;
        let rule = &self.resources.activities.fishing[key];
        let area = region(self, root, rule.radius);
        let mut shared = HashSet::new();
        let mut conflicts = 0;
        for f in &self.furniture {
            let Some((water, other)) = self.fishery_water(f) else { continue };
            let extent = rule.radius + other.radius;
            if (water.x - root.x).abs() > extent || (water.z - root.z).abs() > extent { continue; }
            let nearby = region(self, water, other.radius);
            if area.is_disjoint(&nearby) { continue; }
            conflicts += 1;
            shared.extend(area.intersection(&nearby).copied());
        }
        let volume = area.len() as u32 / (1 + conflicts);
        let enough = area.len() as u32 > rule.volumes[0].saturating_mul(1 + conflicts);
        let surface = area.iter().filter(|&&p| !area.contains(&(p + IVec3::Y)))
            .map(|&p| (p, shared.contains(&p))).collect();
        Some(TrapPreview { surface, volume, conflicts, enough })
    }

    //避开已有笼体。同一水域可以沿岸布置多个鱼笼。
    fn trap_water(&self, cell: IVec3) -> Option<IVec3> {
        [IVec3::NEG_Z, IVec3::NEG_X, IVec3::Z, IVec3::X].into_iter()
            .filter_map(|d| surface(self, cell + d))
            .find(|&p| !self.furniture.iter().any(|f| f.fish_trap().is_some_and(|t| t.water == p)))
    }

    //在提交阶段再次检查同批命令是否已占用名额和位置。
    pub fn place_fish_trap(&mut self, owner: u8, actor: u32, key: String, text: &str) -> bool {
        let Some(cell) = self.fish_trap_site(owner, actor, &key, text) else { return false };
        let water = self.trap_water(cell).unwrap();
        let delta = water - cell;
        let yaw = (delta.x as f32).atan2(delta.z as f32);
        let mut f = PlacedFurniture::new(self.alloc_entity_id(), key, cell, yaw, true, false, None);
        f.owner = owner;
        f.activity = Some(Box::new(Activity::Fishing(Trap { installed: false, water, volume: 0, conflicts: 0, due: None, capture: false, lure: 0 })));
        self.furniture.push(f);
        self.spatial.layout.furniture += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.update_fish_traps();
        true
    }

    //水位变化按游戏内十分钟合并检查，普通工作帧不扫描水域。
    pub(crate) fn step_fish_traps(&mut self) {
        if !self.resources.activities.fishing.is_empty() && self.tick_count.is_multiple_of(TICKS_PER_HOUR / 6) {
            self.update_fish_traps();
        }
    }

    //寻找岸边可见的浅层水面，不让码头越过墙体或钓到地下水。
    fn bank_water(&self, p: IVec3, radius: u8) -> Option<IVec3> {
        let eye = p.as_vec3() + glam::Vec3::new(0.5, 1.5, 0.5);
        for r in 1..=i32::from(radius) {
            for x in -r..=r {
                let z = r - x.abs();
                for dz in [z, -z] {
                    let cell = p + IVec3::new(x, 0, dz);
                    for depth in 0..=3 {
                        let q = cell - IVec3::Y * depth;
                        if !self.terrain.in_bounds(q.x, q.y, q.z) { break; }
                        if get_mass(self, q) != 0 {
                            if self.terrain.has_line_of_sight(eye, q.as_vec3() + glam::Vec3::new(0.5, 1., 0.5)) {
                                return Some(q);
                            }
                            break;
                        }
                        if !self.terrain.get(q.x, q.y, q.z).is_air() { break; }
                    }
                    if z == 0 { break; }
                }
            }
        }
        None
    }

    //按设施类型查找当前仍与岸边相连的水面。
    fn fishery_water(&self, f: &PlacedFurniture) -> Option<(IVec3, &Fishing)> {
        if !f.built || f.should_restock { return None; }
        let rule = self.resources.activities.fishing.get(&f.uri)?;
        let water = if rule.bank_radius != 0 {
            self.bank_water(f.cell, rule.bank_radius)
        } else {
            f.fish_trap().and_then(|t| surface(self, t.water.with_y(f.cell.y)))
        }?;
        Some((water, rule))
    }

    //水域交叠时每座设施分摊自己范围内的有效水量。
    pub(super) fn update_fish_traps(&mut self) {
        let res = self.resources.clone();
        let mut dry = Vec::new();
        let mut regions = Vec::new();
        for (idx, f) in self.furniture.iter().enumerate() {
            if !f.built || f.should_restock { continue; }
            let Some(def) = res.activities.fishing.get(&f.uri) else { continue };
            let Some((water, _)) = self.fishery_water(f) else {
                if f.fishery().is_some() { dry.push(idx); }
                continue;
            };
            regions.push((idx, water, def, region(self, water, def.radius)));
        }
        for (idx, water, rule, area) in &regions {
            let overlaps = regions.iter().filter(|(_, p, other, a)| {
                let extent = rule.radius + other.radius;
                (p.x - water.x).abs() <= extent && (p.z - water.z).abs() <= extent && !area.is_disjoint(a)
            }).count() as u32;
            let volume = area.len() as u32 / overlaps;
            let mut t = self.furniture[*idx].fishery().cloned().unwrap_or(Trap {
                installed: true, water: *water, volume: 0, conflicts: 0, due: None, capture: false, lure: 0,
            });
            t.water = *water;
            t.volume = volume;
            t.conflicts = overlaps - 1;
            if t.due.is_none_or(|due| self.tick_count < due) {
                if area.len() as u32 <= rule.volumes[0].saturating_mul(overlaps) { t.due = None; }
                else if t.due.is_none() { t.due = Some(self.trap_deadline(rule)); }
            }
            if Some(&t) != self.furniture[*idx].fishery() {
                self.furniture[*idx].activity = Some(Box::new(Activity::Fishing(t)));
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
        }
        for idx in dry.into_iter().rev() {
            if self.furniture[idx].fish_trap().is_some() {
                self.remove_furniture_raw(idx);
            } else {
                self.furniture[idx].activity = None;
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
        }
    }

    //收笼和首次入水各掷一次等待时间。
    fn trap_deadline(&mut self, rule: &Fishing) -> u64 {
        let hours = f32::from(rule.hours[0]) + self.next_rand_f32() * f32::from(rule.hours[1]);
        self.tick_count + (hours * TICKS_PER_HOUR as f32).ceil() as u64
    }

    //鱼肉、附带掉落与活捕分别依赖当地季节和有效水量。
    pub(super) fn collect_fish(&mut self, i: usize, idx: usize, rule: &Fishing) {
        let f = &self.furniture[idx];
        let (owner, cell) = (f.owner, f.cell);
        let trap = f.fishery().unwrap();
        let volume = trap.volume;
        let lure = usize::from(trap.lure);
        let level = usize::from(self.citizens[i].job_level.saturating_sub(1));
        let mut xp = 0u32;
        let pools = if trap.capture { &rule.capture } else { &rule.harvest };
        let biome = &self.resources.biomes[self.biome.slot as usize].id;
        let tables = pools.get(biome).unwrap_or(&pools["*"]);
        let groups = tables.get(self.season.key()).unwrap_or(&tables["*"]);
        let mut out = Vec::new();
        let mut basket_draw = !trap.installed;
        for group in groups {
            let [lo, hi] = group.rolls.map(u32::from);
            let rolls = if lo == hi { lo } else { lo + self.next_rand_u32() % (hi - lo + 1) };
            let choices = group.entries.iter().filter(|e| volume >= e.minimum);
            for _ in 0..rolls {
                //限量渔获由房主按城镇和物品记录，同一轮的下一次抽取立即生效。
                let weight = |w: &GameWorld, entry: &sh_assets::activities::Catch| {
                    if entry.max_limit != 0 && w.mod_counters.get(&format!("sh_core:catch:{owner}:{}", entry.uri))
                        .is_some_and(|&n| n >= i64::from(entry.max_limit)) { return (0, 0); }
                    let [base, reward] = entry.levels.get(level).or_else(|| entry.levels.last()).copied().unwrap_or([entry.weight, 0]);
                    let factor = if rule.lures.is_empty() { 1 } else { entry.lure_weights.get(lure).copied().unwrap_or(10) };
                    (u32::from(base) * u32::from(factor), reward)
                };
                let total = choices.clone().map(|row| weight(self, row).0).sum::<u32>();
                if total == 0 { break; }
                if std::mem::take(&mut basket_draw) && let Some(item) = self.find_egg_basket(owner, cell, total) {
                    out.push((item, ItemQuality::Normal));
                    continue;
                }
                let mut pick = self.next_rand_u32() % total;
                for entry in choices.clone() {
                    let (tickets, reward) = weight(self, entry);
                    if pick < tickets {
                        xp = xp.saturating_add(u32::from(reward));
                        if entry.max_limit != 0 {
                            *self.mod_counters.entry(format!("sh_core:catch:{owner}:{}", entry.uri)).or_default() += 1;
                        }
                        if let Some(id) = entry.item {
                            out.extend(std::iter::repeat_n((id, ItemQuality::Normal), usize::from(entry.count)));
                        }
                        break;
                    }
                    pick -= tickets;
                }
            }
        }
        if !out.is_empty() { self.drop_gathered_items(owner, cell, out); }
        self.award_job_action(i, "successful_trap");
        if xp != 0 { self.award_experience(i, xp as f32, true); }
        let next = (volume > rule.volumes[0]).then(|| self.trap_deadline(rule));
        if let Some(Activity::Fishing(t)) = self.furniture[idx].activity.as_deref_mut() { t.due = next; }
    }
}
