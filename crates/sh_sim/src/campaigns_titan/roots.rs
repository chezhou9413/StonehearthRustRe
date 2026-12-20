use sh_assets::i18n as lang;
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use crate::{CampKind, GameWorld, HarvestKind, VoxelMaterial};
use super::HOUR;

//邪根拥有独立的生命和蔓延时间，采集和战斗共用同一个节点。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Root {
    pub id: u32,
    pub hp: f32,
    initial: u32,
    next: f32,
    spread: f32,
}

impl GameWorld {
    //定位只切到仍存在的地下目标，过期的通知保留原有地图坐标。
    pub fn titan_root_at(&self, pos: Vec3) -> Option<&crate::HarvestNode> {
        self.campaigns.titan.roots.iter().filter_map(|r| self.harvest_node(r.id)).find(|n| n.pos == pos)
    }

    //优先标记最近的邪根，全部清除后改为定位尚未熄灭的传送营火。
    pub fn titan_nearest_objective(&self, owner: u8) -> Option<(&'static str, Vec3)> {
        let home = self.player_camp(owner);
        let closest = |a: &Vec3, b: &Vec3| a.distance_squared(home).total_cmp(&b.distance_squared(home));
        if let Some(pos) = self.campaigns.titan.roots.iter().filter_map(|r| self.harvest_node(r.id).map(|n| n.pos)).min_by(closest) {
            return Some((lang::tr("sim.campaigns_titan.we_ve_located_most_recent"), pos));
        }
        self.enemy_camps.iter().filter(|c| c.kind == CampKind::TitanRift && c.alive_props() > 0)
            .map(|c| Vec3::from_array(c.center)).min_by(closest).map(|pos| (lang::tr("sim.campaigns_titan.we_ll_locate_corruption_campfire"), pos))
    }

    //首批邪根相隔一分钟；其后另起一轮，每八至十二小时生成一株。
    pub(super) fn step_titan_roots(&mut self) {
        if self.sim_time >= self.campaigns.titan.next_root {
            let initial = self.campaigns.titan.initial_roots > 0;
            if initial {
                let c = &mut self.campaigns.titan;
                c.initial_roots -= 1;
                c.next_root = if c.initial_roots == 0 { c.more_roots_at } else { c.next_root + HOUR / 60.0 };
            } else {
                self.campaigns.titan.next_root = self.sim_time + (8.0 + 4.0 * self.next_rand_f32()) * HOUR;
            }
            self.bury_titan_root(initial);
        }
        for i in (0..self.campaigns.titan.roots.len()).rev() {
            let root = &self.campaigns.titan.roots[i];
            let Some(node) = self.harvest_node(root.id) else {
                self.campaigns.titan.roots.swap_remove(i);
                self.damage_titan(10.0);
                continue;
            };
            let cell = node.cell;
            if self.sim_time < root.next { continue; }
            let root = &mut self.campaigns.titan.roots[i];
            if root.initial > 0 {
                root.initial -= 1;
                root.next = if root.initial == 0 { root.spread } else { root.next + HOUR / 360.0 };
            } else {
                root.next += 4.0 * HOUR;
            }
            self.spread_bramble(cell);
        }
        self.grow_bramble();
    }

    //排除城镇建筑及水面，在地表下十格挖出五格见方的空腔。
    fn bury_titan_root(&mut self, initial: bool) {
        let points = crate::traveler::departure::territory(self, None);
        let Some(&center) = points.first() else { return };
        let lo = points.iter().fold(center, |a, &p| a.min(p)) - IVec2::splat(150);
        let hi = points.iter().fold(center, |a, &p| a.max(p)) + IVec2::splat(150);
        let lo = lo.max(IVec2::splat(3));
        let hi = hi.min(IVec2::new(self.terrain.size_x() - 4, self.terrain.size_z() - 4));
        for _ in 0..5 {
            let x = lo.x + (self.next_rand_u32() % (hi.x - lo.x + 1) as u32) as i32;
            let z = lo.y + (self.next_rand_u32() % (hi.y - lo.y + 1) as u32) as i32;
            if points.iter().any(|p| (IVec2::new(x,z) - *p).abs().max_element() <= 4) { continue; }
            let Some(y) = self.terrain.surface_y(x, z) else { continue };
            let cell = IVec3::new(x, (y - 9).max(1), z);
            if !(x-2..=x+2).all(|cx| (z-2..=z+2).all(|cz| self.terrain.is_dry_ground(cx, cz)))
                || !self.terrain.get(x, cell.y - 1, z).is_solid()
                || !self.try_spawn_harvest_node(HarvestKind::EvilRoot, cell, 0.0, 0.2) { continue; }
            for dx in -2..=2 {
                for dz in -2..=2 {
                    for dy in 0..5 {
                        self.set_terrain_voxel(cell + IVec3::new(dx, dy, dz), VoxelMaterial::Air);
                    }
                }
            }
            let node = self.harvest_nodes.last().unwrap();
            let (id, pos) = (node.id, node.pos);
            let first = self.campaigns.titan.roots.is_empty();
            let sprouts = 3 + self.next_rand_u32() % 2;
            self.campaigns.titan.roots.push(Root { id, hp: 60.0, initial: sprouts,
                next: self.sim_time, spread: self.sim_time + 4.0 * HOUR });
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            //持续蔓延的生成器与首批幼芽同时开始。
            self.spread_bramble(cell);
            if (initial && first) || (!initial && self.sim_time >= self.campaigns.titan.next_root_alert) {
                if !initial { self.campaigns.titan.next_root_alert = self.sim_time + 12.0 * HOUR; }
                self.titan_alert(None, "i18n(sim.campaigns_titan.s_evil_root_basement)".into(),
                    lang::message("sim.campaigns_titan.keep_eye_corruption_surface_cut", &[format_args!("{}", cell.y)]), pos);
            }
            return;
        }
    }

    //先在根部上方七格内尝试，拥挤时按扩大两次范围。
    fn spread_bramble(&mut self, root: IVec3) {
        for (min, max) in [(0, 7), (6, 18), (12, 29)] {
            for _ in 0..2 {
                let span = (2 * max + 1) as u32;
                let dx = (self.next_rand_u32() % span) as i32 - max;
                let dz = (self.next_rand_u32() % span) as i32 - max;
                if dx.abs().max(dz.abs()) <= min { continue; }
                let (x, z) = (root.x + dx, root.z + dz);
                let Some(y) = self.terrain.surface_y(x, z) else { continue };
                if !self.terrain.is_dry_ground(x, z) || !self.terrain.is_walkable(x, y+1, z) { continue; }
                let yaw = (self.next_rand_u32() % 4) as f32 * std::f32::consts::FRAC_PI_2;
                if self.try_spawn_harvest_node(HarvestKind::Bramble(0), IVec3::new(x, y+1, z), yaw, 0.1) {
                    let node = self.harvest_nodes.last().unwrap();
                    self.campaigns.titan.bramble.push((node.id, self.sim_time + 4.0 * HOUR));
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    return;
                }
            }
        }
    }

    //每四小时演化一次，原地保留采集标记和已预约的工人。
    fn grow_bramble(&mut self) {
        for i in (0..self.campaigns.titan.bramble.len()).rev() {
            let (id, at) = self.campaigns.titan.bramble[i];
            let Some(n) = self.harvest_index.ids.get(id) else {
                self.campaigns.titan.bramble.swap_remove(i);
                continue;
            };
            if at > self.sim_time { continue; }
            let seedling = self.harvest_nodes[n].kind == HarvestKind::Bramble(0);
            let stage = (if seedling { 1 } else { 3 }) + (self.next_rand_u32() % 2) as u8;
            let node = &mut self.harvest_nodes[n];
            let remaining = node.durability / node.kind.base_durability() as f32;
            node.kind = HarvestKind::Bramble(stage);
            node.scale = if seedling { 0.15 } else { 0.2 };
            node.durability = remaining * node.kind.base_durability() as f32;
            self.campaigns.titan.bramble[i].1 = if seedling { at + 4.0 * HOUR } else { f32::MAX };
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //幼芽不影响通行。茎占一格，成株覆盖四格宽的范围。
    pub(crate) fn bramble_pace(&self, pos: Vec3) -> f32 {
        for &(id, _) in &self.campaigns.titan.bramble {
            let Some(n) = self.harvest_node(id) else { continue };
            let d = pos.floor().as_ivec3() - n.cell;
            let slowed = match n.kind {
                HarvestKind::Bramble(1 | 2) => d.x == 0 && d.z == 0 && (0..2).contains(&d.y),
                HarvestKind::Bramble(3..) => (-2..2).contains(&d.x) && (-2..2).contains(&d.z) && (0..3).contains(&d.y),
                _ => false,
            };
            if slowed { return 0.5; }
        }
        1.0
    }

    //邪根和地面荆棘按各自高度影响附近环境。
    pub(crate) fn corruption_appeal(&self, eye: Vec3, radius_squared: f32) -> f32 {
        let c = &self.campaigns.titan;
        c.roots.iter().map(|r| r.id).chain(c.bramble.iter().map(|b| b.0))
            .filter_map(|id| self.harvest_node(id)).filter(|n| n.pos.distance_squared(eye) <= radius_squared)
            .map(|n| self.harvest_appeal(n.kind)).sum()
    }

    //只给完成采集的居民叠加十二小时心情，战斗摧毁不授予采集想法。
    pub(crate) fn reward_titan_harvest(&mut self, i: usize, kind: HarvestKind) {
        let (key, label, delta) = if kind == HarvestKind::EvilRoot {
            ("stonehearth:thoughts:titan:roots:harvested_root", "i18n(sim.campaigns_titan.remove_root_evil)", 6)
        } else {
            ("stonehearth:thoughts:titan:roots:harvested_bramble", "i18n(sim.campaigns_titan.cleared_corrosive_thorns)", 3)
        };
        crate::survival::add_vanilla_thought(&mut self.citizens[i],
            self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts), key, label, delta, 12.0);
    }

    //战后清除仍存在的植物，取消未完成的采集任务。
    pub(super) fn clear_titan_roots(&mut self) {
        let ids: std::collections::BTreeSet<_> = self.harvest_nodes.iter()
            .filter(|n| matches!(n.kind, HarvestKind::Bramble(_) | HarvestKind::EvilRoot))
            .map(|n| n.id).collect();
        for i in 0..self.citizens.len() {
            if matches!(self.citizens[i].task, crate::CitizenTask::Harvest { node_id, .. } if ids.contains(&node_id)) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
        self.finish_harvest_removals(&ids);
        self.campaigns.titan.roots.clear();
        self.campaigns.titan.bramble.clear();
    }
}
