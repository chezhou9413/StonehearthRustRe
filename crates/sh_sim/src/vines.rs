use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::landmarks::{Vine, VineFaces};
use crate::{GameWorld, HarvestKind, calendar::TICKS_PER_HOUR, world::is_grass_material};

const DIRS: [IVec3; 6] = [IVec3::NEG_X, IVec3::X, IVec3::NEG_Z, IVec3::Z, IVec3::NEG_Y, IVec3::Y];

//没有生长机会的成熟植株仍保留结束标记，避免读档后再次开始扩散。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct Spread {
    remaining: u8,
    due: u64,
}

impl GameWorld {
    //同一株可以绕过墙角，地面、侧面和顶面模型共用根种类。
    pub fn vine_group(&self, id: u32) -> std::collections::HashSet<u32> {
        let mut group = std::collections::HashSet::new();
        let Some(node) = self.harvest_node(id) else { return group };
        let HarvestKind::Flora { species, .. } = node.kind else { return group };
        let Some(catalog) = &self.resources.vanilla else { return group };
        let vines = &catalog.landmarks.vines;
        let Some(root) = vines.get(&species) else { return group };
        let mut pending = vec![node];
        group.insert(id);
        while let Some(current) = pending.pop() {
            for next in self.nearby_harvest_nodes(current.pos, 2.0) {
                if next.depleted || group.contains(&next.id) { continue; }
                let HarvestKind::Flora { species, .. } = next.kind else { continue };
                let d = (next.cell - current.cell).abs();
                if d.max_element() == 1 && d.element_sum() <= 2
                    && vines.get(&species).is_some_and(|v| v.ground == root.ground) {
                    group.insert(next.id);
                    pending.push(next);
                }
            }
        }
        group
    }

    //每轮按尚余次数选等待区间，野生植株和玩家栽种的植株起点不同。
    fn spread_timer(&mut self, def: &Vine, remaining: u8, rate: f32) -> Spread {
        if remaining == 0 { return Spread { remaining, due: 0 }; }
        let [_, base, extra] = *def.periods.iter().rev().find(|p| p[0] >= u16::from(remaining)).unwrap();
        let hours = f32::from(base) + f32::from(extra) * self.next_rand_f32();
        let duration = (hours * TICKS_PER_HOUR as f32 / rate).ceil() as u64;
        Spread { remaining, due: self.tick_count.saturating_add(duration) }
    }

    //从有权重的方向中无放回抽取，单个障碍不会阻止尝试另一面。
    fn spread_direction(&mut self, weights: &mut [u16; 6]) -> Option<usize> {
        let total: u32 = weights.iter().map(|&n| u32::from(n)).sum();
        if total == 0 { return None; }
        let mut roll = self.next_rand_u32() % total;
        for (i, n) in weights.iter_mut().enumerate() {
            if roll < u32::from(*n) { *n = 0; return Some(i); }
            roll -= u32::from(*n);
        }
        None
    }

    //落点要避开农田、货物、其他植株和已认领的建筑用地。
    fn vine_open(&self, at: IVec3) -> bool {
        self.terrain.in_bounds(at.x, at.y, at.z) && self.terrain.get(at.x, at.y, at.z).is_air()
            && !self.terrain.is_blocked(at.x, at.y, at.z) && !self.terrain.is_ladder(at.x, at.y, at.z)
            && !self.is_plot_blocked_by_obstacle(at) && !self.farm_lookup.contains_key(&at)
            && !self.stockpile_lookup.contains_key(&at)
    }

    //地被植物沿草地移动，断崖落差超过允许值时改试另一方向。
    fn vine_walk(&mut self, at: IVec3, def: &Vine, [min, max, drop]: [u8; 3]) -> Option<IVec3> {
        let mut cell = at;
        let mut previous = None;
        let distance = u32::from(min) + self.next_rand_u32() % (u32::from(max - min) + 1);
        for n in 0..distance {
            let mut weights = def.directions;
            if let Some(index) = previous { weights[index] = 0; }
            let mut next = None;
            while let Some(k) = self.spread_direction(&mut weights) {
                let mut p = cell + DIRS[k];
                for _ in 0..=drop {
                    if !self.vine_open(p) { break; }
                    let ground = self.terrain.get(p.x, p.y - 1, p.z);
                    if ground.is_solid() {
                        if !def.grass || is_grass_material(ground) { next = Some((p, k)); }
                        break;
                    }
                    p.y -= 1;
                }
                if next.is_some() { break; }
            }
            let Some((p, direction)) = next else { return (n >= min.into()).then_some(cell); };
            previous = Some(direction ^ 1);
            cell = p;
        }
        Some(cell)
    }

    //藤蔓沿共享墙面或绕外角延伸，悬垂枝只允许向下生长。
    fn vine_wall(&mut self, at: IVec3, def: &Vine, faces: VineFaces) -> Option<(IVec3, u16, f32)> {
        let mut weights = def.directions;
        while let Some(k) = self.spread_direction(&mut weights) {
            let p = at + DIRS[k];
            if !self.vine_open(p) { continue; }
            let solid = |q: IVec3| self.terrain.in_bounds(q.x, q.y, q.z)
                && (self.terrain.get(q.x, q.y, q.z).is_solid()
                    || def.structures && self.terrain.is_solid_support(q.x, q.y, q.z));
            let facing = |v: IVec3| (v.x as f32).atan2(v.z as f32);
            if let Some(side) = faces.side {
                for &d in &DIRS[..4] {
                    if !solid(at + d) || d.dot(DIRS[k]) != 0 { continue; }
                    if solid(p + d) { return Some((p, side, facing(d))); }
                    if k < 4 && self.vine_open(p + d) { return Some((p + d, side, facing(-DIRS[k]))); }
                }
            }
            if k == 4 && def.hanging {
                return Some((p, faces.top.unwrap_or(faces.ground), 0.0));
            }
        }
        None
    }

    //只在整点遍历成熟植被，子株下一轮才会参与扩散。
    pub(crate) fn step_vines(&mut self, rate: f32) {
        if self.resources.activities.vines.is_empty() || !self.tick_count.is_multiple_of(TICKS_PER_HOUR) || rate <= 0.0 { return; }
        let res = self.resources.clone();
        let catalog = &res.vanilla.as_ref().unwrap().landmarks;
        for idx in 0..self.harvest_nodes.len() {
            let node = &self.harvest_nodes[idx];
            let HarvestKind::Flora { species, .. } = node.kind else { continue };
            let Some(&faces) = catalog.vines.get(&species) else { continue };
            if node.depleted || node.uproot || node.clear_permanently || node.reserved_by.is_some() { continue; }
            let rule = &res.activities.vines[&catalog.flora[species as usize].node.uri];
            let (cell, owner, quality) = (node.cell, node.planted_by, node.quality);
            let Some(timer) = node.spread else {
                let count = if owner.is_some() { rule.planted } else { rule.wild };
                self.harvest_nodes[idx].spread = Some(self.spread_timer(rule, count, rate));
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                continue;
            };
            if timer.remaining == 0 || timer.due > self.tick_count { continue; }
            let target = if let Some(walk) = rule.walk {
                self.vine_walk(cell, rule, walk).map(|p| (p, faces.ground, (self.next_rand_u32() % 4) as f32 * std::f32::consts::FRAC_PI_2))
            } else { self.vine_wall(cell, rule, faces) };
            let left = timer.remaining - 1;
            if let Some((at, species, yaw)) = target {
                let plant = &catalog.flora[species as usize];
                let kind = HarvestKind::flora(species, plant, yaw);
                if self.harvest_footprint_free(kind, at) {
                    self.insert_harvest_node(kind, at, yaw, plant.scale);
                    let next = self.spread_timer(rule, left, rate);
                    let child = self.harvest_nodes.last_mut().unwrap();
                    child.planted_by = owner;
                    child.quality = quality;
                    child.spread = Some(next);
                }
            }
            self.harvest_nodes[idx].spread = Some(self.spread_timer(rule, if target.is_some() { left } else { 0 }, rate));
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
