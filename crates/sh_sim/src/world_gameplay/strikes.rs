use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::jobs::{MeleeAction, MeleeClips, MeleeHit, MeleeMotion};

use crate::buffs::BuffKind;
use crate::combat::CombatTarget;
use crate::combat::defense::{Defender, Response};
use crate::{AnimState, Citizen, CitizenRace, CitizenTask, CombatEffect, GameWorld, GearSlot, SimEvent};

//保存冷却、接触帧和最近一次来袭。取消自己的动作不会抹去反击机会。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MeleeState {
    //开始动作时锁定速度，期间换状态也不会丢失出手帧。
    #[serde(default)]
    pub(crate) action_speed: Option<f32>,
    pub(crate) cooldowns: Vec<(u64, f32)>,
    pub(super) bow_mode: Option<sh_assets::vanilla::jobs::ArrowMode>,
    contact: Option<(CombatTarget, u64, f32)>,
    defense: Response,
    last_assault: Option<(u32, f32)>,
    //驻防使用待命姿态，单独记录最后一个站岗步，离开岗位时结算。
    pub(crate) post_tick: Option<u64>,
}

impl MeleeState {
    //近战从起手时算，远程从离手时算，防御成功同样可以还击。
    pub(super) fn assaulted(&mut self, attacker: u32, until: f32) {
        self.last_assault = Some((attacker, until));
    }

    //后一次来袭会替换先前的攻击者，超时后不再追击。
    pub(super) fn retaliation_target(&self, now: f32) -> Option<u32> {
        self.last_assault.filter(|&(_, until)| now < until).map(|(id, _)| id)
    }

    //只撤销尚未命中的动作，保留已开始的技能冷却。
    pub(crate) fn cancel(&mut self) {
        self.bow_mode = None;
        self.contact = None;
        self.defense = Response::None;
    }

    //建筑没有仇恨和嘲讽，拆除时只使用伤害动作。
    fn available(&self, action: &MeleeAction, target: CombatTarget) -> bool {
        (matches!(target, CombatTarget::Monster(_)) || action.primary.taunt_chance == 0.0)
            && !self.cooldowns.iter().any(|(key, _)| *key == action.id)
    }

    //每个动作从起手时独立计时，切换目标或离开战斗不清零。
    pub(super) fn cool_down(&mut self, dt: f32) {
        self.cooldowns.retain_mut(|(_, time)| {
            *time -= dt;
            *time > 0.0
        });
    }
}

//同一个模型动作可由不同技能触发。
pub fn animation(motion: MeleeMotion) -> AnimState {
    match motion {
        MeleeMotion::Forehand => AnimState::MeleeSwing,
        MeleeMotion::Backhand => AnimState::MeleeBackhand,
        MeleeMotion::Spin => AnimState::MeleeSpin,
        MeleeMotion::Power => AnimState::PowerSpike,
        MeleeMotion::TwoHanded => AnimState::MeleeTwoHanded,
        MeleeMotion::Stomp => AnimState::OgreStomp,
        MeleeMotion::Cast => AnimState::MonsterCast,
        MeleeMotion::Slam => AnimState::GolemSlam,
        MeleeMotion::Thrust => AnimState::Thrust,
        MeleeMotion::Bite => AnimState::Bite,
        MeleeMotion::Claws => AnimState::Claws,
        MeleeMotion::Twist => AnimState::Twist,
        MeleeMotion::PowerStrike => AnimState::PowerStrike,
        MeleeMotion::Explosion => AnimState::DragonExplosion,
        MeleeMotion::ChromaticBreath => AnimState::DragonChromaticBreath,
        MeleeMotion::FireBreath => AnimState::DragonFireBreath,
        MeleeMotion::IceBreath => AnimState::DragonIceBreath,
        MeleeMotion::NatureBreath => AnimState::DragonNatureBreath,
        MeleeMotion::EmoteCute => AnimState::DragonEmoteCute,
        MeleeMotion::SpeciesBite => AnimState::DragonBite,
    }
}

impl Citizen {
    //同一骨架的进攻与防御使用相同的剪辑选择规则。
    pub(crate) fn melee_clip_end(&self, clip: MeleeClips) -> f32 {
        match self.race {
            CitizenRace::Rabbit => clip.rabbit,
            CitizenRace::Goblin => clip.goblin,
            _ if crate::HumanAppearanceSpec::decode(self.appearance_id).is_female => clip.female,
            _ => clip.male,
        }
    }
}

impl GameWorld {
    //威慑由肌力和职业被动组成，同一居民在一轮索敌中只算一次。
    pub(super) fn citizen_menace(&self, c: &Citizen) -> f32 {
        let menace = c.muscle(self) + self.job_benefits(c).battle.menace + self.mod_state.resident_effects(&self.resources, c).menace;
        let menace = c.condition_stat(&self.resources, menace, |d| d.menace);
        c.buffs.guest_effects(&self.resources).fold(menace, |v, (_, _, e)| match e {
            sh_assets::encounters::GuestEffectKind::Fright { menace_percent, .. } => v * f32::from(*menace_percent) / 100.0,
            _ => v,
        })
    }

    //按实际命中或战吼的威胁值登记，允许同一步内多名攻击者命中同一目标。
    pub(crate) fn record_aggro(&mut self, index: usize, attacker: u32, amount: f32) {
        if amount > 0.0 { self.spatial.enemy_hits.push((index, attacker, amount)); }
    }

    //只遍历当前主手和已解锁的手册，替换主手不会卸下职业能力。
    fn melee_actions(&self, c: &Citizen) -> impl Iterator<Item = MeleeAction> + '_ {
        let job = &self.job_work(c).melee;
        let level = c.job_level;
        let weapon: &[MeleeAction] = if let Some(item) = c.gear.slot(GearSlot::MainHand) {
            self.resources.get(item.resource).meta.equipment.as_ref().map_or(&[], |e| &e.melee)
        } else {
            self.issued_gear(c, GearSlot::MainHand).map_or(&[], |piece| &piece.attacks)
        };
        weapon.iter().copied().chain(job.skills.iter().filter_map(move |&(first, last, action)| {
            (first <= level && level <= last).then_some(action)
        }))
    }

    //最高优先级的可用动作等概率选择，拆除建筑时不对建筑施加嘲讽。
    fn choose_melee(&mut self, i: usize, target: CombatTarget) -> Option<MeleeAction> {
        let c = &self.citizens[i];
        let mut best = None;
        let mut choices = 0;
        for action in self.melee_actions(c).filter(|a| c.melee.available(a, target)) {
            if best.is_none_or(|a: MeleeAction| a.priority < action.priority) {
                best = Some(action);
                choices = 1;
            } else if best.is_some_and(|a| a.priority == action.priority) {
                choices += 1;
            }
        }
        if choices < 2 { return best; }
        let roll = self.next_rand_u32() % choices;
        let c = &self.citizens[i];
        let top = best?.priority;
        self.melee_actions(c).filter(|a| a.priority == top && c.melee.available(a, target)).nth(roll as usize)
    }

    //根据实际骨架播放完整动作。第零帧技能在本步生效，其他动作等到跨过接触帧。
    pub(super) fn begin_melee(&mut self, i: usize, target: CombatTarget, nearby: &mut Vec<usize>) {
        let Some(action) = self.choose_melee(i, target) else { return };
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.close_action_loaded_yet").constants.melee;
        let c = &self.citizens[i];
        let (motion, duration) = if action.motion == MeleeMotion::Thrust {
            let clip = match c.race {
                CitizenRace::Rabbit => rules.thrust[2].as_ref(),
                CitizenRace::Human | CitizenRace::Orc | CitizenRace::Custom(_) => {
                    let female = crate::HumanAppearanceSpec::decode(c.appearance_id).is_female;
                    rules.thrust[usize::from(female)].as_ref()
                }
                _ => None,
            };
            match clip {
                Some(clip) => (action.motion, clip.end),
                None => (MeleeMotion::Forehand, c.melee_clip_end(rules.clips[MeleeMotion::Forehand as usize])),
            }
        } else {
            (action.motion, c.melee_clip_end(rules.clips[action.motion as usize]))
        };
        //攻速数值补丁加快出手时，整段动画和命中帧按同一倍率缩短。
        let speed = self.mod_attack_speed(&self.citizens[i]);
        let c = &mut self.citizens[i];
        let end = duration / speed;
        let contact = self.resources.modifiers.melee_contact.get(&action.motion)
            .map_or(action.contact / speed, |&frame| f32::from(frame) / sh_assets::rig::FRAMES_PER_SECOND / speed).min(end);
        c.melee.action_speed = Some(speed);
        c.path.clear();
        c.set_anim(animation(motion), true);
        c.attack_cd = end;
        if action.cooldown > 0.0 { c.melee.cooldowns.push((action.id, action.cooldown)); }
        c.melee.contact = (contact > 0.0).then_some((target, action.id, end - contact));
        c.melee.defense = if matches!(target, CombatTarget::Monster(_)) && contact > 0.0 {
            Response::Incoming
        } else { Response::None };
        if contact == 0.0 { self.melee_contact(i, target, action, nearby); }
    }

    //动作期间不追击、不改选目标。撤令、换装或失去目标会取消尚未发生的接触。
    pub(super) fn advance_melee_action(&mut self, i: usize, truce: &[u32], nearby: &mut Vec<usize>, dt: f32) -> bool {
        let c = &self.citizens[i];
        let Some((target, id, mark)) = c.melee.contact else { return c.attack_cd > 0.0 };
        if !matches!(c.task, CitizenTask::Fight { target: Some(t), .. } if t == target)
            || self.combat_target_position(target, truce, c.pos).is_none()
        {
            self.citizens[i].melee.cancel();
            self.citizens[i].attack_cd = 0.0;
            return false;
        }
        let remaining = c.attack_cd - mark;
        if let CombatTarget::Monster(mid) = target {
            let j = self.hostiles.index_of(mid).expect_text("sim.world_gameplay.contact_confirmed");
            let feet = Vec3::from_array(self.hostiles[j].pos);
            if remaining <= 0.0001 {
                let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.close_action_loaded_yet").constants.battle;
                let reach = self.attack_reach(c).against(self.spatial.battle_radius[j]) + rules.melee_margin;
                if !super::melee_reaches(&self.terrain, c.pos, feet, reach) {
                    self.citizens[i].melee.cancel();
                    return self.citizens[i].attack_cd > 0.0;
                }
            }
            let mut guard = c.melee.defense;
            self.advance_response(Defender::Enemy(j), c.pos, remaining, dt, dt, &mut guard);
            self.citizens[i].melee.defense = guard;
            if remaining <= 0.0001 && self.defended(Defender::Enemy(j), guard, feet + Vec3::Y * 1.1) {
                self.citizens[i].melee.cancel();
                return self.citizens[i].attack_cd > 0.0;
            }
        }
        if remaining > 0.0001 { return true; }
        let action = self.melee_actions(&self.citizens[i]).find(|a| a.id == id);
        self.citizens[i].melee.cancel();
        if let Some(action) = action { self.melee_contact(i, target, action, nearby); }
        self.citizens[i].attack_cd > 0.0
    }

    //主目标通过接触检查后，再按当前站位查询范围内的其他单位。
    fn melee_contact(&mut self, i: usize, target: CombatTarget, action: MeleeAction, nearby: &mut Vec<usize>) {
        let c = &self.citizens[i];
        let (attacker, pos, base) = (c.id, c.pos, self.attack_power(c));
        let (primary, body) = if let CombatTarget::Monster(id) = target {
            let Some(j) = self.hostiles.index_of(id) else { return };
            if self.hostiles[j].hp <= 0.0 || self.hostile_at_truce(&self.hostiles[j]) { return; }
            let feet = Vec3::from_array(self.hostiles[j].pos);
            self.events.push(SimEvent::Combat(CombatEffect::body_impact(feet)));
            self.strike_monster(i, j, base, action.primary);
            (Some(j), self.spatial.battle_radius[j])
        } else {
            let Some(feet) = self.combat_target_position(target, &[], pos) else { return };
            if !super::combat_sight(&self.terrain, pos, feet) { return; }
            self.hit_structure(attacker, target, (base * action.primary.damage).round(), feet, feet + Vec3::Y * 1.1, 0.0);
            (None, 0.5)
        };
        let Some(area) = action.area else { return };
        if self.hostiles.is_empty() { return; }
        //没有指定波及半径时，沿用主目标的最大近战距离。
        let radius = action.radius.unwrap_or_else(|| {
            let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.close_action_loaded_yet").constants.battle;
            self.attack_reach(&self.citizens[i]).against(body) + rules.melee_margin
        });
        if area.taunt_chance > 0.0 {
            self.events.push(SimEvent::Combat(CombatEffect::TauntShout { pos, radius }));
        }
        self.spatial.hostiles.query_radius(pos, radius, nearby);
        let mut hits = 0;
        for &j in nearby.iter() {
            if hits >= action.limit { break; }
            let m = &self.hostiles[j];
            if Some(j) == primary || m.hp <= 0.0 || Vec3::from_array(m.pos).distance_squared(pos) > radius * radius {
                continue;
            }
            //副目标必须已在攻击者的战斗记录中，或在这一刻能被看见。
            if !self.enemy_memory.get(&m.id).is_some_and(|memory| memory.seen_by.contains_key(&attacker))
                && !self.sees_opponent(&self.citizens[i], Vec3::from_array(m.pos)) { continue; }
            self.strike_monster(i, j, base, area);
            hits += 1;
        }
    }

    //主目标和波及目标共用伤害、仇恨和嘲讽，受击火花只由主目标的接触帧触发。
    fn strike_monster(&mut self, i: usize, j: usize, base: f32, hit: MeleeHit) {
        let attacker = self.citizens[i].id;
        let pierce = self.armor_pierce(&self.citizens[i]);
        let damage = self.damage_after_armor(base * hit.damage, self.hostiles[j].armor * (1.0 - pierce), hit.minimum);
        let taunt = hit.taunt_chance >= 1.0 || (hit.taunt_chance > 0.0 && self.next_rand_f32() < hit.taunt_chance);
        let damage = self.monster_hit(j, attacker, sh_assets::native::abi::HIT_MELEE, damage);
        if damage > 0.0 && self.hostiles[j].hp > 0.0
            && let Some(weapon) = self.citizens[i].gear.slot(GearSlot::MainHand).map(|item| item.resource)
            && let Some(item) = &self.resources.get(weapon).meta.equipment {
            let effect = item.on_hit;
            if item.rebuke.is_some() {
                let roll = self.next_rand_f32();
                self.hostiles[j].rebuke_on_hit(&self.resources, attacker, weapon, roll);
            }
            if let Some(rule) = effect && self.next_rand_f32() < rule.chance {
                self.hostiles[j].weapon_hit_effect(&self.resources, attacker, rule);
            }
        }
        let m = &mut self.hostiles[j];
        if m.hp > 0.0 && taunt {
            let hours = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.close_action_loaded_yet").constants.melee.taunt_hours;
            m.buffs.apply(BuffKind::KnightTaunted, hours * crate::calendar::SIM_SECONDS_PER_HOUR, attacker);
        }
        self.record_aggro(j, attacker, damage * hit.aggro_multiplier + hit.aggro_addition);
        if hit.damage > 0.0 { self.enemy_panic_on_hit(j, attacker); }
    }
}
