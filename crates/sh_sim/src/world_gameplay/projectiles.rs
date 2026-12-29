mod ballistic;
use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use sh_assets::vanilla::jobs::ArrowMode;
use crate::buffs::BuffKind;
use crate::combat::{CombatProjectile, CombatTarget, ProjectileAttack, defense::Defender};
use crate::{GameWorld, JobId, SimEvent};
use super::{archer, flight, hunting};

//先锁定飞行末段，再按接触时间处理防御、伤害和击败。
struct Contact {
    shot: CombatProjectile,
    feet: Vec3,
    pos: Vec3,
    at: f32,
    travel: f32,
    left: f32,
}

impl GameWorld {
    //每步统一采样目标，先处理已接触的弹药，再推进仍在飞行的防御预告。
    pub(super) fn advance_projectiles(
        &mut self, projectiles: &mut Vec<CombatProjectile>, dt: f32,
        truce_camps: &[u32], defeated_at: &mut crate::nav::FastIdMap<f32>,
    ) {
        if projectiles.is_empty() { return; }
        let now = self.sim_time;
        let span = |shot: &CombatProjectile| {
            let start = match &shot.attack {
                ProjectileAttack::Skill { release, .. } => *release,
                _ => shot.launched_at,
            };
            (now - start).min(dt)
        };
        let mut contacts = Vec::new();
        let mut sweep = ballistic::Sweep::default();
        projectiles.retain_mut(|proj| {
            //只推进本步出手后的时间，防御倒计时和碰撞沿用同一段。
            let dt = span(proj);
            if dt <= 0.0 { return true; }
            if proj.rules.mode != sh_assets::modifiers::Trajectory::Tracking {
                return self.advance_ballistic(proj, dt, truce_camps, &mut sweep, &mut contacts);
            }
            let start = Vec3::from_array(proj.pos);
            if proj.vel == [0.0; 3] && !self.release_skill_shot(proj, truce_camps) {
                proj.finish(&mut self.events, start, self.sim_time, dt, false);
                return false;
            }
            let incoming = Vec3::from_array(proj.vel);
            let from = start - Vec3::Y * proj.target_height;
            let Some(feet) = self.combat_target_position(proj.target, truce_camps, from) else {
                proj.finish(&mut self.events, start, self.sim_time, dt, false);
                return false;
            };
            let arrival = match proj.advance_to(feet, dt, &self.terrain) {
                flight::Arrival::Terrain(pos, cell) if self.hits_camp_wall(proj.target, cell) => flight::Arrival::Target(pos),
                other => other,
            };
            let pos = match arrival {
                flight::Arrival::Moving => {
                    //直线段由端点还原，忽略速度归一化的浮点尾差。末段起点随结束事件发送。
                    if incoming.distance_squared(Vec3::from_array(proj.vel)) > incoming.length_squared() * 1e-8 {
                        self.events.push(SimEvent::FlightTurn { id: proj.id, pos: start, at: self.sim_time - dt });
                    }
                    return true;
                }
                flight::Arrival::Expired(pos) | flight::Arrival::Terrain(pos, _) | flight::Arrival::Target(pos) => pos,
            };
            let contact = matches!(arrival, flight::Arrival::Terrain(..) | flight::Arrival::Target(_));
            let (at, travel) = if matches!(arrival, flight::Arrival::Terrain(..)) && proj.rules.stick_seconds > 0.0 {
                proj.plant(&mut self.events, pos, self.sim_time, dt)
            } else { proj.finish(&mut self.events, pos, self.sim_time, dt, contact) };
            match arrival {
                flight::Arrival::Terrain(..) => self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::SurfaceImpact { pos } }),
                flight::Arrival::Target(_) => {
                    contacts.push(Contact { shot: proj.clone(), feet, pos, at, travel, left: dt - travel });
                }
                _ => {}
            }
            false
        });

        //步内剩余时间越长，命中越早。用相对时间排序，避免长局的绝对时间舍入成同一刻。
        contacts.sort_by(|a, b| b.left.total_cmp(&a.left).then_with(|| a.shot.launched_at.total_cmp(&b.shot.launched_at)));
        let mut turret_hits = crate::nav::FastIdMap::<u32>::default();
        for hit in contacts {
            let Contact { mut shot, feet, pos, at, travel, left } = hit;
            let (target, shooter, attack) = (shot.target, shot.shooter_id, shot.attack.clone());
            match target {
                CombatTarget::Citizen(id) => {
                    let Some(i) = self.citizens.index_of(id) else { continue };
                    if self.citizens[i].is_incapacitated() { continue; }
                    self.advance_flight_defense(&mut shot, travel, -left);
                    if self.deflect_flight(Defender::Resident(i), shot.defense.response, pos, at) { continue; }
                    self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::body_impact(feet) });
                    let Some((damage, pierce, _)) = self.projectile_power(shooter, attack) else { continue };
                    let first = self.events.len();
                    self.hit_citizen(i, shooter, damage, pierce, sh_assets::native::abi::HIT_PROJECTILE);
                    flight::time_contacts(&mut self.events[first..], at);
                }
                CombatTarget::Monster(id) => {
                    let Some(j) = self.hostiles.index_of(id) else { continue };
                    let m = &mut self.hostiles[j];
                    if m.hp <= 0.0 { continue; }
                    let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.arrow_bag_requires_career_chart").constants.archery.arrows;
                    if let Some(before_end) = m.buffs.advance_arrows(&mut m.hp, left, rules) {
                        defeated_at.insert(id, self.sim_time - before_end);
                        continue;
                    }
                    self.advance_flight_defense(&mut shot, travel, -left);
                    if self.deflect_flight(Defender::Enemy(j), shot.defense.response, pos, at) { continue; }
                    if let ProjectileAttack::Skill { slot, owner, damage, .. } = attack {
                        let resources = self.resources.clone();
                        let first = self.events.len();
                        self.apply_skill_hit(owner, shooter, &resources.abilities.skills[slot],
                            crate::mod_combat::Unit::hostile(id), j, damage);
                        flight::time_contacts(&mut self.events[first..], at);
                        if self.hostiles[j].hp <= 0.0 { defeated_at.insert(id, at); }
                        self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::body_impact(pos) });
                        continue;
                    }
                    let Some((power, pierce, status)) = self.projectile_power(shooter, attack.clone()) else {
                        self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::body_impact(feet) });
                        continue;
                    };
                    let armor = self.hostiles[j].armor * (1.0 - pierce.clamp(0.0, 1.0));
                    let power = power * shot.rules.falloff.powi(shot.pierced.len() as i32);
                    let bonus = (self.hostiles[j].armor - shot.rules.armor_threshold).max(0.0) * shot.rules.armor_bonus;
                    let damage = self.damage_after_armor(power, armor, None) + bonus;
                    let applied = self.roll_arrow_status(status);
                    let damage = self.monster_hit(j, shooter, sh_assets::native::abi::HIT_PROJECTILE, damage);
                    let m = &mut self.hostiles[j];
                    if m.hp <= 0.0 {
                        defeated_at.insert(id, at);
                    }
                    let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.arrow_bag_requires_career_chart").constants.archery.arrows;
                    let effect = archer::impact(&mut m.buffs, applied.filter(|_| m.hp > 0.0), shooter, feet, at, rules);
                    self.events.push(SimEvent::FlightImpact { at, effect });
                    if let ProjectileAttack::Gizmo { kind, owner, prepaid, .. } = attack {
                        self.gizmo_statuses(j, owner, shooter, kind);
                        if !prepaid && shot.pierced.is_empty() { *turret_hits.entry(shooter).or_default() += 1; }
                    } else if !matches!(attack, ProjectileAttack::Turret { .. }) {
                        self.record_aggro(j, shooter, damage);
                    }
                    self.enemy_panic_on_hit(j, shooter);
                }
                CombatTarget::Wildlife { id, owner } => {
                    let power = self.projectile_power(shooter, attack).map(|(amount, _, status)| (amount, status));
                    self.hit_wildlife(hunting::HuntHit { id, owner, shooter, power, feet, at, left });
                }
                CombatTarget::Pet(id) => {
                    let Some((damage, pierce, _)) = self.projectile_power(shooter, attack) else { continue };
                    self.events.push(SimEvent::FlightImpact { at, effect: crate::CombatEffect::body_impact(feet) });
                    self.hit_pet_damage(id, damage, pierce);
                }
                _ => {
                    let Some((damage, pierce, _)) = self.projectile_power(shooter, attack) else { continue };
                    let first = self.events.len();
                    self.hit_structure(shooter, target, damage, feet, pos, pierce);
                    flight::time_contacts(&mut self.events[first..], at);
                }
            }
        }
        for shot in projectiles {
            let travel = span(shot);
            if travel > 0.0 { self.advance_flight_defense(shot, travel, 0.0); }
        }
        //命中事件才消耗次数，飞行中被格挡、撞墙或目标先死亡都不扣。已毁炮台的编号不会转给补建蓝图。
        if !turret_hits.is_empty() {
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            let mut spent = Vec::new();
            for f in &mut self.furniture {
                if f.siege_is_turret && let Some(hits) = turret_hits.get(&f.id) {
                    f.ammo = f.ammo.saturating_sub(*hits);
                    if f.ammo == 0 && let Some(gizmo) = f.gizmo {
                        if gizmo.disposable {
                            spent.push(f.id);
                        } else if let Some(base) = gizmo.reload_base {
                            f.change_gizmo(self.resources.get(base), &self.resources);
                            self.ledger.mark_dirty();
                        }
                    }
                }
            }
            self.remove_spent_gizmos(spent);
        }
    }

    //命中时才读取射手的主手、职业和箭袋。射手离场或转为近战后，击中角色仍有火花，但不再造成伤害。
    fn projectile_power(&self, shooter: u32, attack: ProjectileAttack) -> Option<(f32, f32, Option<BuffKind>)> {
        match attack {
            ProjectileAttack::Skill { .. } => None,
            ProjectileAttack::Archer => {
                let c = &self.citizens[self.citizens.index_of(shooter)?];
                if self.ranged_weapon(c).is_some() {
                    return Some((self.attack_power(c), self.armor_pierce(c), None));
                }
                if c.job != JobId::Archer { return None; }
                let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.shooting_requires_career_chart").constants.archery.arrows;
                let status = c.equipped_arrow(rules).and_then(|(_, cmd, _)| match cmd.mode {
                    ArrowMode::Slow => Some(BuffKind::CrippledSlow),
                    ArrowMode::Fire => Some(BuffKind::FireArrowDot),
                    ArrowMode::Plain => None,
                });
                Some((self.attack_power(c), self.armor_pierce(c), status))
            }
            ProjectileAttack::Enemy { pierce } => {
                let m = &self.hostiles[self.hostiles.index_of(shooter)?];
                //动作和物种分别修正有效护甲，两个剩余比例相乘。
                let armor = (1.0 - pierce) * (1.0 - m.stats.pierce);
                Some((m.attack_power(), 1.0 - armor, None))
            }
            ProjectileAttack::Turret { damage } => Some((damage, 0.0, None)),
            ProjectileAttack::Gizmo { kind, quality, .. } => Some((
                self.resources.get(kind).meta.siege_gizmo.as_ref()?.damage
                    * self.resources.modifiers.for_item(kind).gizmo_damage[quality as usize - 1],
                0.0, None,
            )),
        }
    }
}
