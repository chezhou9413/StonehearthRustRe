use sh_assets::i18n::ExpectText as _;
use super::flight;
use crate::building::{GizmoPhase, GizmoState};
use crate::combat::defense::{Defender, Response};
use crate::{CombatProjectile, GameWorld, HostileUnit, SimEvent};
use glam::{Quat, Vec3};
use sh_assets::vanilla::items::SiegeGizmoSpec;
use sh_assets::vanilla::jobs::FlightSpec;

mod status;

impl GameWorld {
    //从武器定义的起点检查到弹药挂点，炮口伸进墙体时不能越墙出膛。
    fn gizmo_muzzle(&self, pos: Vec3, spec: &SiegeGizmoSpec, launch: FlightSpec, yaw: f32) -> Option<Vec3> {
        let eye = flight::origin(launch, pos, yaw);
        let Some(offset) = spec.release_offset else { return Some(eye) };
        let muzzle = pos + Quat::from_rotation_y(yaw) * Vec3::from_array(offset);
        let delta = muzzle - eye;
        if let Some(dir) = delta.try_normalize()
            && self.terrain.raycast_solid(eye, dir, delta.length()).is_some()
        {
            return None;
        }
        Some(muzzle)
    }

    //炮台从发射点检查视线，陷阱按目标的实际体型检查近战距离。
    fn gizmo_reaches(&self, pos: Vec3, spec: &SiegeGizmoSpec, m: &HostileUnit) -> bool {
        let feet = Vec3::from_array(m.pos);
        let delta = feet - pos;
        if delta.length_squared() > spec.range * spec.range { return false; }
        if let Some(projectile) = &spec.projectile {
            let launch = projectile.flight;
            self.gizmo_muzzle(pos, spec, launch, delta.x.atan2(delta.z))
                .is_some_and(|eye| self.terrain.has_line_of_sight(eye, feet + Vec3::Y * launch.height))
        } else {
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.trap_needs_target_species");
            let radius = m.tuning(data).map_or(0.5, |def| def.moves.radius);
            delta.length_squared() <= (spec.trap_reach + radius).powi(2)
        }
    }

    //只在新一轮出手前查附近敌人。保持当前目标时使用换人阈值，平分按稳定编号决定。
    fn gizmo_target(&self, pos: Vec3, state: GizmoState, spec: &SiegeGizmoSpec, nearby: &mut Vec<usize>) -> Option<u32> {
        if self.hostiles.is_empty() { return None; }
        let last = state.target;
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.commando_requires_combat_parameters").constants;
        self.spatial.hostiles.query_radius(pos, spec.range, nearby);
        let mut best = None;
        let mut top = rules.battle.min_menace;
        for &j in nearby.iter() {
            let m = &self.hostiles[j];
            if m.hp <= 0.0 || self.gizmo_excludes(m, state.kind, spec) { continue; }
            let distance = pos.floor().distance_squared(Vec3::from_array(m.pos).floor());
            let mut score = m.target_score(self.spatial.battle_menace[j], distance, rules.melee.focus_max);
            if score <= rules.battle.min_menace { continue; }
            if last == Some(m.id) { score *= rules.melee.player_threshold; }
            if score < top || (score == top && best.is_some_and(|id|
                last == Some(m.id) || (last != Some(id) && id <= m.id))) { continue; }
            if self.gizmo_reaches(pos, spec, m) {
                best = Some(m.id);
                top = score;
            }
        }
        best
    }

    //机关冷却从动作开始时计时，动画播完且冷却结束才能开始下一轮。
    pub(super) fn step_gizmo_actions(&mut self, dt: f32) {
        let resources = self.resources.clone();
        let mut nearby = Vec::new();
        let mut spent = Vec::new();
        let mut flying = None;
        let now = self.sim_time;
        for index in 0..self.furniture.len() {
            let f = &self.furniture[index];
            if let Some(ward) = f.titan_ward {
                if f.built && f.hp > 0.0 && ward.next_pulse.is_none_or(|next| now >= next) {
                    let spec = resources.get(ward.kind).meta.titan_ward.as_deref().expect_text("sim.world_gameplay.deployed_boundary_defined_halo");
                    self.step_titan_ward(index, spec);
                }
                continue;
            }
            let Some(mut state) = f.gizmo else { continue };
            if !f.built || f.hp <= 0.0 || f.should_restock {
                if state.started.is_some() { self.reset_gizmo(index, state); }
                continue;
            }
            if state.started.is_none() && (self.hostiles.is_empty() || f.ammo == 0) { continue; }
            let meta = &resources.get(state.kind).meta;
            let spec = meta.siege_gizmo.as_ref().expect_text("sim.world_gameplay.organ_missing_action_definition");
            let pos = if spec.slot.is_turret {
                meta.furniture.as_ref().expect_text("sim.world_gameplay.cannon_lacks_information_placement").fixture_position(f.pos, f.yaw)
            } else { f.pos };
            let mut repairer = None;
            let mut pending = 0;
            if state.phase == GizmoPhase::Closing {
                if !self.finish_clamp(&mut state, spec, dt) { continue; }
                self.furniture[index].gizmo = Some(state);
            }
            let f = &self.furniture[index];
            if state.phase == GizmoPhase::Cooldown && state.started.is_some_and(|t| now - t >= spec.duration.max(spec.cooldown)) {
                //同一步内只清点一次在途弹药。上一发未决时，不能重复使用最后一次射击机会。
                pending = if spec.slot.is_turret && !self.projectiles.is_empty() {
                    let shots = flying.get_or_insert_with(|| {
                        let mut shots = crate::nav::FastIdMap::<u32>::default();
                        for shot in &self.projectiles {
                            if matches!(shot.attack, crate::combat::ProjectileAttack::Gizmo { .. }) {
                                *shots.entry(shot.shooter_id).or_default() += 1;
                            }
                        }
                        shots
                    });
                    shots.get(&f.id).copied().unwrap_or_default()
                } else { 0 };
                if pending > 0 && pending >= f.ammo { continue; }
                state.started = None;
            }
            if state.started.is_none() {
                let next = if f.ammo > 0 { self.gizmo_target(pos, state, spec, &mut nearby) } else { None };
                let Some(target) = next else {
                    if pending == 0 && f.gizmo.is_some_and(|g| g.started.is_some()) { self.reset_gizmo(index, state); }
                    continue;
                };
                state.started = Some(now);
                state.target = Some(target);
                state.phase = GizmoPhase::Ready;
                state.response = if spec.slot.is_turret { Response::None } else { Response::Incoming };
                repairer = f.reserved_by;
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.events.push(SimEvent::GizmoAction { kind: state.kind, pos, yaw: f.yaw });
            }
            if state.phase != GizmoPhase::Ready { continue; }
            let id = state.target.expect_text("sim.world_gameplay.we_ve_got_lock_target");
            //起手时已检查射程，合拢途中离开触发圈也会结算，飞行途中的遮挡由弹道处理。
            let target = self.spatial.battle_hostiles.get(id).filter(|&j| {
                let m = &self.hostiles[j];
                m.hp > 0.0 && !self.hostile_at_truce(m)
            });
            let Some(j) = target else {
                state.target = None;
                state.phase = GizmoPhase::Cooldown;
                state.response = Response::None;
                self.furniture[index].gizmo = Some(state);
                continue;
            };
            let started = state.started.expect_text("sim.world_gameplay.we_re_move");
            let age = now - started;
            let launched_at = started + spec.trigger;
            let remaining = launched_at - now;
            let feet = Vec3::from_array(self.hostiles[j].pos);
            if let Some(projectile) = &spec.projectile {
                let launch = projectile.flight;
                let delta = feet - pos;
                state.yaw = delta.x.atan2(delta.z);
                if remaining <= 0.0 && let Some(eye) = self.gizmo_muzzle(pos, spec, launch, state.yaw) {
                    let (vel, defense) = flight::aim(launch, eye, feet);
                    self.projectiles.push(CombatProjectile {
                        id: flight::launch(&mut self.next_entity_id, &mut self.events, eye, launched_at),
                        launched_at, pos: eye.to_array(), vel, defense, target: crate::combat::CombatTarget::Monster(id),
                        attack: crate::combat::ProjectileAttack::Gizmo { kind: state.kind, owner: f.owner },
                        target_height: launch.height, kind: launch.kind, shooter_id: f.id,
                    });
                }
            } else {
                self.advance_response(Defender::Enemy(j), pos, remaining, dt.min(age), dt, &mut state.response);
                if remaining <= 0.0 && !self.defended(Defender::Enemy(j), state.response, feet + Vec3::Y * 1.1) {
                    self.trigger_trap(index, j, state.kind, spec);
                    if state.disposable && self.furniture[index].ammo == 0 {
                        //耗尽后不会再播放合拢收势，接触时直接结算原本在收势结束时触发的硬直。
                        self.stun_trap_target(j, (dt + remaining).max(0.0));
                        spent.push(self.furniture[index].id);
                        continue;
                    }
                }
            }
            if remaining <= 0.0 {
                state.response = Response::None;
                state.phase = if spec.slot.is_turret { GizmoPhase::Cooldown } else { GizmoPhase::Closing };
                //低帧率下一步可能同时跨过接触和收势。
                if state.phase == GizmoPhase::Closing { self.finish_clamp(&mut state, spec, dt); }
            }
            self.furniture[index].gizmo = Some(state);
            //机关重新接敌时立即撤销在途维修，不干涉安装和搬运预约。
            if let Some(id) = repairer && let Some(i) = self.citizens.iter().position(|c| c.id == id
                && matches!(c.task, crate::CitizenTask::RepairSiege { furniture_id, .. }
                    if furniture_id == self.furniture[index].id)) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
        self.remove_spent_gizmos(spent);
    }

    //退出交战时撤销瞄准和防御预约，恢复玩家摆放时的角度。
    fn reset_gizmo(&mut self, index: usize, mut state: GizmoState) {
        let f = &mut self.furniture[index];
        state.target = None;
        state.started = None;
        state.yaw = f.yaw;
        state.phase = GizmoPhase::Ready;
        state.response = Response::None;
        f.gizmo = Some(state);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.request_repair(index);
    }

    //夹击结束时对原目标结算强制受击，格挡只影响此前的接触伤害。
    fn finish_clamp(&mut self, state: &mut GizmoState, spec: &SiegeGizmoSpec, dt: f32) -> bool {
        let elapsed = self.sim_time - state.started.expect_text("sim.world_gameplay.we_re_starting_trap") - spec.duration;
        if elapsed < 0.0 { return false; }
        state.phase = GizmoPhase::Cooldown;
        if let Some(j) = state.target.and_then(|id| self.spatial.battle_hostiles.get(id)) {
            self.stun_trap_target(j, (dt - elapsed).max(0.0));
        }
        true
    }

    //蜷缩和已有的硬直不能被打断。泰坦本体和触手由剧情动作控制。
    pub(super) fn stun_trap_target(&mut self, j: usize, offset: f32) {
        let m = &self.hostiles[j];
        if m.hp <= 0.0 || m.hit_stunned() || m.panic.is_some_and(|p| p.destination.is_none())
            || m.kind == crate::MonsterKind::TitanGary || m.kind.is_tentacle() || self.hostile_at_truce(m) {
            return;
        }
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.trap_requires_rules_engagement");
        let rules = &data.constants.melee;
        let duration = match m.tuning(data).map(|def| &def.moves) {
            Some(moves) if moves.rig_table.is_some() => moves.hit_stun.as_ref().map(|clip| clip.end),
            _ => m.kind.rig_duration(rules.human_hit_stun.end, rules.goblin_hit_stun.end, rules.hit_stun_fallback),
        }.unwrap_or(rules.hit_stun_fallback);
        let m = &mut self.hostiles[j];
        //放弃未完成的近战收势，保留技能、射击和治疗各自已经消耗的冷却。
        if m.attack_anim_timer > 0.0 && !m.defending() && !m.casting_heal() && !m.kind.is_ranged() {
            m.attack_cd = 0.0;
        }
        m.cancel_aim();
        m.melee_sound = None;
        m.healing_target = None;
        m.panic = None;
        m.moving = false;
        m.path.clear();
        m.repath_timer = 0.0;
        m.melee_pose = Some((crate::AnimState::CombatHit, duration));
        //本步稍后会给所有敌人减去完整步长，这里补回受击前的时间。
        m.attack_anim_timer = duration + offset;
        self.events.push(SimEvent::Combat(crate::CombatEffect::body_impact(Vec3::from_array(m.pos))));
    }

    //只有成功夹住目标才会消耗使用次数。护甲抵消伤害时仍可附加减速。
    fn trigger_trap(&mut self, index: usize, j: usize, kind: crate::ResourceId, spec: &SiegeGizmoSpec) {
        let source = self.furniture[index].id;
        self.furniture[index].ammo -= 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let damage = if spec.damage > 0.0 {
            self.damage_after_armor(spec.damage, self.hostiles[j].armor, None)
        } else { 0.0 };
        let target = &mut self.hostiles[j];
        target.hp -= damage * target.buffs.trap_damage_multiplier();
        self.events.push(SimEvent::Combat(crate::CombatEffect::TrapTrigger { pos: target.pos.into() }));
        if target.hp <= 0.0 {
            target.defeated_by = Some(source);
        }
        self.gizmo_statuses(j, self.furniture[index].owner, source, kind);
        self.enemy_panic_on_hit(j, source);
    }
}
