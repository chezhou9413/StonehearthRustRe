use super::{CombatProjectile, CombatTarget, Contact, GameWorld, ProjectileAttack, SimEvent, Vec3};

//每个模拟步复用同一对候选列表。密集齐射也只查弹道附近的格子。
#[derive(Default)]
pub(super) struct Sweep {
    nearby: Vec<usize>,
    hits: Vec<(f32, u32, Vec3)>,
    radius: Option<f32>,
}

//射线进入球体的首个位置，以线段长度的比例表示。
fn entry(start: Vec3, step: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let p = start - center;
    let c = p.length_squared() - radius * radius;
    if c <= 0.0 { return Some(0.0); }
    let b = p.dot(step);
    if b >= 0.0 { return None; }
    let length = step.length_squared();
    let disc = b * b - length * c;
    if disc < 0.0 { return None; }
    let t = (-b - disc.sqrt()) / length;
    (t <= 1.0).then_some(t.max(0.0))
}

impl GameWorld {
    //在同一小段飞行内按距离处理敌人和地形，先到墙的弹丸不命中墙后单位。
    pub(super) fn advance_ballistic(&mut self, p: &mut CombatProjectile, dt: f32, truce: &[u32],
        sweep: &mut Sweep, contacts: &mut Vec<Contact>) -> bool {
        let start = Vec3::from_array(p.pos);
        let vel = Vec3::from_array(p.vel);
        let gravity = if p.rules.mode == sh_assets::modifiers::Trajectory::Direct { 0.0 } else { p.rules.gravity };
        let step = vel * dt - Vec3::Y * (0.5 * gravity * dt * dt);
        let length = step.length();
        let wall = step.try_normalize().and_then(|dir| self.terrain.raycast_solid(start, dir, length))
            .map(|hit| hit.distance / length);
        let edge = wall.unwrap_or(1.0);
        let sweep_enemies = matches!(p.target, CombatTarget::Monster(_))
            && matches!(p.attack, ProjectileAttack::Gizmo { .. } | ProjectileAttack::Archer);
        sweep.hits.clear();
        if sweep_enemies {
            let radius = *sweep.radius.get_or_insert_with(|| self.spatial.battle_radius.iter().copied().fold(0.55, f32::max));
            self.spatial.hostiles.query_radius(start + step * 0.5, radius + 1.0 + length * 0.5, &mut sweep.nearby);
            for &j in &sweep.nearby {
                let m = &self.hostiles[j];
                if m.hp <= 0.0 || p.pierced.contains(&m.id) || self.hostile_at_truce(m) { continue; }
                let feet = Vec3::from_array(m.pos);
                let radius = self.spatial.battle_radius[j].max(0.55);
                if let Some(t) = entry(start, step, feet + Vec3::Y * p.target_height, radius) && t <= edge {
                    sweep.hits.push((t, m.id, feet));
                }
            }
            sweep.hits.sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
        } else if let Some(feet) = self.combat_target_position(p.target, truce, start)
            && let Some(t) = entry(start, step, feet + Vec3::Y * p.target_height, self.target_hit_radius(p.target))
            && t <= edge {
            sweep.hits.push((t, 0, feet));
        }
        for &(t, id, feet) in &sweep.hits {
            if sweep_enemies { p.target = CombatTarget::Monster(id); }
            let travel = t * dt;
            let left = dt - travel;
            let pos = start + step * t;
            contacts.push(Contact { shot: p.clone(), feet, pos, at: self.sim_time - left, travel, left });
            if !sweep_enemies || p.pierced.len() + 1 >= p.rules.pierce_targets as usize {
                p.finish(&mut self.events, pos, self.sim_time, dt, true);
                return false;
            }
            p.pierced.push(id);
            p.defense.response = crate::combat::defense::Response::None;
        }
        if let Some(t) = wall {
            let pos = start + step * t;
            let (at, _) = if p.rules.stick_seconds > 0.0 {
                p.plant(&mut self.events, pos, self.sim_time, dt)
            } else { p.finish(&mut self.events, pos, self.sim_time, dt, true) };
            self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::SurfaceImpact { pos } });
            return false;
        }
        if self.sim_time - p.launched_at > 30.0 {
            p.finish(&mut self.events, start + step, self.sim_time, dt, false);
            return false;
        }
        p.pos = (start + step).to_array();
        p.vel = (vel - Vec3::Y * gravity * dt).to_array();
        if gravity > 0.0 {
            self.events.push(SimEvent::FlightTurn { id: p.id, pos: start, at: self.sim_time - dt });
        }
        true
    }

    //目标身体的碰撞半径：怪物按实际体型，其它单位与动物用近似值。
    fn target_hit_radius(&self, target: CombatTarget) -> f32 {
        match target {
            CombatTarget::Monster(id) => {
                let data = self.resources.vanilla.as_deref();
                self.hostiles.index_of(id)
                    .and_then(|j| data.and_then(|d| self.hostiles[j].tuning(d)))
                    .map_or(0.6, |def| def.moves.radius)
                    .max(0.55)
            }
            CombatTarget::Wildlife { id, .. } | CombatTarget::Pet(id) => {
                self.wild_critters.iter().find(|w| w.id == id)
                    .map_or(0.55, |w| w.body_radius(&self.resources).clamp(0.4, 1.5))
            }
            _ => 0.55,
        }
    }

    //目标当前的移动速度估计：只在出手瞬间算提前量，飞行途中不再修正。
    pub(in crate::world_gameplay) fn target_velocity(&self, target: CombatTarget) -> Vec3 {
        match target {
            CombatTarget::Monster(id) => {
                let Some(j) = self.hostiles.index_of(id) else { return Vec3::ZERO };
                let m = &self.hostiles[j];
                if !m.moving { return Vec3::ZERO; }
                let data = self.resources.vanilla.as_deref();
                let speed = data.and_then(|d| m.tuning(d)).map_or(0.0, |def| def.speed) * crate::animal_work::SPEED_UNIT
                    * m.buffs.move_speed_mult(&self.resources)
                    * m.climate_modifiers().map_or(1.0, |e| e.speed)
                    * m.dev_custom.speed_mult.unwrap_or(1.0)
                    * m.ailments.slow_multiplier(self.tick_count);
                Vec3::new(m.yaw.sin(), 0.0, m.yaw.cos()) * speed
            }
            CombatTarget::Citizen(id) => {
                let Some(c) = self.citizens.by_id(id) else { return Vec3::ZERO };
                if c.path.is_empty() { return Vec3::ZERO; }
                let speed = c.effective_move_speed(self);
                Vec3::new(c.yaw.sin(), 0.0, c.yaw.cos()) * speed
            }
            CombatTarget::Wildlife { id, .. } | CombatTarget::Pet(id) => {
                let Some(w) = self.wild_critters.iter().find(|w| w.id == id) else { return Vec3::ZERO };
                if !w.moving { return Vec3::ZERO; }
                let speed = w.wild_move_speed(&self.resources);
                Vec3::new(w.yaw.sin(), 0.0, w.yaw.cos()) * speed
            }
            _ => Vec3::ZERO,
        }
    }

}
