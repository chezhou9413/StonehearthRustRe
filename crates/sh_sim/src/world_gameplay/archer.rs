use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use sh_assets::vanilla::jobs::{ArrowCommand, ArrowMode, ArrowRules, FlightSpec, ProjectileKind};
use crate::buffs::{BuffKind, BuffSet};
use crate::combat::{CombatProjectile, CombatTarget, GearSlot, ProjectileAttack};
use crate::{AnimState, Citizen, CombatEffect, GameWorld, JobId, ResourceId, SimEvent};
use super::flight;

//受击特效从目标脚下定位。同一状态续期时只刷新剩余时间，避免重复播放首次点燃声。
pub(super) fn impact(buffs: &mut BuffSet, status: Option<BuffKind>, source: u32, feet: Vec3, at: f32, rules: &ArrowRules) -> CombatEffect {
    let start = status.filter(|kind| !buffs.has(*kind));
    if let Some(kind) = status { buffs.apply_arrow(kind, source, at, rules); }
    match start {
        Some(BuffKind::FireArrowDot) => CombatEffect::FireHit { pos: feet },
        Some(BuffKind::CrippledSlow) => CombatEffect::SlowHit { pos: feet },
        _ => CombatEffect::body_impact(feet),
    }
}

impl Citizen {
    //选择框与房主从同一件已穿戴物读取当前指令及下一项。
    pub fn arrow_command<'a>(&self, rules: &'a ArrowRules) -> Option<(ResourceId, &'a ArrowCommand, ArrowMode)> {
        if self.job != JobId::Archer || self.is_incapacitated() { return None; }
        self.equipped_arrow(rules)
    }

    //射手倒地后无法切换箭袋，已离弦的箭命中时仍读取实际穿戴的能力。
    pub(super) fn equipped_arrow<'a>(&self, rules: &'a ArrowRules) -> Option<(ResourceId, &'a ArrowCommand, ArrowMode)> {
        let item = self.gear.slot(GearSlot::Accessory)?;
        let menu = rules.menus.get(&item.resource)?;
        let (command, next) = menu.current(item.arrow_mode.unwrap_or(menu.default))?;
        Some((item.resource, command, next))
    }
}

impl GameWorld {
    //只接受仍与画面一致的操作，防止重发指令或换装后连续跳过两项。
    pub(crate) fn cycle_arrows(&mut self, owner: u8, id: u32, accessory: ResourceId, from: ArrowMode) {
        let Some(c) = self.citizens.iter_mut().find(|c| c.id == id && c.owner == owner) else { return };
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.archers_need_career_watch").constants.archery.arrows;
        let Some((item, command, next)) = c.arrow_command(rules) else { return };
        if item != accessory || command.mode != from { return; }
        let slot = c.gear.slots[GearSlot::Accessory as usize].as_mut().expect_text("sim.world_gameplay.arrow_bags_equipment_bar");
        slot.arrow_mode = Some(next);
    }

    //只在实际接触目标后判定，固定成功或失败的状态不消耗随机数。
    pub(super) fn roll_arrow_status(&mut self, status: Option<BuffKind>) -> Option<BuffKind> {
        let kind = status?;
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.arrow_bag_requires_career_chart").constants.archery.arrows;
        let chance = match kind {
            BuffKind::FireArrowDot => rules.fire.chance,
            BuffKind::CrippledSlow => rules.slow.chance,
            _ => return None,
        };
        (chance >= 1.0 || (chance > 0.0 && self.next_rand_f32() < chance)).then_some(kind)
    }

    //速射替代普通射击，双发和单发按冷却与优先级竞争，同级等概率选招。
    pub(super) fn begin_archer_action(&mut self, i: usize, kind: ProjectileKind) {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.archers_need_career_watch").constants.archery;
        let c = &self.citizens[i];
        //其他远程职业可以使用普通弓，但速射和双发只按弓箭手的职业等级解锁。
        let ordinary = match kind {
            ProjectileKind::Weapon(id) => Some(rules.weapons[&id].clip.end),
            _ if c.job != JobId::Archer => Some(rules.normal.clip.end),
            _ => None,
        };
        if let Some(duration) = ordinary {
            let c = &mut self.citizens[i];
            c.path.clear();
            c.set_anim(AnimState::BowShot, true);
            c.attack_cd = duration;
            c.melee.bow_mode = None;
            return;
        }
        let single = if c.job_level >= rules.fast.level {
            (AnimState::BowFast, &rules.fast)
        } else {
            (AnimState::BowShot, &rules.normal)
        };
        let ready = [single, (AnimState::BowDouble, &rules.double)].into_iter()
            .filter(|(_, a)| c.job_level >= a.level && !c.melee.cooldowns.iter().any(|(id, _)| *id == a.id));
        let Some(priority) = ready.clone().map(|(_, a)| a.priority).max() else { return };
        let mut top = ready.filter(|(_, a)| a.priority == priority);
        let count = top.clone().count() as u32;
        let pick = if count == 1 { 0 } else { Self::draw_u32(&mut self.rng_state) % count };
        let (state, action) = top.nth(pick as usize).expect_text("sim.world_gameplay.highest_priority_shot_accounted");
        let c = &mut self.citizens[i];
        c.path.clear();
        c.set_anim(state, true);
        c.attack_cd = action.clip.end;
        c.melee.bow_mode = c.arrow_command(&rules.arrows).map(|(_, cmd, _)| cmd.mode);
        if action.cooldown > 0.0 { c.melee.cooldowns.push((action.id, action.cooldown)); }
    }

    //沿用动作开始时的目标。冷却区间跨过多个生效帧时，每个时点只触发一次。
    pub(super) fn advance_archer_action(
        &mut self, i: usize, target: CombatTarget, launch: FlightSpec, previous_cd: f32, dt: f32, truce: &[u32],
        launched: &mut Vec<CombatProjectile>,
    ) -> bool {
        let feet = self.combat_target_position(target, truce, self.citizens[i].pos);
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.archers_need_career_watch").constants.archery;
        let (end, release) = if let ProjectileKind::Weapon(id) = launch.kind {
            let weapon = &rules.weapons[&id];
            (weapon.clip.end, &weapon.release)
        } else {
            let action = match self.citizens[i].anim_state {
                AnimState::BowShot => &rules.normal,
                AnimState::BowFast => &rules.fast,
                AnimState::BowDouble => &rules.double,
                _ => return false,
            };
            (action.clip.end, &action.release)
        };
        self.citizens[i].anim_time = end - self.citizens[i].attack_cd;
        //目标提前死亡时跳过剩余箭矢，保留动作的收势时间。
        let Some(feet) = feet else { return self.citizens[i].attack_cd > 0.0 };
        if matches!(target, CombatTarget::Wildlife { .. }) && !self.terrain_visible(feet) { return false; }
        let offset = feet - self.citizens[i].pos;
        if offset.x != 0.0 || offset.z != 0.0 { self.citizens[i].yaw = offset.x.atan2(offset.z); }
        let c = &self.citizens[i];
        for &at in release {
            let Some(launched_at) = flight::release_time(previous_cd, end - at, self.sim_time, dt)
                else { continue };
            let mode = c.melee.bow_mode.unwrap_or(ArrowMode::Plain);
            let kind = match mode {
                ArrowMode::Fire => rules.arrows.fire.visual,
                ArrowMode::Slow => rules.arrows.slow.visual,
                ArrowMode::Plain => None,
            }.unwrap_or(launch.kind);
            let from = flight::origin(launch, c.pos, c.yaw);
            let (vel, defense) = flight::aim(launch, from, feet);
            self.events.push(SimEvent::Combat(CombatEffect::Attack {
                from, to: feet + Vec3::Y * launch.height, ranged: true,
            }));
            launched.push(CombatProjectile {
                id: flight::launch(&mut self.next_entity_id, &mut self.events, from, launched_at),
                launched_at,
                pos: from.to_array(), vel, defense,
                target, target_height: launch.height, kind, attack: ProjectileAttack::Archer,
                shooter_id: c.id,
            });
        }
        c.attack_cd > 0.0
    }
}
