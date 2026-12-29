use crate::{Citizen, CitizenRace, GameWorld, ResourceCatalog, buffs::BuffKind};
use crate::calendar::TICKS_PER_HOUR;
use serde::{Deserialize, Serialize};
use sh_assets::modifiers::affix::Kind as Affix;
use sh_assets::vanilla::medicine::{Ailment, DIAGNOSES, Rules, Pulse, Ranks, COLD, UNDEAD};

mod symptoms;

//伤病按模拟时钟计时，存读档、倒地和搬运都不会重置下一次发作。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Condition {
    id: usize,
    rank: f32,
    stacks: u8,
    expires: u64,
    next: u64,
    collapses: u8,
}

//从游戏小时换算为固定模拟步。
pub(crate) fn ticks(hours: f32) -> u64 {
    (hours * TICKS_PER_HOUR as f32).round().max(1.0) as u64
}

//弱于病症的药仍能逐步缓解，差一级可以降低一级，差两级只能降低半级。
fn remaining(rank: f32, strength: u8) -> f32 {
    if strength == 0 { rank }
    else if rank <= f32::from(strength) { 0.0 }
    else { ((rank - (1.0 + f32::from(strength) - rank).exp2()) * 100_000.0).floor() / 100_000.0 }
}

impl Citizen {
    //疾病能暂时限制体质，不永久改动角色属性。
    pub fn condition_body(&self, resources: &ResourceCatalog) -> u8 {
        self.condition_stat(resources, self.potion_attribute(resources, 1, self.body.saturating_add(self.gear.affixes.value(Affix::Body) as u8).saturating_add(self.buffs.job_body)), |def| def.body) as u8
    }

    //心智影响勤勉、好奇和巧思，康复后自动恢复原值。
    pub fn condition_mind(&self, resources: &ResourceCatalog) -> u8 {
        self.condition_stat(resources, self.potion_attribute(resources, 0, self.mind.saturating_add(self.gear.affixes.value(Affix::Mind) as u8)), |def| def.mind) as u8
    }

    //勇气、意志、同情心和灵感共用当前精神。
    pub fn condition_spirit(&self, resources: &ResourceCatalog) -> u8 {
        self.condition_stat(resources, self.potion_attribute(resources, 2, self.spirit.saturating_add(self.gear.affixes.value(Affix::Spirit) as u8)), |def| def.spirit) as u8
    }

    //同一病症的层数和剩余等级只保留一份，供属性和面板共同使用。
    pub fn conditions<'a>(&'a self, resources: &'a ResourceCatalog) -> impl Iterator<Item = (&'a Ailment, f32, u8)> + 'a {
        self.buffs.conditions.iter().map(move |state| {
            let def = &resources.sleep_rules().health.special.as_ref().unwrap().conditions[state.id];
            (def, state.rank, state.stacks)
        })
    }

    //按稳定标识顺序合并属性，避免施加顺序影响联机结果。
    pub(crate) fn condition_stat(&self, resources: &ResourceCatalog, base: f32, modifier: impl Fn(&Ailment) -> sh_assets::vanilla::medicine::Modifier) -> f32 {
        self.conditions(resources).fold(base, |v, (def, _, n)| modifier(def).apply(v, n)).max(0.0)
    }

    //药物、床边魔法与战斗治疗受相同的治疗抑制影响。
    pub(crate) fn healing_received(&self, resources: &ResourceCatalog, state: &crate::mod_state::ModState) -> f32 {
        let base = state.resident_effects(resources, self).rates.healing;
        self.conditions(resources).fold(base, |scale, (def, _, n)| scale * def.healing.powi(n as i32))
    }

    //生命上限损失按当前难度封顶。只在伤病、职业或补剂改变时重算。
    pub(crate) fn update_health_reduction(&mut self, resources: &ResourceCatalog, mode: usize) {
        let cold = self.buffs.cold_wound.map_or(0.0, |(rule, n)| rule.hp_penalty * f32::from(n));
        let loss = self.conditions(resources).fold(cold, |total, (def, _, n)| total + def.hp_loss * f32::from(n));
        self.buffs.health_reduction = resources.sleep_rules().health.special.as_ref().map_or(loss, |r| loss.min(r.hp_limits[mode]));
    }

    //满血也可能需要净化，长时间没有进展时暂时结束卧床。
    pub fn needs_condition_care(&self, world: &GameWorld) -> bool {
        (self.buffs.medical_rest_until == 0 || self.buffs.medical_rest_until > world.tick_count)
            && world.resources.sleep_rules().health.special.is_some()
            && (self.buffs.cold_wound.is_some() || self.conditions(&world.resources).any(|(d, _, _)| !d.only_cleanse)
                || self.buffs.has(BuffKind::UndeadInfection))
    }

    //每类只按最严重的一种伤病估价，同类弱伤不会挤占其他病症的优先级。
    pub(crate) fn diagnosis(&self, resources: &ResourceCatalog) -> [f32; DIAGNOSES.len()] {
        let mut ranks = [0.0_f32; DIAGNOSES.len()];
        if let Some((rule, _)) = self.buffs.cold_wound { ranks[COLD] = f32::from(rule.rank); }
        if let Some(buff) = self.buffs.active.iter().find(|b| b.kind == BuffKind::UndeadInfection)
            && let Some(rules) = &resources.sleep_rules().health.special {
            ranks[UNDEAD] = if buff.attribute_bonus > 0.0 { buff.attribute_bonus } else { rules.undead_rank };
        }
        for (def, rank, _) in self.conditions(resources) {
            if !def.only_cleanse { ranks[def.category] = ranks[def.category].max(rank); }
        }
        ranks
    }

    //牧师按权重和病情选择可处理的最紧急一类。
    pub(crate) fn first_cure(&self, resources: &ResourceCatalog, rules: &Rules, strengths: &Ranks) -> Option<usize> {
        let ranks = self.diagnosis(resources);
        (0..ranks.len()).filter(|&k| strengths[k] > 0 && ranks[k] > 0.0)
            .max_by(|&a, &b| (ranks[a] * rules.priorities[a]).total_cmp(&(ranks[b] * rules.priorities[b])))
    }
}

impl GameWorld {
    //只允许目录中声明的病症影响活体，无法识别的标识不会改动模拟或随机数。
    pub fn inflict_condition(&mut self, citizen_id: u32, uri: &str) -> bool {
        let Some(index) = self.citizens.index_of(citizen_id) else { return false };
        let Some(id) = self.resources.sleep_rules().health.special.as_ref().and_then(|r| r.condition(uri)) else { return false };
        self.apply_condition(index, id)
    }

    //同类互斥病症只保留更重的一种，相同病症按定义叠层、刷新或延长时长。
    pub(crate) fn apply_condition(&mut self, i: usize, id: usize) -> bool {
        if self.citizens[i].race == CitizenRace::Construct { return false; }
        let resources = self.resources.clone();
        let rules = resources.sleep_rules().health.special.as_ref().unwrap();
        let def = &rules.conditions[id];
        let c = &self.citizens[i];
        if let Some(origin) = self.birth_kingdom(c) {
            let kingdom = &resources.vanilla.as_ref().unwrap().kingdoms[origin as usize];
            if c.race == kingdom.race && kingdom.customs.as_ref().is_some_and(|r| r.immune[def.category]) {
                return false;
            }
        }
        if resources.abilities.wards.get(&id).is_some_and(|slots| self.has_condition_ward(i, slots)) { return false; }
        if self.citizens[i].buffs.ward_until > self.tick_count && resources.tonics().blocked.contains(&def.uri) { return false; }
        let states = &self.citizens[i].buffs.conditions;
        if def.unique && states.iter().any(|s| s.id != id && rules.conditions[s.id].category == def.category
            && s.rank >= f32::from(def.rank)) { return false; }
        let duration = def.duration.map(|[base, jitter]| ticks(if jitter > 0.0 { base + self.next_rand_f32() * jitter } else { base }));
        let now = self.tick_count;
        let c = &mut self.citizens[i];
        c.buffs.medical_rest_until = 0;
        if def.category == UNDEAD {
            let seconds = duration.unwrap() as f32 * crate::calendar::FIXED_TICK_DT;
            c.buffs.apply(BuffKind::UndeadInfection, seconds, 0);
            return true;
        }
        let states = &mut c.buffs.conditions;
        if def.unique {
            states.retain(|s| {
                let old = &rules.conditions[s.id];
                if s.id == id || old.category != def.category { return true; }
                if old.erase_thought && let Some(key) = &old.thought { c.thoughts.retain(|t| &t.key != key); }
                false
            });
        }
        let mut immediate = false;
        let position = states.binary_search_by_key(&id, |s| s.id);
        let stacks = match position {
            Ok(k) => {
                let s = &mut states[k];
                s.stacks = s.stacks.saturating_add(1).min(def.stacks);
                s.rank = f32::from(def.rank);
                if let Some(dt) = duration { s.expires = if def.extend { s.expires } else { now } + dt; }
                s.stacks
            }
            Err(k) => {
                let next = def.pulse.map_or(u64::MAX, |(_, hours, start)| {
                    immediate = start;
                    if start { now } else { now + ticks(hours) }
                });
                states.insert(k, Condition { id, rank: f32::from(def.rank), stacks: 1,
                    expires: duration.map_or(u64::MAX, |dt| now + dt), next, collapses: 0 });
                1
            }
        };
        if def.visual.is_some() && (position.is_err() || def.repeat_effect) {
            self.events.push(crate::SimEvent::ConditionEffect { pos: c.pos, effect: id });
        }
        if position.is_err() { self.condition_started(i, def); }
        if stacks == def.stacks && let Some((target, chance)) = def.evolve && self.next_rand_f32() < chance
            && self.apply_condition(i, target) { return true; }
        self.refresh_citizen_health(i);
        if immediate { self.advance_conditions(i); }
        true
    }

    //药品同时处理所有匹配类别，床边法术每次只传入选中的类别。
    pub(crate) fn cure_conditions(&mut self, i: usize, strengths: &Ranks) {
        let resources = self.resources.clone();
        let Some(rules) = &resources.sleep_rules().health.special else { return };
        let c = &mut self.citizens[i];
        for s in &mut c.buffs.conditions {
            let def = &rules.conditions[s.id];
            if !def.only_cleanse { s.rank = remaining(s.rank, strengths[def.category]); }
        }
        while let Some(k) = c.buffs.conditions.iter().position(|s| s.rank <= 0.0) {
            c.end_condition(&resources, k);
        }
        if let Some((rule, _)) = &mut c.buffs.cold_wound {
            rule.rank = remaining(f32::from(rule.rank), strengths[COLD]).ceil() as u8;
            if rule.rank == 0 { c.buffs.cold_wound = None; }
        }
        if strengths[UNDEAD] > 0 {
            c.buffs.active.retain_mut(|b| {
                if b.kind != BuffKind::UndeadInfection { return true; }
                let rank = if b.attribute_bonus > 0.0 { b.attribute_bonus } else { rules.undead_rank };
                b.attribute_bonus = remaining(rank, strengths[UNDEAD]);
                b.attribute_bonus > 0.0
            });
        }
        c.buffs.medical_rest_until = 0;
        self.refresh_citizen_health(i);
    }

    //近战感染也要检查仍有效的防护状态。
    pub(crate) fn has_condition_ward(&self, i: usize, slots: &[usize]) -> bool {
        let target = crate::mod_combat::Unit::citizen(self.citizens[i].id);
        slots.iter().any(|&slot| self.mod_state.battle.status(target, slot, self.tick_count).1 > 0)
    }

    //获得防护时只清除定义列出的病症，不改变同类其他毒素的持续时间。
    pub(crate) fn clear_blocked_conditions(&mut self, i: usize, blocked: &[usize]) {
        let c = &mut self.citizens[i];
        let rules = self.resources.sleep_rules().health.special.as_ref().unwrap();
        for k in (0..c.buffs.conditions.len()).rev() {
            if blocked.contains(&c.buffs.conditions[k].id) { c.end_condition(&self.resources, k); }
        }
        if blocked.iter().any(|&id| rules.conditions[id].category == UNDEAD) {
            c.buffs.active.retain(|b| b.kind != BuffKind::UndeadInfection);
        }
        self.refresh_citizen_health(i);
    }

    //没有到期或发作的病症只做时钟比较，不扫描定义、不分配临时容器。
    pub(crate) fn advance_conditions(&mut self, i: usize) {
        let now = self.tick_count;
        while let Some(k) = self.citizens[i].buffs.conditions.iter().position(|s| s.expires <= now || s.next <= now) {
            let c = &mut self.citizens[i];
            let state = &mut c.buffs.conditions[k];
            let def = &self.resources.sleep_rules().health.special.as_ref().unwrap().conditions[state.id];
            if state.expires <= now {
                if def.lose_stacks > 0 && state.stacks > def.lose_stacks {
                    state.stacks -= def.lose_stacks;
                    state.expires += ticks(def.duration.unwrap()[0]);
                    self.refresh_citizen_health(i);
                    continue;
                }
                let next = def.on_expire;
                let final_hit = match def.pulse {
                    Some((Pulse::Damage { amount, fraction, floor, final_pulse: true, .. }, _, _))
                        if c.hp > 0.0 && c.guts_ticks == 0 =>
                        (amount + c.max_hp * fraction).min(c.hp - (c.max_hp * floor).max(1.0)),
                    _ => 0.0,
                };
                c.end_condition(&self.resources, k);
                self.refresh_citizen_health(i);
                if final_hit > 0.0 { self.apply_citizen_damage(i, final_hit); }
                if let Some(target) = next { self.apply_condition(i, target); }
                continue;
            }
            let (pulse, period, _) = def.pulse.unwrap();
            state.next += ticks(period);
            match pulse {
                Pulse::Infection { target, chance } => {
                    if c.tonic_cd_hours <= 0.0 && c.buffs.magic_treated_until <= now && self.next_rand_f32() < chance {
                        self.apply_condition(i, target);
                    }
                }
                Pulse::Damage { fraction, amount, floor, collapses, .. } if c.hp > 0.0 && c.guts_ticks == 0 => {
                    let min = if state.collapses >= collapses { (c.max_hp * floor).max(1.0) } else { 0.0 };
                    let damage = (amount + c.max_hp * fraction).min(c.hp - min);
                    if damage >= c.hp { state.collapses += 1; }
                    if damage > 0.0 { self.apply_citizen_damage(i, damage); }
                }
                Pulse::Hunger(amount) => c.food_energy = (c.food_energy + amount).max(1.0),
                Pulse::Sleep(amount) => c.sleepiness += amount,
                _ => {}
            }
        }
    }
}
