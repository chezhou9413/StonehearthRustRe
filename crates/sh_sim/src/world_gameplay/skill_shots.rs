use glam::{Quat, Vec3};
use sh_assets::vanilla::jobs::FlightSpec;
use crate::combat::{CombatProjectile, CombatTarget, ProjectileAttack};
use crate::{GameWorld, ProjectileKind, SimEvent, calendar::FIXED_TICK_DT};
use super::flight;

impl GameWorld {
    //灵弹环绕施法者分批出现，单发投射物沿用武器的局部出手点。
    pub(crate) fn launch_skill_shots(&mut self, i: usize, slot: usize, targets: &[usize], damage: f32) {
        let Some(&first) = targets.first() else { return };
        let c = &self.citizens[i];
        let skill = &self.resources.abilities.skills[slot];
        let shot = skill.projectile.as_ref().unwrap();
        let volley = skill.spread.is_some();
        let count = if volley { c.condition_spirit(&self.resources) } else { 1 };
        let candidates: Option<std::sync::Arc<[u32]>> =
            volley.then(|| targets.iter().map(|&j| self.hostiles[j].id).collect());
        let spec = FlightSpec { kind: ProjectileKind::Skill(slot), start: shot.start,
            height: shot.height, speed: shot.speed, rules: Default::default() };
        for n in 1..=count {
            let pos = if volley {
                let angle = std::f32::consts::TAU * f32::from(n) / f32::from(count);
                c.pos + Quat::from_rotation_y(angle) * Vec3::from_array(spec.start)
            } else { flight::origin(spec, c.pos, c.yaw) };
            let offset = (f32::from(n) - f32::from(count) * 0.5) * f32::from(shot.gap_ticks);
            let delay = (skill.recovery_ticks.get() as f32 + offset).max(0.0);
            let launched_at = self.sim_time + delay * FIXED_TICK_DT;
            let release = launched_at + f32::from(shot.hover_ticks) * FIXED_TICK_DT;
            self.projectiles.push(CombatProjectile {
                rules: Default::default(), pierced: Vec::new(),
                id: flight::launch(&mut self.next_entity_id, &mut self.events, pos, launched_at),
                launched_at, pos: pos.to_array(), vel: [0.0; 3], defense: Default::default(),
                target: CombatTarget::Monster(self.hostiles[first].id), target_height: shot.height,
                kind: spec.kind, shooter_id: c.id,
                attack: ProjectileAttack::Skill { slot, owner: c.owner, damage, release, candidates: candidates.clone() },
            });
        }
    }

    //悬停结束后只在施法时的敌人中等概率选取仍存活的目标，失去全部目标时就地消散。
    pub(super) fn release_skill_shot(&mut self, p: &mut CombatProjectile, truce: &[u32]) -> bool {
        let ProjectileAttack::Skill { slot, candidates, release, .. } = &mut p.attack else { return true };
        let start = Vec3::from_array(p.pos);
        if let Some(ids) = candidates.take() {
            let mut seen = 0;
            for &id in ids.iter() {
                let target = CombatTarget::Monster(id);
                if self.combat_target_position(target, truce, start).is_none() { continue; }
                seen += 1;
                if self.next_rand_u32() % seen == 0 { p.target = target; }
            }
            if seen == 0 { return false; }
            self.events.push(SimEvent::FlightTurn { id: p.id, at: *release, pos: start });
        }
        let Some(feet) = self.combat_target_position(p.target, truce, start) else { return false };
        let shot = self.resources.abilities.skills[*slot].projectile.as_ref().unwrap();
        let spec = FlightSpec { kind: p.kind, start: shot.start, height: shot.height, speed: shot.speed, rules: Default::default() };
        (p.vel, p.defense) = flight::aim(spec, start, feet);
        //原地悬停的灵弹命中时直接结算，普通投射物允许格挡。
        if shot.hover_ticks != 0 { p.defense = Default::default(); }
        true
    }
}
