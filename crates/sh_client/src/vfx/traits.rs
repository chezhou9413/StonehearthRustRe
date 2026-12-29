use glam::{Mat4, Vec3};

use crate::citizen_models::CitizenVisualKey;
use crate::model_cache::{CitizenRigKind, ModelCache};
use crate::motion::{Pose, RenderMotion};
use super::ParticleSystem;

//常驻状态挂在头部，施法轨道分别跟随主手、副手和怀中的召唤石。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum CitizenEffect {
    Unit(usize),
    Beard,
    Furious,
    Guest(u16),
    Summon(usize),
    Burning,
    Weapon(sh_sim::ResourceId),
    Teleport,
    LightFire,
    Spin,
    PowerSpike,
    ShieldBlock,
    Parry,
    CorruptCast { backhand: bool, hand: usize },
    EntlingMageAttack { backhand: bool },
    EntlingMageFire,
    OgreStomp,
    OgreSpin,
    ZillaFire,
    WolfBreath,
    CorruptWolfBreath,
    TentacleGrab,
    TentacleHold,
    Event,
    EnemyHealed,
    ClericCast(usize),
    Receiving,
    Expression(sh_sim::AnimState),
    Cast(usize),
    GeomancerWork(usize),
    Craft { action: usize, group: usize, cycle: u32 },
    Hammer { smith: bool, cycle: u32 },
}

//即使短促的火花已播完，也保留本轮动作的记录，直到换单、重播或动作结束。
pub(super) struct Anchor {
    bone: Mat4,
    elapsed: f32,
    batch: Option<(u32, u32)>,
    fresh: bool,
    seen: bool,
}

impl ParticleSystem {
    //跟随插值后的骨骼姿态移动发射点，施法被打断或状态消失时停止发射。
    pub fn track_actor_effects(
        &mut self, models: &ModelCache, motion: &RenderMotion, world: &sh_sim::GameWorld, dt: f32,
    ) {
        let citizens = &world.citizens;
        self.effect_lights.clear();
        let anchors = &mut self.citizen_anchors;
        let mut bind = |id: u32, kind: CitizenEffect, bone: Mat4, elapsed: f32| {
            let batch = match kind {
                CitizenEffect::Hammer { .. } | CitizenEffect::GeomancerWork(_) | CitizenEffect::Craft { .. } => motion.craft_batch(id),
                _ => None,
            };
            let fresh = anchors.get(&(id, kind)).is_none_or(|old| {
                batch != old.batch || elapsed + 1e-4 < old.elapsed
            });
            anchors.insert((id, kind), Anchor { bone, elapsed, batch, fresh, seen: true });
        };
        for c in citizens {
            //访客状态的循环粒子跟随居民脚底，状态结束后停止发射。
            if !self.effects.guest_effects.is_empty() {
                for (id, _, _) in c.buffs.guest_effects(&world.resources) {
                    if self.effects.guest_effects.contains_key(&id) {
                        let pose = motion.sample(c.id, Pose::citizen(c));
                        bind(c.id, CitizenEffect::Guest(id), Mat4::from_translation(pose.pos), 0.0);
                    }
                }
            }
            let furious = c.buffs.furious_elapsed(&world.resources);
            if matches!(c.task, sh_sim::CitizenTask::Teleport { .. }) {
                bind(c.id, CitizenEffect::Teleport, Mat4::from_translation(c.pos), c.anim_time);
            }
            let casting = c.anim_state == sh_sim::AnimState::CastGeomancer;
            let healing = c.anim_state == sh_sim::AnimState::ClericCast
                && matches!(c.task, sh_sim::CitizenTask::ClericCare { casting: true, .. });
            //跳起、横扫与招架轨道以角色脚底和朝向为基准。
            let ground = match c.anim_state {
                sh_sim::AnimState::LightFire => Some(CitizenEffect::LightFire),
                sh_sim::AnimState::MeleeSpin => Some(CitizenEffect::Spin),
                sh_sim::AnimState::PowerSpike => Some(CitizenEffect::PowerSpike),
                sh_sim::AnimState::Parry => Some(CitizenEffect::Parry),
                _ => None,
            };
            if let Some(kind) = ground {
                let pose = motion.sample(c.id, Pose::citizen(c));
                if pose.anim_state == c.anim_state {
                    let facing = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw + std::f32::consts::PI);
                    bind(c.id, kind, facing, pose.anim_time);
                }
            }
            let block = c.anim_state == sh_sim::AnimState::ShieldBlock;
            let working = motion.craft_batch(c.id).is_some();
            //工坊动作随人物循环，工地扬尘由每次落锤的模拟事件触发。
            let hammer = working && c.anim_state == sh_sim::AnimState::Work;
            let geomancer = working && c.anim_state == sh_sim::AnimState::GeomancerWork;
            let expression = self.effects.expressions.contains_key(&c.anim_state);
            let weapon = c.gear.slot(sh_sim::GearSlot::MainHand).filter(|item| {
                self.effects.held_effects.contains_key(&item.resource)
                    && models.equipment_mesh(&item.equipped_qb, 0).is_some()
            });
            if weapon.is_none() && !block && !working && !casting && !healing && furious.is_none() && !expression
                && !c.has_trait_uri("stonehearth:traits:magnificent_beard") { continue; }
            let key = CitizenVisualKey::from_citizen(world, c);
            let rig = CitizenRigKind::for_model(key);
            let scale = models.citizen_variant_map.get(&key).map_or(0.1, |&idx| models.citizen_templates[idx].render_scale);
            let pose = motion.sample(c.id, Pose::citizen(c)).styled(world, c);
            let entity = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            let sample = |name| {
                let bone = models.sample_citizen_part_matrix_for(rig, &pose, entity, name);
                let (_, rotation, position) = bone.to_scale_rotation_translation();
                Mat4::from_rotation_translation(rotation, position)
            };
            //换动作时不重启武器的循环效果，收起或换掉武器后移除挂点和光源。
            if let Some(item) = weapon {
                let carrying = c.carrying_reserve.is_some() || c.displayed_item(&world.resources, pose.anim_time).is_some();
                if crate::citizen_models::weapons_drawn(c, pose.anim_state, carrying)
                    && !world.campaigns.titan.tentacles.iter().any(|t| t.captive() == Some(c.id)) {
                    bind(c.id, CitizenEffect::Weapon(item.resource), sample("mainHand"), 0.0);
                }
            }
            //格挡火花挂在左臂骨骼，随盾牌动作轨迹移动。
            if block && pose.anim_state == c.anim_state {
                bind(c.id, CitizenEffect::ShieldBlock, sample("leftArm"), pose.anim_time);
            }
            let show_expression = expression && pose.anim_state == c.anim_state;
            if show_expression || furious.is_some() {
                //表情、怒气火焰和灯光的偏移以骨骼模型为单位，保留人物缩放和转头姿态。
                let head = models.sample_citizen_part_matrix_for(rig, &pose, entity, "head");
                if show_expression { bind(c.id, CitizenEffect::Expression(c.anim_state), head, pose.anim_time); }
                if let Some(elapsed) = furious { bind(c.id, CitizenEffect::Furious, head, elapsed); }
            }
            if key.epic_beard { bind(c.id, CitizenEffect::Beard, sample("head"), 0.0); }
            if let Some(action) = models.crafts.index(motion.craft_recipe(c.id), rig) {
                let groups = &self.effects.craft[action];
                if !groups.is_empty() {
                    let clip = models.crafts.entries[action].as_ref();
                    let age = crate::motion::craft_age(c, pose.anim_time);
                    let (cycle, phase) = clip.cycle(rig == CitizenRigKind::HumanFemale, age);
                    let local = models.citizen_bones(rig, &pose, None, Some((clip, age)));
                    for (group, (bone, _)) in groups.iter().enumerate() {
                        let mat = bone.as_ref().map_or(entity, |bone| entity * local(bone));
                        let (_, rotation, pos) = mat.to_scale_rotation_translation();
                        bind(c.id, CitizenEffect::Craft { action, group, cycle }, Mat4::from_rotation_translation(rotation, pos), phase);
                    }
                }
            } else if hammer {
                //普通锤击的尘土落在人物前方，锻造火花跟随主手，每轮动作只开一组发射器。
                let smith = c.held_tool == Some(sh_sim::HeldTool::BlacksmithHammer);
                let period = models.hammer_period(rig);
                let cycle = (pose.anim_time / period) as u32;
                let phase = crate::motion::craft_age(c, pose.anim_time.rem_euclid(period));
                let anchor = if smith {
                    sample("mainHand")
                } else {
                    Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw + std::f32::consts::PI)
                };
                bind(c.id, CitizenEffect::Hammer { smith, cycle }, anchor, phase);
            }
            if geomancer {
                for (index, bone) in ["mainHand", "offHand"].into_iter().enumerate() {
                    bind(c.id, CitizenEffect::GeomancerWork(index), sample(bone), pose.anim_time);
                }
            }
            if casting {
                for (index, bone) in ["mainHand", "offHand", "carry"].into_iter().enumerate() {
                    bind(c.id, CitizenEffect::Cast(index), sample(bone), pose.anim_time);
                }
            }
            if healing && pose.anim_state == c.anim_state {
                for (index, bone) in ["mainHand", "offHand"].into_iter().enumerate() {
                    bind(c.id, CitizenEffect::ClericCast(index), sample(bone), pose.anim_time);
                }
                //受术者在生效时切换为恢复特效，施法者双手继续收势。按牧师编号隔离交接时的发射器。
                if let Some(patient_id) = c.pending_cleric_patient(&world.resources)
                    && let Some(pos) = motion.citizen_position(citizens, patient_id) {
                    bind(c.id, CitizenEffect::Receiving, Mat4::from_translation(pos), pose.anim_time);
                }
            }
        }
        //抓取和持续束缚的轨道不同。死亡、放开或居民倒地后立即撤下发射点。
        if !world.campaigns.titan.tentacles.is_empty() && let Some(data) = &world.resources.vanilla {
            let now = motion.display_time(world.sim_time);
            for t in &world.campaigns.titan.tentacles {
                if t.held(now, &data.tentacles).is_none() { continue; }
                let Some(frame) = models.tentacle_frame(t, &data.tentacles, now) else { continue };
                let effect = if frame.looping { CitizenEffect::TentacleHold } else { CitizenEffect::TentacleGrab };
                bind(t.unit, effect, frame.bone("carry"), frame.elapsed);
            }
        }
        //敌方攻击、施法和防御使用各自骨架的挂点和动作时间。
        for m in &world.hostiles {
            let entling_mage = m.kind == sh_sim::MonsterKind::EntlingMage;
            if m.hp <= 0.0 || (!entling_mage && m.melee_pose.is_none()) || !world.hostile_in_view(m) { continue; }
            let truce = world.hostile_at_truce(m);
            let pose = if entling_mage || (!truce && m.melee_pose.is_some()) {
                Some(motion.sample(m.id, Pose::hostile(m)))
            } else { None };
            if entling_mage && let Some(pose) = pose {
                let base = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw);
                bind(m.id, CitizenEffect::EntlingMageFire, base, 0.0);
            }
            if truce { continue; }
            let Some((state, _)) = m.melee_pose else { continue };
            if let Some(&slot) = m.template_key().and_then(|id| self.effects.enemy_fx.get(id)).and_then(|map| map.get(&state))
                && let Some(pose) = pose.filter(|p| p.anim_state == state) {
                let base = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw);
                let anchor = if let Some(bone) = self.effects.unit_fx[slot].0.as_deref() {
                    let Some(rig) = models.rigged_creature(world.hostile_model(m)) else { continue; };
                    let Some(clip) = rig.melee.get(&state) else { continue; };
                    let root = base * Mat4::from_scale(Vec3::splat(world.hostile_scale(m)));
                    rig.sample_clip(root, bone, clip, pose.anim_time, false)
                } else { base };
                bind(m.id, CitizenEffect::Unit(slot), anchor * Mat4::from_rotation_y(std::f32::consts::PI), pose.anim_time);
                continue;
            }
            let corrupt = m.kind == sh_sim::MonsterKind::CorruptHearthling
                && matches!(state, sh_sim::AnimState::MeleeSwing | sh_sim::AnimState::MeleeBackhand);
            let flame = entling_mage
                && matches!(state, sh_sim::AnimState::MeleeSwing | sh_sim::AnimState::MeleeBackhand);
            let healing = state == sh_sim::AnimState::ClericCast;
            let breath = match (m.kind, state) {
                (sh_sim::MonsterKind::WolfSkeleton, sh_sim::AnimState::MeleeSwing) => Some(CitizenEffect::WolfBreath),
                (sh_sim::MonsterKind::CorruptWolf, sh_sim::AnimState::MeleeSwing) => Some(CitizenEffect::CorruptWolfBreath),
                _ => None,
            };
            let ground = match state {
                sh_sim::AnimState::Parry => Some(CitizenEffect::Parry),
                sh_sim::AnimState::OgreStomp => Some(CitizenEffect::OgreStomp),
                sh_sim::AnimState::MeleeSpin => Some(CitizenEffect::OgreSpin),
                sh_sim::AnimState::MonsterCast => Some(CitizenEffect::ZillaFire),
                _ => None,
            };
            if ground.is_none() && !state.is_defense() && !corrupt && !flame && !healing && breath.is_none() { continue; }
            let Some(pose) = pose else { continue };
            if pose.anim_state != state { continue; }
            let base = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw);
            //发射器朝负 Z，怪物行进方向在模型空间为正 Z。
            let facing = Mat4::from_rotation_y(std::f32::consts::PI);
            if let Some(kind) = ground {
                bind(m.id, kind, base * facing, pose.anim_time);
            } else if (pose.anim_state == sh_sim::AnimState::ShieldBlock || corrupt || flame || healing || breath.is_some())
                && let Some(model) = models.rigged_creature(world.hostile_model(m))
                && let Some(clip) = model.melee.get(&pose.anim_state)
            {
                let root = base * Mat4::from_scale(Vec3::splat(world.hostile_scale(m)));
                let sample = |bone| {
                    let mat = model.sample_clip(root, bone, clip, pose.anim_time, false);
                    let (_, rotation, pos) = mat.to_scale_rotation_translation();
                    Mat4::from_rotation_translation(rotation, pos)
                };
                if pose.anim_state == sh_sim::AnimState::ShieldBlock {
                    bind(m.id, CitizenEffect::ShieldBlock, sample("leftArm"), pose.anim_time);
                } else if healing {
                    for (hand, bone) in ["mainHand", "offHand"].into_iter().enumerate() {
                        bind(m.id, CitizenEffect::ClericCast(hand), sample(bone), pose.anim_time);
                    }
                    if let Some(id) = m.healing_target && let Some(pos) = motion.hostile_position(&world.hostiles, id) {
                        bind(m.id, CitizenEffect::Receiving, Mat4::from_translation(pos), pose.anim_time);
                    }
                } else if corrupt {
                    let backhand = pose.anim_state == sh_sim::AnimState::MeleeBackhand;
                    for (hand, bone) in ["mainHand", "offHand"].into_iter().enumerate() {
                        bind(m.id, CitizenEffect::CorruptCast { backhand, hand }, sample(bone), pose.anim_time);
                    }
                } else if let Some(effect) = breath {
                    bind(m.id, effect, sample("head") * facing, pose.anim_time);
                } else if flame {
                    let backhand = pose.anim_state == sh_sim::AnimState::MeleeBackhand;
                    bind(m.id, CitizenEffect::EntlingMageAttack { backhand }, sample("head"), pose.anim_time);
                }
            }
        }
        //召唤物在同一个挂点播放入场粒子和持续的灵光。
        if !self.effects.pet_fx.is_empty() {
            for w in &world.wild_critters {
                let sh_sim::CritterKind::Modded(index) = w.kind else { continue };
                let Some(&slot) = self.effects.pet_fx.get(&index) else { continue };
                let Some(a) = w.pet_combat().and_then(|p| p.attack_anim.as_ref()) else { continue };
                if !world.terrain_visible(Vec3::from_array(w.pos)) { continue; }
                let pose = motion.sample(w.id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving));
                let base = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw);
                let elapsed = (a.duration - a.remaining).max(0.0);
                let anchor = if let Some(bone) = self.effects.unit_fx[slot].0.as_deref() {
                    let Some(rig) = models.rigged_creature(w.qb_path(world)) else { continue };
                    let Some(clip) = rig.melee.get(&a.state).or(rig.anim_attack.as_ref()) else { continue };
                    let root = base * Mat4::from_scale(Vec3::splat(w.kind.render_scale(&world.resources, w.growth_left)));
                    rig.sample_clip(root, bone, clip, elapsed / a.duration * clip.duration_sec(), false)
                } else { base };
                bind(w.id, CitizenEffect::Unit(slot), anchor * Mat4::from_rotation_y(std::f32::consts::PI), elapsed);
            }
        }
        if !self.effects.summons.is_empty() {
            for w in &world.wild_critters {
                let Some((slot, elapsed)) = w.summon_effect(world) else { continue };
                let pose = motion.sample(w.id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving));
                bind(w.id, CitizenEffect::Summon(slot), Mat4::from_translation(pose.pos), elapsed);
            }
        }
        //灼烧跟随受影响的实体。状态结束或实体离场时，粒子与灯光一起脱离。
        for &(id, pos, age) in motion.burning_hostiles.iter().chain(&motion.burning_wildlife) {
            bind(id, CitizenEffect::Burning, Mat4::from_translation(pos), age);
        }
        //人物编号和挂点类型直接定位本帧姿态，避免逐个发射器遍历全部挂点。
        anchors.retain(|_, anchor| std::mem::take(&mut anchor.seen));
        self.active_emitters.retain_mut(|em| {
            let Some((id, kind, offset, rotation)) = em.anchor else { return true };
            //升级与治疗完成只触发一次，此后跟随角色移动，轨道到期自动结束。
            if kind == CitizenEffect::Event {
                let Some(pos) = motion.citizen_position(citizens, id) else { return false };
                em.origin = pos + offset;
                return true;
            }
            if kind == CitizenEffect::EnemyHealed {
                let Some(pos) = motion.hostile_position(&world.hostiles, id) else { return false };
                em.origin = pos + offset;
                return true;
            }
            let Some(anchor) = anchors.get(&(id, kind)) else { return false };
            if anchor.fresh { return false; }
            let bone = anchor.bone;
            em.origin = bone.transform_point3(offset);
            em.rotation = bone.to_scale_rotation_translation().1 * rotation;
            true
        });
        for (&(id, kind), anchor) in anchors.iter() {
            let bone = anchor.bone;
            let tracks = match kind {
                CitizenEffect::Event | CitizenEffect::EnemyHealed => continue,
                CitizenEffect::ClericCast(i) => &self.effects.cleric_cast[i],
                CitizenEffect::Receiving => &self.effects.receiving,
                CitizenEffect::Expression(action) => &self.effects.expressions[&action],
                CitizenEffect::Beard => &self.effects.beard,
                CitizenEffect::Furious => &self.effects.furious,
                CitizenEffect::Guest(index) => &self.effects.guest_effects[&index],
                CitizenEffect::Unit(slot) => &self.effects.unit_fx[slot].1,
                CitizenEffect::Summon(slot) => &self.effects.summons[&slot],
                CitizenEffect::Burning => &self.effects.burning,
                CitizenEffect::Weapon(resource) => &self.effects.held_effects[&resource],
                CitizenEffect::Teleport => &self.effects.teleport,
                CitizenEffect::LightFire => &self.effects.light_fire,
                CitizenEffect::Spin => &self.effects.spin,
                CitizenEffect::PowerSpike => &self.effects.power_spike,
                CitizenEffect::ShieldBlock => &self.effects.shield_block,
                CitizenEffect::Parry => &self.effects.parry,
                CitizenEffect::CorruptCast { backhand, hand } => &self.effects.corrupt_cast[usize::from(backhand)][hand],
                CitizenEffect::EntlingMageAttack { backhand } => &self.effects.entling_mage_attack[usize::from(backhand)],
                CitizenEffect::EntlingMageFire => &self.effects.firepit,
                CitizenEffect::OgreStomp => &self.effects.ogre_stomp,
                CitizenEffect::OgreSpin => &self.effects.ogre_spin,
                CitizenEffect::ZillaFire => &self.effects.zilla_fire,
                CitizenEffect::WolfBreath => &self.effects.wolf_breath,
                CitizenEffect::CorruptWolfBreath => &self.effects.corrupt_wolf_breath,
                CitizenEffect::TentacleGrab => &self.effects.tentacle_close,
                CitizenEffect::TentacleHold => &self.effects.tentacle_hold,
                CitizenEffect::Cast(i) => &self.effects.cast[i],
                CitizenEffect::GeomancerWork(i) => &self.effects.geomancer_work[i],
                CitizenEffect::Craft { action, group, .. } => &self.effects.craft[action][group].1,
                CitizenEffect::Hammer { smith, .. } => &self.effects.hammer[usize::from(smith)],
            };
            if anchor.fresh {
                tracks.attach_bone(&mut self.active_emitters, id, kind, bone, anchor.elapsed - dt, &self.defs);
            }
            for light in &tracks.lights {
                self.effect_lights.push(light.on_bone(bone, id, anchor.elapsed));
            }
        }
    }
}
