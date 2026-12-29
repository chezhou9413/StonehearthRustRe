use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::Vec3;
use sh_assets::native::abi;
use serde::{Deserialize, Serialize};

use sh_assets::vanilla::VanillaData;
use crate::combat::defense::{Defender, EnemyMemory, Response};
use crate::nav::FastIdMap;
use crate::world_gameplay::{combat_sight, melee_reaches, strikes};
use crate::combat::{CombatTarget, SiegeTarget};
use crate::{CombatEffect, GameWorld, HostileUnit, SimEvent};

//起手时确定攻击范围和伤害，接触时再查询实际波及的角色。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
struct AreaStrike {
    damage: f32,
    radius: f32,
    limit: usize,
}

//怪物的待结算动作按实体编号保存。居民的动作由职业表单独推进。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct MeleeStrike {
    attacker: u32,
    target: CombatTarget,
    damage: f32,
    remaining: f32,
    area: Option<AreaStrike>,
    defense: Response,
}

//守护兽与怪物共用同优先级的选招规则。
pub(crate) fn choose_attack<'a>(
    ready: impl Iterator<Item = &'a sh_assets::vanilla::enemy_moves::EnemyAttack> + Clone,
    rng: &mut u32,
) -> Option<&'a sh_assets::vanilla::enemy_moves::EnemyAttack> {
    let priority = ready.clone().map(|a| a.action.priority).max()?;
    let mut top = ready.filter(|a| a.action.priority == priority);
    let count = top.clone().count();
    let pick = if count == 1 { 0 } else { ((GameWorld::draw_u32(rng) as u64 * count as u64) >> 32) as usize };
    top.nth(pick)
}

impl HostileUnit {
    //主手和附加动作按可用优先级选择，同级动作共用世界随机序列。
    pub(crate) fn start_enemy_melee(&mut self, data: &VanillaData, memory: &mut FastIdMap<EnemyMemory>,
        rng: &mut u32, target: CombatTarget) -> Option<MeleeStrike> {
        let power = self.attack_power();
        let timers = memory.get(&self.id).map_or(&[][..], |m| m.cooldowns.as_slice());
        let attacks = self.tuning(data).into_iter().flat_map(|def| def.moves.attacks(self.id));
        let ready = attacks.clone().filter(|a| !timers.iter().any(|(key, _)| *key == a.action.id));
        let mut strike = MeleeStrike {
            attacker: self.id, target, damage: power, remaining: 0.30, area: None,
            defense: if matches!(target, CombatTarget::Citizen(_)) { Response::Incoming } else { Response::None },
        };
        if let Some(attack) = choose_attack(ready, rng) {
            let a = attack.action;
            self.melee_sound = attack.sound.as_ref().map(|(id, _)| *id);
            if a.cooldown > 0.0 {
                memory.entry(self.id).or_default().cooldowns.push((a.id, a.cooldown));
            }
            strike.damage = power * a.primary.damage;
            strike.remaining = a.contact;
            strike.area = a.area.map(|hit| AreaStrike {
                damage: power * hit.damage, radius: a.radius.unwrap_or_else(|| self.range(data) + data.constants.battle.melee_margin), limit: a.limit,
            });
            let end = attack.clip.as_ref().map(|clip| clip.end).or_else(|| {
                let clip = data.constants.melee.clips.get(a.motion as usize)?;
                self.kind.melee_clip_end(*clip)
            });
            self.melee_pose = end.map(|duration| (strikes::animation(a.motion), duration));
        } else if attacks.count() != 0 {
            //所有技能都在冷却时等待，不能额外插入一次普通攻击。
            return None;
        }
        self.swing_count = self.swing_count.wrapping_add(1);
        self.attack_anim_timer = self.melee_pose.map_or_else(|| self.kind.attack_anim_duration(), |(_, end)| end);
        self.attack_cd = self.attack_anim_timer;
        Some(strike)
    }
}

impl GameWorld {
    //怪物受击目标和攻击者都必须仍在场，停战后不再结算。
    pub(crate) fn advance_melee(&mut self, dt: f32) {
        if self.melee_strikes.is_empty() { return; }
        let mut strikes = std::mem::take(&mut self.melee_strikes);
        if strikes.iter().any(|s| s.area.is_some() && s.remaining - dt <= 0.0001) {
            self.index_active_citizens();
        }
        let mut nearby = Vec::new();
        strikes.retain_mut(|s| {
            s.remaining -= dt;
            let Some(mi) = self.hostiles.index_of(s.attacker) else { return false };
            let m = &self.hostiles[mi];
            if m.hp <= 0.0 || m.panic.is_some() || m.defending() || m.hit_stunned() || self.hostile_at_truce(m) {
                return false;
            }
            let from = Vec3::from_array(m.pos);
            let pierce = m.stats.pierce;
            if let CombatTarget::Siege(target) = s.target {
                if s.remaining > 0.0001 { return true; }
                if m.raid_order(&self.towns).is_some_and(|(_, leaving, _)| leaving) { return false; }
                let Some(pos) = self.siege_position(target) else { return false };
                let data = self.resources.vanilla.as_ref().expect_text("sim.melee.we_need_monster_template_close");
                let mut reach = m.range(data);
                if matches!(target, SiegeTarget::Guardian(_)) { reach += data.constants.battle.melee_margin; }
                let point = pos + Vec3::Y;
                if melee_reaches(&self.terrain, from, pos, reach) {
                    self.hit_siege_target(target, s.damage, pos, point, pierce);
                    self.enemy_area_hits(s, from, pierce, &mut nearby);
                }
                return false;
            }
            //战斗宠物被敌人当成主目标挥砍：到接触时刻按宠物护甲扣血，周围范围仍会波及别的宠物。
            if let CombatTarget::Pet(id) = s.target {
                if s.remaining > 0.0001 { return true; }
                let alive = self.wild_critters.iter()
                    .any(|w| w.id == id && w.pet_combat.is_some_and(|p| p.hp > 0.0));
                if alive {
                    let pos = self.wild_critters.iter().find(|w| w.id == id).map_or(from, |w| Vec3::from_array(w.pos));
                    self.events.push(SimEvent::Combat(CombatEffect::body_impact(pos)));
                    self.hit_pet_damage(id, s.damage, pierce);
                    self.enemy_area_hits(s, from, pierce, &mut nearby);
                }
                return false;
            }
            let CombatTarget::Citizen(id) = s.target else { unreachable!("{}", lang::tr("sim.melee.monster_must_targeted_population_city")) };
            let Some(ci) = self.citizens.index_of(id) else { return false };
            let c = &self.citizens[ci];
            if c.is_incapacitated() { return false; }
            let feet = c.pos;
            if s.remaining <= 0.0001 {
                let data = self.resources.vanilla.as_ref().expect_text("sim.melee.we_need_monster_template_close");
                let reach = m.range(data) + data.constants.battle.melee_margin;
                if !melee_reaches(&self.terrain, from, feet, reach) { return false; }
            }
            let point = feet + Vec3::Y * 1.1;
            self.advance_response(Defender::Resident(ci), from, s.remaining, dt, dt, &mut s.defense);
            if s.remaining > 0.0001 { return true; }
            if self.defended(Defender::Resident(ci), s.defense, point) { return false; }
            self.events.push(SimEvent::Combat(CombatEffect::body_impact(feet)));
            self.hit_citizen(ci, s.attacker, s.damage, pierce, abi::HIT_MELEE);
            self.enemy_area_hits(s, from, pierce, &mut nearby);
            false
        });
        self.melee_strikes = strikes;
    }

    //已交战或在视野内的居民可被波及，主目标不重复受击，副目标不另开防御窗口。
    fn enemy_area_hits(&mut self, strike: &MeleeStrike, from: Vec3, pierce: f32, nearby: &mut Vec<usize>) {
        let Some(area) = strike.area else { return };
        self.spatial.citizens.query_radius(from, area.radius, nearby);
        let mut hits = 0;
        for &i in nearby.iter() {
            if hits >= area.limit { break; }
            let c = &self.citizens[i];
            if matches!(strike.target, CombatTarget::Citizen(id) if id == c.id) || c.is_incapacitated()
                || c.pos.distance_squared(from) > area.radius * area.radius { continue; }
            if !self.enemy_memory.get(&strike.attacker).is_some_and(|m| m.aggro.contains_key(&c.id))
                && !combat_sight(&self.terrain, from, c.pos) { continue; }
            self.hit_citizen(i, strike.attacker, area.damage, pierce, abi::HIT_MELEE);
            hits += 1;
        }
        //战斗宠物也会被敌人的范围攻击波及，按宠物面板里的护甲结算；主目标宠物不重复扣血。
        let skip = if let CombatTarget::Pet(id) = strike.target { Some(id) } else { None };
        self.enemy_pet_hits(from, area.radius, area.damage, skip);
    }

    //扣除护甲后取整。明确指定最低伤害的动作允许零伤害，其余微量伤害按随机取零或一。
    pub(crate) fn damage_after_armor(&mut self, power: f32, armor: f32, minimum: Option<f32>) -> f32 {
        let damage = (power - armor).round();
        if let Some(floor) = minimum && damage <= floor { return floor; }
        if damage < 1.0 { (self.next_rand_u32() & 1) as f32 } else { damage }
    }

    //防御成功时不会进入这里。护甲抵消全部伤害仍算一次实际命中。
    pub(crate) fn hit_citizen(&mut self, ci: usize, attacker: u32, damage: f32, pierce: f32, kind: u32) {
        let armor = self.defense(&self.citizens[ci]) * (1.0 - pierce.min(1.0));
        let shield = self.citizens[ci].pavise(self);
        let extra_resistance = shield.map_or(0.0, |p| p.resistance);
        let received = shield.map_or(1.0, |p| p.received);
        let net_dmg = self.damage_after_armor(damage, armor, None) * received;
        let enemy = self.hostiles.index_of(attacker)
            .filter(|&j| self.hostiles[j].hp > 0.0 && !self.hostile_at_truce(&self.hostiles[j]));
        if let Some(j) = enemy {
            let data = self.resources.vanilla.as_ref().expect_text("sim.melee.we_need_monster_template_hit");
            let chance = self.hostiles[j].tuning(data).map_or(0.0, |def| {
                let chance = def.moves.infection_chance;
                if !def.moves.infection_resistable { return chance; }
                let resistance = self.job_benefits(&self.citizens[ci]).battle.debuff_resistance + extra_resistance;
                if resistance < 0.0 { chance * (1.0 - resistance) } else { chance - resistance }
            });
            if chance > 0.0 && self.citizens[ci].race != crate::CitizenRace::Construct
                && !self.has_condition_ward(ci, &self.resources.abilities.infection_wards)
                && (Self::draw_u32(&mut self.rng_state) % 100 + 1) as f32 <= chance * 100.0 {
                let [mut hours, extra] = data.constants.melee.infection_hours;
                if extra > 0.0 { hours += self.next_rand_f32() * extra; }
                let duration = hours * crate::calendar::SIM_SECONDS_PER_HOUR;
                let c = &mut self.citizens[ci];
                let kind = crate::buffs::BuffKind::UndeadInfection;
                if !c.buffs.has(kind) {
                    self.events.push(SimEvent::UndeadInfection { citizen_id: c.id, pos: c.pos });
                }
                c.buffs.apply(kind, duration, attacker);
                c.buffs.medical_rest_until = 0;
            }
        }
        if let Some(j) = enemy && self.citizens[ci].race != crate::CitizenRace::Construct
            && self.resources.sleep_rules().health.special.is_some() {
            let resources = self.resources.clone();
            if let Some(def) = self.hostiles[j].tuning(resources.vanilla.as_ref().unwrap()) {
                let mut resistance = None;
                for hit in def.moves.conditions.hits(attacker) {
                    let mut chance = hit.chance;
                    if hit.resistable {
                        let r = *resistance.get_or_insert_with(|| self.job_benefits(&self.citizens[ci]).battle.debuff_resistance + extra_resistance);
                        chance = if r < 0.0 { chance * (1.0 - r) } else { chance - r };
                    }
                    if chance > 0.0 && self.next_rand_f32() < chance { self.apply_condition(ci, hit.condition); }
                }
            }
        }
        let actual = self.resident_hit(ci, attacker, kind, net_dmg);
        if let Some(j) = enemy && actual > 0.0 {
            self.spatial.battle_hits.push((ci, attacker, actual));
            self.report_fight(ci, j, true);
        }
        let c = &mut self.citizens[ci];
        if c.trait_effects.hothead && c.hp > 0.0 && !c.is_incapacitated() {
            let rules = self.resources.vanilla.as_ref().expect_text("sim.melee.temper_needs_defined_state_attack").constants.battle.hothead;
            c.buffs.enrage(c.id, rules);
        }
        self.panic_on_hit(ci, attacker);
    }

    //持续失血只扣生命并记录受伤，避免每次跳血都打断抓举动作。
    pub(crate) fn lose_citizen_health(&mut self, ci: usize, net_dmg: f32) {
        let c = &self.citizens[ci];
        let remaining = (c.hp - net_dmg).max(0.0);
        if net_dmg > 0.0 && c.hp - net_dmg < c.max_hp * 0.75 {
            self.journal_note(ci, crate::town::journal::JournalEvent::Wounded, "");
        }
        self.citizens[ci].hp = remaining;
        self.warn_if_critical(ci, net_dmg);
    }

    //战斗和天气伤害共用倒地与救援流程，扣血本身不打断动作。
    pub(crate) fn apply_citizen_damage(&mut self, ci: usize, net_dmg: f32) {
        self.resident_hit(ci, 0, abi::HIT_OTHER, net_dmg);
    }
}
