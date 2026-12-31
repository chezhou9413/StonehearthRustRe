use sh_assets::i18n::ExpectText as _;
use super::flight;
use crate::building::{GizmoPhase, GizmoState};
use crate::combat::defense::{Defender, Response};
use crate::{CombatProjectile, GameWorld, HostileUnit, SimEvent};
use glam::{Quat, Vec3};
use sh_assets::vanilla::items::SiegeGizmoSpec;
use sh_assets::vanilla::jobs::FlightSpec;

mod status;

//齐射每支箭在设定仰角上下的随机偏转，让箭一出手就扇开。
const VOLLEY_ANGLE_SPREAD: f32 = 8.0;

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

    //炮台从发射点检查视线，陷阱按目标的实际体型检查近战距离；品质按比例放大射程/触发范围。
    fn gizmo_reaches(&self, pos: Vec3, spec: &SiegeGizmoSpec, m: &HostileUnit, range_mult: f32) -> bool {
        let feet = Vec3::from_array(m.pos);
        let delta = feet - pos;
        let range = spec.range * range_mult;
        if delta.length_squared() > range * range { return false; }
        if let Some(projectile) = &spec.projectile {
            let launch = projectile.flight;
            let yaw = delta.x.atan2(delta.z);
            let origin = flight::origin(launch, pos, yaw);
            self.gizmo_muzzle(pos, spec, launch, yaw).is_some_and(|muzzle| {
                //高抛齐射先从炮口向上飞，越过矮城垛凭的是起点上方的天空；这里改从发射原点（塔顶）看目标，
                //避免炮口比起点低一截时被自己面前的矮墙蹭掉视线。平射炮台仍从炮口检查，防止隔墙直射。
                let from = if spec.volley.is_some() { origin } else { muzzle };
                self.terrain.has_line_of_sight(from, feet + Vec3::Y * launch.height)
            })
        } else {
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.trap_needs_target_species");
            let radius = m.tuning(data).map_or(0.5, |def| def.moves.radius);
            delta.length_squared() <= (spec.trap_reach * range_mult + radius).powi(2)
        }
    }

    //只在新一轮出手前查附近敌人。保持当前目标时使用换人阈值，平分按稳定编号决定。
    fn gizmo_target(&self, pos: Vec3, state: GizmoState, spec: &SiegeGizmoSpec, nearby: &mut Vec<usize>, range_mult: f32) -> Option<u32> {
        if self.hostiles.is_empty() { return None; }
        let last = state.target;
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.commando_requires_combat_parameters").constants;
        self.spatial.hostiles.query_radius(pos, spec.range * range_mult, nearby);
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
            if self.gizmo_reaches(pos, spec, m, range_mult) {
                best = Some(m.id);
                top = score;
            }
        }
        best
    }

    //齐射瞄准点：按投石式高抛弹道的真实飞行时间给移动目标打提前量，箭出手后不再追踪。
    fn volley_aim(&self, target: crate::combat::CombatTarget, eye: Vec3, launch: FlightSpec,
        angle_deg: f32, gravity: f32, feet: Vec3) -> Vec3 {
        let base = feet + Vec3::Y * launch.height;
        let velocity = self.target_velocity(target);
        if velocity == Vec3::ZERO { return base; }
        let mut aim = base;
        for _ in 0..2 {
            let (_, defense) = flight::lob_high_arc(eye, aim, angle_deg, gravity);
            aim = base + velocity * defense.remaining;
        }
        aim
    }

    //落点散布：在散布半径的圆盘内取一点，越靠中心越密（半径按随机数平方）。
    //普通圆盘均匀分布时怪身体只占中心 1% 面积，30 支箭几乎全砸空地；平方分布让中心附近明显更密，
    //外圈依然能铺到半径边缘的敌人，最远落点仍在散布半径内。
    fn volley_scatter(&mut self, spread: f32) -> Vec3 {
        if spread <= 0.0 { return Vec3::ZERO; }
        let u = self.next_rand_f32();
        let radius = spread * u * u;
        let angle = std::f32::consts::TAU * self.next_rand_f32();
        Vec3::new(angle.cos() * radius, 0.0, angle.sin() * radius)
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
                            //齐射弹丸在发射时已经扣过弹药，不算在“最后一发还在飞”的保护里。
                            if matches!(shot.attack, crate::combat::ProjectileAttack::Gizmo { prepaid: false, .. }) {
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
                let range_mult = resources.modifiers.for_item(state.kind).gizmo_range[f.quality as usize - 1];
                let next = if f.ammo >= spec.ammo_per_round.max(1) { self.gizmo_target(pos, state, spec, &mut nearby, range_mult) } else { None };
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
            let target = self.hostiles.index_of(id).filter(|&j| {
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
                    //后面齐射要打乱落点（可变借用世界取随机数），这里先把家具字段拷成值。
                    let (owner, quality, shooter_id) = (f.owner, f.quality, f.id);
                    let target = crate::combat::CombatTarget::Monster(id);
                    let prepaid = spec.ammo_per_round > 0;
                    let attack = crate::combat::ProjectileAttack::Gizmo { kind: state.kind, owner, quality, prepaid };
                    if let Some(volley) = spec.volley {
                        //齐射：一轮动作同时抛出多枚抛物线弩矢，落点散布在以目标点为圆心、spread 为半径的圆盘内；
                        //每支箭还单独随机仰角，出手瞬间就朝不同方向扇开，不再先并成一股再散落。
                        //每枚箭单独走物理弹道，砸中谁算谁，出手时扣一发弹药。
                        let gravity = volley.gravity;
                        for _ in 0..volley.count {
                            let jitter = (self.next_rand_f32() * 2.0 - 1.0) * VOLLEY_ANGLE_SPREAD;
                            let angle = volley.angle_deg + jitter;
                            //每支箭的仰角不同、飞行时间也不同，提前量要按这支箭自己的仰角单独算，
                            //不然移动目标只按基准仰角打提前量，其余箭会整体偏到目标身后。
                            let aim_center = self.volley_aim(target, eye, launch, angle, gravity, feet);
                            let aim = aim_center + self.volley_scatter(volley.spread);
                            let (vel, defense) = flight::lob_high_arc(eye, aim, angle, gravity);
                            self.projectiles.push(CombatProjectile {
                                id: flight::launch(&mut self.next_entity_id, &mut self.events, eye, launched_at),
                                launched_at, pos: eye.to_array(), vel, defense, target,
                                attack: attack.clone(),
                                target_height: launch.height, kind: launch.kind, shooter_id,
                                rules: sh_assets::modifiers::Shot {
                                    mode: sh_assets::modifiers::Trajectory::High, gravity, angle_deg: angle, ..launch.rules
                                }, pierced: Vec::new(),
                            });
                        }
                    } else {
                        let velocity = if launch.rules.lead { self.target_velocity(target) } else { Vec3::ZERO };
                        let (vel, defense) = flight::aim_at(launch, eye, feet, velocity);
                        self.projectiles.push(CombatProjectile {
                            id: flight::launch(&mut self.next_entity_id, &mut self.events, eye, launched_at),
                            launched_at, pos: eye.to_array(), vel, defense, target,
                            attack, target_height: launch.height, kind: launch.kind, shooter_id,
                            rules: launch.rules, pierced: Vec::new(),
                        });
                    }
                    if prepaid {
                        let f = &mut self.furniture[index];
                        f.ammo -= spec.ammo_per_round;
                        self.rev_world_state = self.rev_world_state.wrapping_add(1);
                        if f.ammo < spec.ammo_per_round {
                            if state.disposable {
                                spent.push(f.id);
                                continue;
                            }
                            if let Some(base) = state.reload_base {
                                f.change_gizmo(resources.get(base), &resources);
                                self.ledger.mark_dirty();
                                continue;
                            }
                        }
                    }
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
            if let Some(id) = repairer && let Some(i) = self.citizen_index_if(id, |c| matches!(c.task, crate::CitizenTask::RepairSiege { furniture_id, .. }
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
        if let Some(j) = state.target.and_then(|id| self.hostiles.index_of(id)) {
            self.stun_trap_target(j, (dt - elapsed).max(0.0));
        }
        true
    }

    //蜷缩和已有的硬直不能被打断。泰坦本体和触手由剧情动作控制。
    pub(crate) fn stun_trap_target(&mut self, j: usize, offset: f32) {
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
        //模组远程怪物与本体射手一样保留已经消耗的冷却，硬直后不能立刻连射。
        let mod_ranged = m.template.as_deref().is_some_and(|key| key.starts_with("mod/"))
            && m.tuning(data).and_then(|def| def.moves.ranged(m.id)).is_some();
        let m = &mut self.hostiles[j];
        //放弃未完成的近战收势，保留技能、射击和治疗各自已经消耗的冷却。
        if m.attack_anim_timer > 0.0 && !m.defending() && !m.casting_heal() && !m.kind.is_ranged() && !mod_ranged {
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
        let quality = self.furniture[index].quality;
        let damage_mult = self.resources.modifiers.for_item(kind).gizmo_damage[quality as usize - 1];
        self.furniture[index].ammo -= 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let damage = if spec.damage > 0.0 {
            self.damage_after_armor(spec.damage * damage_mult, self.hostiles[j].armor, None)
        } else { 0.0 };
        self.monster_hit(j, source, sh_assets::native::abi::HIT_OTHER, damage);
        let pos = self.hostiles[j].pos.into();
        self.events.push(SimEvent::Combat(crate::CombatEffect::TrapTrigger { pos }));
        self.gizmo_statuses(j, self.furniture[index].owner, source, kind);
        self.enemy_panic_on_hit(j, source);
    }
}
