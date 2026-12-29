use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::pathfinder::{find_path, find_path_to_any};
use crate::{GameWorld, JobId, SimEvent, WildCritter};

const CENTER: Vec3 = Vec3::new(0.5, 0.0, 0.5);

//任务跟随动物保存，离开时不再占用原来的位置。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Visit {
    pub(super) zone_id: u32,
    site: IVec3,
    phase: Phase,
}

//偷吃任务先到达、张望和进食，未被捕获的动物随后跑开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Phase {
    Approach,
    Look,
    Eat,
    Leave,
}

impl crate::mining::TrappedAnimal {
    //每次张望结束后从四个方向中选一个，读档和联机按同一捕获时间取样，不消耗模拟随机数。
    pub fn struggle_pose(self, world: &GameWorld, time: f32) -> (f32, f32) {
        let duration = self.kind.trap_animal(world.trapping_catalog()).look_seconds;
        let elapsed = (time - self.caught_at).max(0.0);
        let turn = (elapsed / duration) as u32;
        let mut seed = world.world_seed ^ self.id.wrapping_mul(2654435761) ^ turn.wrapping_mul(2246822519);
        let direction = GameWorld::draw_u32(&mut seed) >> 30;
        (direction as f32 * std::f32::consts::FRAC_PI_2, elapsed % duration)
    }
}

impl WildCritter {
    //受惊的猎物中断赴饵或进食，沿逃跑路线离开，猎夹保持可用。
    pub(crate) fn flee_bait(&mut self) {
        if self.lure.is_none() { return; }
        self.visit_phase(Phase::Leave);
        self.wander_target = (self.path.back().unwrap().as_vec3() + CENTER).to_array();
    }

    //运动中使用普通行走动作，在诱饵旁保留独立的动作时钟。
    pub fn lure_animation(&self) -> Option<&'static str> {
        match self.lure?.phase {
            Phase::Look => Some("idle_look_around"),
            Phase::Eat => Some("eat"),
            _ => None,
        }
    }

    //进入下一段动作时从第一帧开始采样。
    fn visit_phase(&mut self, phase: Phase) {
        self.lure.as_mut().unwrap().phase = phase;
        self.anim_time = 0.0;
    }
}

impl GameWorld {
    //只统计猎场和林缘附近的活树。每轮诱捕重新取样，砍伐和补种会影响下一轮。
    pub fn trapping_forest_level(&self, zone: &crate::TrappingZone) -> usize {
        let rules = self.trapping_rules();
        let margin = glam::IVec2::splat(rules.forest_margin);
        let min = (zone.min_xz - margin).max(glam::IVec2::ZERO);
        let max = (zone.max_xz + margin).min(glam::IVec2::new(self.terrain.size_x() - 1, self.terrain.size_z() - 1));
        let size = max - min + glam::IVec2::ONE;
        let radius = (zone.max_xz - zone.min_xz + 2 * margin).as_vec2().length() * 0.5 + 1.0;
        let trees = self.nearby_harvest_nodes(zone.center_world(), radius).filter(|n| {
            !n.depleted && n.kind.is_tree() && (n.cell.y - zone.floor_y).abs() <= rules.forest_margin
                && (min.x..=max.x).contains(&n.cell.x) && (min.y..=max.y).contains(&n.cell.z)
        }).count();
        rules.trees_per_hundred.partition_point(|&t| trees * 100 >= usize::from(t) * (size.x * size.y) as usize)
    }

    //在设置第一处和每次尝试后独立抽取下一个间隔。
    pub(super) fn next_lure_interval(&mut self, zi: usize) -> f32 {
        let zone = &self.trapping_zones[zi];
        let [min, max] = self.trapping_rules().interval(zone.rocky, self.trapping_forest_level(zone));
        min + (max - min) * self.next_rand_f32()
    }

    //猎夹和动物来处都按同层方形范围检查人流，野兽、牲畜和宠物不参与。
    pub fn trap_threatened(&self, cell: IVec3) -> bool {
        let radius = self.trapping_rules().threat_distance;
        let nearby = |p: Vec3| p.y.round() as i32 == cell.y
            && (p.x.floor() as i32 - cell.x).abs() <= radius && (p.z.floor() as i32 - cell.z).abs() <= radius;
        self.citizens.iter().any(|c| nearby(c.pos) && !self.on_expedition(c))
            || self.travelers.iter().any(|t| nearby(t.pos))
            || self.visiting_guests().any(|(_, guest)| nearby(Vec3::from_array(guest.position)))
            || self.hostiles.iter().any(|h| h.hp > 0.0 && nearby(Vec3::from_array(h.pos)))
    }

    //沿随机方向寻找直达地表，遇到水面、陡崖或障碍时止步。
    fn visit_origin(&self, site: IVec3, angle: f32) -> Option<IVec3> {
        let mut end = site;
        let (sin, cos) = angle.sin_cos();
        for distance in 1..=self.trapping_rules().max_spawn_distance {
            let x = site.x + (cos * distance as f32).round() as i32;
            let z = site.z + (sin * distance as f32).round() as i32;
            let Some(y) = self.terrain.surface_y(x, z).map(|y| y + 1) else { break };
            if (y - end.y).abs() > 1 || !self.terrain.is_dry_ground(x, z)
                || !self.terrain.is_walkable(x, y, z) { break; }
            end = IVec3::new(x, y, z);
        }
        (end != site).then_some(end)
    }

    //每个位置只允许一只动物前往，已经在途的个体不阻塞同区其他位置。
    fn lure_animal(&mut self, zi: usize) {
        let zone = &self.trapping_zones[zi];
        let Some(target) = zone.target else { return };
        let zone_id = zone.id;
        let free = |site: IVec3| !self.wild_critters.iter().any(|w| w.lure.is_some_and(|v|
            v.zone_id == zone_id && v.site == site && v.phase != Phase::Leave));
        let sites: Vec<_> = zone.traps.iter().filter(|t| t.armed && free(t.cell)).map(|t| t.cell).collect();
        if sites.is_empty() { return; }
        let index = (u64::from(self.next_rand_u32()) * sites.len() as u64) >> 32;
        let site = sites[index as usize];
        if self.trap_threatened(site) { return; }
        let angle = self.next_rand_f32() * std::f32::consts::TAU;
        let Some(start) = self.visit_origin(site, angle) else { return };
        if self.trap_threatened(start) { return; }
        let goals = crate::scheduler::adjacent_preferred_cells(&self.terrain, site);
        let Some(path) = find_path_to_any(&self.terrain, start, &goals) else { return };
        let roll = self.next_rand_u32();
        let kind = target.table(self.trapping_rules()).choose(roll).into();
        let id = self.alloc_entity_id();
        let origin = (start.as_vec3() + CENTER).to_array();
        self.wild_critters.push(WildCritter {
            pasture_visit: None,
            id, kind, growth_left: 0.0, wool_left: 0.0, pos: origin, yaw: angle, wander_target: origin,
            pet_combat: None, pet_of: None, summoned_by: None, pet: None, identity: None, handler: None, idle_timer: 0.0, anim_time: 0.0,
            lure: Some(Visit { zone_id, site, phase: Phase::Approach }), poultry: None, hunt: None, summon: None, escaping: false,
            moving: !path.is_empty(), path: path.into(),
        });
    }

    //野生动物的路径不写入存档。读档或道路变化后用任务目标重建剩余路径。
    fn resume_visit(&mut self, wi: usize, visit: Visit) -> bool {
        let w = &mut self.wild_critters[wi];
        if !w.path.is_empty() { return true; }
        let start = Vec3::from_array(w.pos).floor().as_ivec3();
        if visit.phase == Phase::Leave {
            let end = Vec3::from_array(w.wander_target).floor().as_ivec3();
            if start == end { return false; }
            let Some(path) = find_path(&self.terrain, start, end) else { return false };
            w.path = path.into();
        } else if (start - visit.site).length_squared() > 2 {
            let goals = crate::scheduler::adjacent_preferred_cells(&self.terrain, visit.site);
            let Some(path) = find_path_to_any(&self.terrain, start, &goals) else { return false };
            w.path = path.into();
        } else {
            let dir = visit.site.as_vec3() + CENTER - Vec3::from_array(w.pos);
            w.yaw = dir.x.atan2(dir.z);
            w.visit_phase(Phase::Look);
        }
        true
    }

    //只处理派往该位置的动物，路过的野生动物不会代替它结算。
    fn advance_visit(&mut self, wi: usize, visit: Visit) -> bool {
        if visit.phase == Phase::Leave { return self.resume_visit(wi, visit); }
        let Some(zi) = self.trapping_zones.iter().position(|z| z.id == visit.zone_id) else { return false };
        let Some(ti) = self.trapping_zones[zi].traps.iter().position(|t| t.cell == visit.site && t.armed)
            else { return false };
        if visit.phase == Phase::Approach { return self.resume_visit(wi, visit); }
        let w = &self.wild_critters[wi];
        let (id, kind) = (w.id, w.kind);
        let animal = kind.trap_animal(self.trapping_catalog());
        if visit.phase == Phase::Look {
            if w.anim_time >= animal.look_seconds { self.wild_critters[wi].visit_phase(Phase::Eat); }
            return true;
        }
        if w.anim_time < animal.eat_seconds { return true; }
        let bonus = if self.trapping_zones[zi].traps[ti].enhanced { self.resources.careers.enhanced_capture_bonus } else { 0.0 };
        let (chance, trigger) = (animal.catch_chance + bonus, animal.trigger_on_failure);
        let caught = self.next_rand_f32() < chance;
        if caught || self.next_rand_f32() < trigger {
            let zone = &mut self.trapping_zones[zi];
            let trap = &mut zone.traps[ti];
            trap.armed = false;
            zone.armed_traps -= 1;
            //空夹只改变外观，捕到动物才有束缚和猎夹触发效果。
            if caught {
                trap.caught = Some(crate::mining::TrappedAnimal { id, kind, caught_at: self.sim_time });
                self.events.push(SimEvent::TrapperWork { pos: visit.site.as_vec3() + CENTER, armed: false });
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        if caught { return false; }
        self.wild_critters[wi].visit_phase(Phase::Leave);
        self.resume_visit(wi, Visit { phase: Phase::Leave, ..visit })
    }

    //巡查与引诱各有独立时钟。首处布设时启动，最后一处收走时结束。
    pub(crate) fn step_trapping(&mut self, hours: f32) {
        if self.trapping_zones.is_empty() { return; }
        for wi in (0..self.wild_critters.len()).rev() {
            if let Some(visit) = self.wild_critters[wi].lure && !self.advance_visit(wi, visit) {
                self.wild_critters.swap_remove(wi);
            }
        }
        for zi in 0..self.trapping_zones.len() {
            let zone = &mut self.trapping_zones[zi];
            if zone.target.is_none() { continue; }
            if zone.trap_timer > 0.0 {
                zone.trap_timer = (zone.trap_timer - hours).max(0.0);
                if zone.trap_timer == 0.0 {
                    if zone.traps.is_empty() {
                        self.plan_next_snare(zi);
                        continue;
                    }
                    //巡查到期后只收现有猎夹，尚未布设的位置不带入下一轮。
                    zone.pending_trap = None;
                    self.job_requests[zone.owner as usize].insert(JobId::Trapper);
                }
            }
            if zone.traps.is_empty() { continue; }
            zone.spawn_hours -= hours;
            if zone.spawn_hours > 0.0 { continue; }
            if zone.armed_traps > 0 { self.lure_animal(zi); }
            let gap = self.next_lure_interval(zi);
            self.trapping_zones[zi].spawn_hours += gap;
        }
    }
}
