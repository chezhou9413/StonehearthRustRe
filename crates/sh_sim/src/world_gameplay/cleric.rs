use sh_assets::i18n::{self as lang, ExpectText as _};
mod enemies;
mod visits;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::jobs::{JobAura, ClericBenefits, ClericSpell, HealingItem};

use crate::buffs::BuffKind;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::{AnimState, Citizen, CitizenTask, GameWorld, JobId, SimEvent};

impl Citizen {
    //按模型实际使用的骨架决定何时收势。
    fn cleric_cast_end(&self, spell: &ClericSpell) -> f32 {
        match self.race {
            crate::CitizenRace::Rabbit => spell.rabbit.end,
            crate::CitizenRace::Goblin => spell.goblin.end,
            crate::CitizenRace::Human | crate::CitizenRace::Orc | crate::CitizenRace::Custom(_) => {
                if crate::HumanAppearanceSpec::decode(self.appearance_id).is_female { spell.female.end } else { spell.male.end }
            }
            crate::CitizenRace::Construct => unreachable!("{}", lang::tr("sim.world_gameplay.t_priest")),
        }
    }

    //生效后仍然播放动作末段，界面不再显示待完成的治疗。
    pub fn cleric_recovering(&self, resources: &sh_assets::defs::ResourceCatalog) -> bool {
        self.anim_state == AnimState::ClericCast && matches!(self.task, CitizenTask::ClericCare { casting: true, .. })
            && self.anim_time >= resources.vanilla.as_ref().expect_text("sim.world_gameplay.priest_needs_treatment_rules").constants.cleric_spell.active
    }

    //治疗生效后播放收势，界面只跟踪下一次尚未生效的治疗。
    pub fn pending_cleric_patient(&self, resources: &sh_assets::defs::ResourceCatalog) -> Option<u32> {
        let CitizenTask::ClericCare { patient_id, .. } = self.task else { return None };
        (!self.cleric_recovering(resources)).then_some(patient_id)
    }

    //领取的主手完全替代职业初始装备，不能施法的物品不会继承法典的能力。
    fn healing_item(&self, world: &GameWorld) -> Option<HealingItem> {
        let slot = crate::GearSlot::MainHand;
        let mut item = match self.gear.slot(slot) {
            Some(gear) => world.resources.get(gear.resource).meta.equipment.as_ref()?.healing?,
            None => world.issued_gear(self, slot)?.stats.healing?,
        };
        item.range += world.job_benefits(self).battle.range;
        (item.range > 0.0).then_some(item)
    }

    //面板与结算使用同一件主手，治疗量在合并同情心后取整。
    pub fn cleric_treatment(&self, world: &GameWorld) -> Option<HealingItem> {
        let mut item = self.healing_item(world)?;
        let constants = &world.resources.vanilla.as_ref().expect_text("sim.world_gameplay.priest_needs_treatment_rules").constants;
        item.amount = ((item.amount + self.compassion(world) * constants.healing.compassion_factor)
            * self.preference_combat_multiplier(&world.resources)).round();
        Some(item)
    }
}

//两种光环使用独立的游戏小时计时，单体治疗冷却沿用动作的模拟秒数。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct ClericState {
    pub(crate) healing: Option<f32>,
    pub(crate) strength: Option<f32>,
    pub(crate) cooldown: f32,
    pub(crate) patient: Option<u32>,
    pub(crate) blocked: Vec<(u32, glam::IVec3, u64)>,
}

impl ClericState {
    //只重新启动本次升级替换的光环，单纯提高同情心时不打断计时。
    pub(crate) fn refresh_auras(&mut self, old: ClericBenefits, new: ClericBenefits) {
        if old.healing != new.healing { self.healing = None; }
        if old.strength != new.strength { self.strength = None; }
    }
}

//首次生效由专长定义决定，跨过周期边界后保留多推进的时间。
fn pulse(remaining: &mut Option<f32>, aura: Option<JobAura>, hours: f32) -> Option<JobAura> {
    let aura = aura?;
    let immediate = remaining.is_none() && aura.immediate;
    let left = remaining.get_or_insert(aura.period);
    *left -= hours;
    if *left > 0.0 { return immediate.then_some(aura); }
    *left += aura.period;
    Some(aura)
}

impl GameWorld {
    //卧床接受护理后不再派发远程治疗。保留休养中的被动光环，倒地者仍需先获救。
    fn can_receive_spell(&self, c: &Citizen) -> bool {
        if c.hp <= 0.0 || c.hp >= c.max_hp || c.golem.is_some() || c.is_incapacitated()
            || c.guts < self.resources.max_guts() || self.on_expedition(c) || self.campaigns.titan.snared(c.id) {
            return false;
        }
        !(matches!(c.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), .. })
            && (c.task.resting_from_injury() || self.town(c.owner).medic_requests.contains(&c.id)))
    }

    //和平时照常推进光环和冷却。全城无人受伤时不为每名牧师遍历所有居民。
    pub(super) fn step_auras_and_care(&mut self, dt: f32, hours: f32) {
        let mut patients = None;
        let mut indexed = false;
        let mut nearby = Vec::new();
        //本阶段只派工和恢复生命，居民的位置与下标保持不变。
        let mut query = |world: &mut Self, i: usize, radius: f32, out: &mut Vec<usize>| {
            if !indexed {
                world.index_active_citizens();
                indexed = true;
            }
            world.spatial.citizens.query_radius(world.citizens[i].pos, radius, out);
        };
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if !matches!(c.job, JobId::Cleric | JobId::Knight) || c.hp <= 0.0 || c.is_incapacitated() || self.on_expedition(c)
                || self.campaigns.titan.snared(c.id) { continue; }
            let knight = c.job == JobId::Knight;
            let (healing, strength, courage) = if knight {
                let aura = self.job_benefits(c).battle.aura;
                (None, None, pulse(&mut self.citizens[i].courage_pulse, aura, hours))
            } else {
                let perks = self.cleric_perks(c);
                let state = &mut self.citizens[i].cleric;
                state.cooldown = (state.cooldown - dt).max(0.0);
                (pulse(&mut state.healing, perks.healing, hours), pulse(&mut state.strength, perks.strength, hours), None)
            };
            if let Some(aura) = strength.filter(|a| a.target_enemies) {
                self.apply_weakening_aura(i, aura);
            }
            let strength = strength.filter(|a| !a.target_enemies);
            let radius_sq = [healing, strength, courage].into_iter().flatten().map(|a| a.radius_sq).reduce(f32::max);
            if let Some(radius) = radius_sq {
                query(self, i, radius.sqrt(), &mut nearby);
                self.apply_job_auras(i, healing, strength, courage, &nearby);
            }
            if knight { continue; }
            let c = &self.citizens[i];
            if c.cleric.cooldown > 0.0 || !self.can_seek_patient(i) { continue; }
            if !*patients.get_or_insert_with(|| self.citizens.iter().any(|p| self.can_receive_spell(p))) {
                self.citizens[i].cleric.patient = None;
                continue;
            }
            let sight = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.priest_needs_treatment_rules").constants.healing.sight_sq.sqrt();
            query(self, i, sight, &mut nearby);
            self.choose_cleric_visit(i, &nearby);
        }
    }

    //光环早于本步战斗索引更新，脉冲到期时只检查当前仍在交战的敌军。
    fn apply_weakening_aura(&mut self, i: usize, aura: JobAura) {
        let caster = &self.citizens[i];
        let jobs = &self.resources.vanilla.as_ref().unwrap().jobs;
        for j in 0..self.hostiles.len() {
            let m = &self.hostiles[j];
            if m.hp <= 0.0 || self.hostile_at_truce(m)
                || caster.pos.distance_squared(glam::Vec3::from_array(m.pos)) > aura.radius_sq { continue; }
            self.hostiles[j].buffs.weaken(caster.id, aura, jobs);
        }
    }

    //同一人的光环同时到期时只扫描一次，各自判断半径和是否影响自身。
    fn apply_job_auras(&mut self, i: usize, healing: Option<JobAura>, strength: Option<JobAura>, courage: Option<JobAura>,
        nearby: &[usize]) {
        let c = &self.citizens[i];
        let (source, pos) = (c.id, c.pos);
        let combat_mult = c.preference_combat_multiplier(&self.resources);
        let sight_sq = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.professional_halo_requires_visual_parameters").constants.battle.sight_sq;
        let mut pulse = false;
        for &j in nearby {
            let target = &self.citizens[j];
            //联机城镇互为友方，魔像和离场的居民不在光环的生效对象中。
            if target.hp <= 0.0 || target.is_incapacitated() || target.golem.is_some()
                || self.on_expedition(target) || self.campaigns.titan.snared(target.id) { continue; }
            let dist = target.pos.distance_squared(pos);
            if dist > sight_sq { continue; }
            let within = |a: &JobAura| (i != j || a.affect_self) && dist <= a.radius_sq;
            let target = &mut self.citizens[j];
            if let Some(aura) = courage.filter(within) {
                target.buffs.apply_attribute(BuffKind::KnightCourageAura, aura.duration * SIM_SECONDS_PER_HOUR, source, aura.amount);
            }
            if let Some(aura) = strength.filter(within) {
                let kind = if aura.upgraded { BuffKind::ClericMajorMuscleAura } else { BuffKind::ClericMinorMuscleAura };
                if !aura.unique || aura.upgraded || !target.buffs.has(BuffKind::ClericMajorMuscleAura) {
                    if aura.unique && aura.upgraded {
                        target.buffs.active.retain(|b| b.kind != BuffKind::ClericMinorMuscleAura);
                    }
                    target.buffs.apply_attribute(kind, aura.duration * SIM_SECONDS_PER_HOUR, source, aura.amount);
                }
            }
            if let Some(aura) = healing.filter(within) {
                //首次施加时回血，重复施加不续期。脉冲仍取决于目标是否带有效果。
                let kind = BuffKind::ClericHealing(aura.effect_id);
                if target.buffs.has(kind) {
                    pulse = true;
                    continue;
                }
                if target.hp >= target.max_hp { continue; }
                target.buffs.apply(kind, aura.duration * SIM_SECONDS_PER_HOUR, source);
                let previous = target.hp;
                target.hp = (previous + aura.amount * combat_mult * target.healing_received(&self.resources, &self.mod_state)).min(target.max_hp);
                self.events.push(SimEvent::ClericHealed {
                    owner: target.owner, citizen_id: target.id, pos: target.pos, aura: true, amount: target.hp - previous,
                });
                pulse = true;
            }
        }
        if pulse { self.events.push(SimEvent::ClericPulse { pos }); }
    }

    //远程施法按战斗治疗事件给经验，床旁使用药品另按护理事件结算。
    fn heal_citizen(&mut self, i: usize, j: usize) {
        let c = &self.citizens[i];
        let amount = c.cleric_treatment(self).expect_text("sim.world_gameplay.master_examined_before_treatment_came").amount;
        let p = &mut self.citizens[j];
        let target = p.id;
        let owner = p.owner;
        let restored = (p.hp + amount * p.healing_received(&self.resources, &self.mod_state)).min(p.max_hp);
        if restored <= p.hp { return; }
        let amount = restored - p.hp;
        p.hp = restored;
        let pos = p.pos;
        if p.hp >= p.max_hp { self.citizens[i].cleric.patient = None; }
        self.award_job_action(i, "heal_entity_in_combat");
        self.events.push(SimEvent::ClericHealed { owner, citizen_id: target, pos, aura: false, amount });
    }
}
