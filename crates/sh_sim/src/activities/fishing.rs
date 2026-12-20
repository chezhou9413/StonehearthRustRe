use super::*;
use std::collections::HashSet;
use crate::{hydrology::get_mass, storage::ItemQuality};
use sh_assets::activities::Fishing;

//岸边设施记录入水点和计时，水域本身随挖掘、闸门及水位重新计算。
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Trap {
    pub water: IVec3,
    pub volume: u32,
    pub conflicts: u32,
    pub due: Option<u64>,
    pub capture: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Point { cell: IVec3 }

impl PlacedFurniture {
    //未布置的鱼笼不占用城镇名额。
    pub fn fish_trap(&self) -> Option<&Trap> {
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
        let rule = self.resources.activities.fishing.get(key)?;
        if text.len() > 160 || !self.citizens.iter().any(|c| c.id == actor && c.owner == owner && c.working_for.is_none()
            && !self.on_expedition(c) && !c.is_incapacitated() && c.job_level >= 1 && c.job.alias(&self.resources) == rule.job) {
            return None;
        }
        let [Point { cell: p }] = serde_json::from_str::<[Point; 1]>(text).ok()?;
        if !self.terrain.in_bounds(p.x, p.y, p.z) || !self.terrain.is_walkable(p.x, p.y, p.z)
            || !self.terrain.get(p.x, p.y, p.z).is_air() || self.territory_at(p.as_vec3() + glam::Vec3::splat(0.5)) != owner
            || self.furniture.iter().any(|f| f.cell == p) { return None; }
        let (used, max) = self.fish_trap_slots(owner);
        (used < max && self.trap_water(p).is_some()).then_some(p)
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
        f.activity = Some(Box::new(Activity::Fishing(Trap { water, volume: 0, conflicts: 0, due: None, capture: false })));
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

    //先固定所有鱼笼的有效水域，再统一分摊交叠范围，避免遍历顺序影响产量。
    pub(super) fn update_fish_traps(&mut self) {
        let res = self.resources.clone();
        let mut dry = Vec::new();
        let mut regions = Vec::new();
        for (idx, f) in self.furniture.iter().enumerate() {
            let Some(t) = f.fish_trap() else { continue };
            let Some(water) = surface(self, t.water.with_y(f.cell.y)) else { dry.push(idx); continue };
            let def = &res.activities.fishing[&f.uri];
            regions.push((idx, water, def, region(self, water, def.radius)));
        }
        for (idx, water, rule, area) in &regions {
            let overlaps = regions.iter().filter(|(_, p, other, a)| {
                let extent = rule.radius + other.radius;
                (p.x - water.x).abs() <= extent && (p.z - water.z).abs() <= extent && !area.is_disjoint(a)
            }).count() as u32;
            let volume = area.len() as u32 / overlaps;
            let mut t = self.furniture[*idx].fish_trap().unwrap().clone();
            t.water = *water;
            t.volume = volume;
            t.conflicts = overlaps - 1;
            if t.due.is_none_or(|due| self.tick_count < due) {
                if area.len() as u32 <= rule.volumes[0].saturating_mul(overlaps) { t.due = None; }
                else if t.due.is_none() { t.due = Some(self.trap_deadline(rule)); }
            }
            if Some(&t) != self.furniture[*idx].fish_trap() {
                self.furniture[*idx].activity = Some(Box::new(Activity::Fishing(t)));
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
        }
        for idx in dry.into_iter().rev() { self.remove_furniture_raw(idx); }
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
        let trap = f.fish_trap().unwrap();
        let volume = trap.volume;
        let pools = if trap.capture { &rule.capture } else { &rule.harvest };
        let biome = &self.resources.biomes[self.biome.slot as usize].id;
        let tables = pools.get(biome).unwrap_or(&pools["*"]);
        let groups = tables.get(self.season.key()).unwrap_or(&tables["*"]);
        let mut out = Vec::new();
        let mut basket_draw = true;
        for group in groups {
            let [lo, hi] = group.rolls.map(u32::from);
            let rolls = if lo == hi { lo } else { lo + self.next_rand_u32() % (hi - lo + 1) };
            let choices = group.entries.iter().filter(|e| volume >= e.minimum);
            let total = choices.clone().map(|e| u32::from(e.weight)).sum::<u32>();
            if total == 0 { continue; }
            for _ in 0..rolls {
                if std::mem::take(&mut basket_draw) && let Some(item) = self.find_egg_basket(owner, cell, total) {
                    out.push((item, ItemQuality::Normal));
                    continue;
                }
                let mut pick = self.next_rand_u32() % total;
                for entry in choices.clone() {
                    if pick < u32::from(entry.weight) {
                        if let Some(id) = entry.item {
                            out.extend(std::iter::repeat_n((id, ItemQuality::Normal), usize::from(entry.count)));
                        }
                        break;
                    }
                    pick -= u32::from(entry.weight);
                }
            }
        }
        if !out.is_empty() { self.drop_gathered_items(owner, cell, out); }
        self.award_job_action(i, "successful_trap");
        let next = (volume > rule.volumes[0]).then(|| self.trap_deadline(rule));
        if let Some(Activity::Fishing(t)) = self.furniture[idx].activity.as_deref_mut() { t.due = next; }
    }
}
