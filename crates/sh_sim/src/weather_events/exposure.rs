use serde::{Deserialize, Serialize};
mod layers;
pub(crate) use layers::Secondary;
use sh_assets::vanilla::weather::exposure::{Damage, Exposure, Kind, Modifiers};

use crate::{Citizen, CitizenRace, CitizenTask, GameWorld, GearSlot, HostileUnit, calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR}};

const MINUTE: f32 = SIM_SECONDS_PER_HOUR / 60.0;

//天气切换后旧状态仍会持续一段时间，存档保留剩余时长和下次受伤时点。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) struct Active {
    pub modifiers: Modifiers,
    stacks: u16,
    decay: Option<Decay>,
    remaining: f32,
    damage: Option<Damage>,
    pulse: f32,
}

//按每次到期移除的层数重新计算，避免多次消退后累计误差。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Decay {
    base: Modifiers,
    duration: f32,
    remove: u16,
}

//衣物与寝具取较高一档，热餐还会单独减轻冻伤。
#[derive(Default)]
struct Protection {
    cold: u8,
    heat: u8,
    heatstroke: bool,
    warmth: u8,
}

impl Protection {
    //遮阳帽只阻止中暑，不能消除普通酷热的消耗。
    fn blocks(&self, effect: Modifiers) -> bool {
        if effect.rank == 0 { return false; }
        if effect.kind == Kind::Heatstroke { return self.heatstroke; }
        let rank = if effect.rank < 0 { self.cold.max(self.warmth) } else { self.heat };
        rank >= effect.rank.unsigned_abs()
    }
}

impl Citizen {
    //冻伤层数独立于当前气温，换衣或进入房间不会消除伤口。
    pub fn cold_wound_stacks(&self) -> u8 {
        self.buffs.cold_wound.map_or(0, |(_, stacks)| stacks)
    }

    //只有治疗等级达到伤口等级的药品才能治愈冻伤。
    pub fn can_cure_cold_wound(&self, rank: u8) -> bool {
        self.buffs.cold_wound.is_some_and(|(rule, _)| rank >= rule.rank)
    }

    //区分同级的普通天气、浸水与中暑状态。
    pub fn exposure_kind(&self) -> Option<Kind> {
        self.weather_effects().next().map(|e| e.kind)
    }

    //负值表示寒冷，正值表示炎热。
    pub fn exposure_rank(&self) -> i8 {
        self.buffs.exposure.map_or(0, |e| e.modifiers.rank)
    }

    //仅连续受到同一等级的天气才会累积。
    pub fn exposure_stacks(&self) -> u16 {
        self.buffs.exposure.as_ref().or_else(|| self.buffs.secondary_weather.first().map(|s| &s.active)).map_or(0, |e| e.stacks)
    }
}

impl Active {
    //同种天气叠层，跨类别时重置。
    fn next_stacks(current: Option<Self>, effect: &Exposure) -> u16 {
        current.filter(|e| e.modifiers.rank == effect.modifiers.rank && e.modifiers.kind == effect.modifiers.kind)
            .map_or(1, |e| e.stacks.saturating_add(1).min(effect.max_stacks))
    }

    //同级刷新只延长时效，避免每次天气检查都重复触发首次伤害。
    fn refresh(slot: &mut Option<Self>, effect: &Exposure, protection: &Protection, stacks: u16) {
        let rank = effect.modifiers.rank;
        let remaining = effect.duration * MINUTE;
        let level = if effect.modifiers.kind == Kind::Hail { u8::from(protection.heatstroke) }
            else if rank < 0 { protection.cold } else { protection.heat };
        let damage = effect.adjusted_damage(level, protection.warmth > 0);
        let modifiers = effect.modifiers.stacked(stacks);
        let decay = (effect.remove_on_expire < stacks).then_some(Decay {
            base: effect.modifiers, duration: remaining, remove: effect.remove_on_expire,
        });
        if let Some(old) = slot {
            if old.modifiers.rank == rank && old.modifiers.kind == effect.modifiers.kind {
                old.remaining = remaining;
                old.stacks = stacks;
                old.decay = decay;
                old.damage = damage;
                old.modifiers = modifiers;
                return;
            }
            if old.modifiers.kind == Kind::Heatstroke ||
                old.modifiers.rank.signum() == rank.signum() && old.modifiers.rank.unsigned_abs() > rank.unsigned_abs() {
                return;
            }
        }
        let pulse = damage.filter(|d| !d.immediate).map_or(0.0, |d| d.minutes * MINUTE);
        *slot = Some(Active { modifiers, stacks, decay, remaining, damage, pulse });
    }

    //每到一轮持续时间消退指定层数，返回是否已经完全解除。
    fn expired(&mut self, dt: f32) -> bool {
        self.remaining -= dt;
        if self.remaining > 0.0 { return false; }
        let Some(decay) = self.decay else { return true };
        self.stacks -= decay.remove;
        self.modifiers = decay.base.stacked(self.stacks);
        self.remaining += decay.duration;
        if self.stacks <= decay.remove { self.decay = None; }
        false
    }
}

//商旅和敌人按所属派系判断是否怕冷。屋顶阻止再次受影响，已有状态保留至自然消退。
#[derive(Clone, Copy, Default, Debug, Serialize, Deserialize)]
pub(crate) struct NpcClimate(Option<Active>);

impl NpcClimate {
    //只在天气检查时查询遮蔽，步行中的访客平时只推进状态时钟。
    pub(crate) fn update(&mut self, world: &GameWorld, population: &str, pos: [f32; 3],
        outfit: Option<&crate::campaigns_visitors::ShopOutfit>) -> f32 {
        if world.weather_events.npc_check && let Some(rules) = world.weather_definition(world.weather).exposure.as_ref()
            .and_then(|r| r.at(world.calendar.hour, world.calendar.is_night)) {
            let protection = outfit.map_or_else(Protection::default, |o| Protection {
                cold: o.cold, heatstroke: o.heatstroke, ..Protection::default()
            });
            Self::apply(&mut self.0, population, pos, &world.terrain, rules, world.calendar.is_night, &protection);
        }
        if self.0.as_mut().is_some_and(|e| e.expired(FIXED_TICK_DT)) { self.0 = None; }
        self.0.map_or(1.0, |e| e.modifiers.speed)
    }

    //地面野生动物、牧场牲畜和未登记的派系不使用来客与敌人的天气状态。
    fn apply(slot: &mut Option<Active>, population: &str, pos: [f32; 3], terrain: &crate::VoxelWorld,
        rules: &sh_assets::vanilla::weather::exposure::Rules, night: bool, protection: &Protection) {
        let effect = if night { rules.npc_night.as_ref().or(rules.npc.as_ref()) } else { rules.npc.as_ref() };
        let Some(effect) = effect else { return };
        let [x, y, z] = pos.map(|v| v.floor() as i32);
        if !rules.npc_populations.contains(population) || protection.blocks(effect.modifiers) || terrain.is_sheltered(x, y, z) { return; }
        let stacks = Active::next_stacks(*slot, effect);
        Active::refresh(slot, effect, protection, stacks);
    }
}

impl HostileUnit {
    //面板和实际战斗读取同一份临时属性。
    pub fn climate_modifiers(&self) -> Option<Modifiers> {
        self.buffs.exposure.map(|e| e.modifiers)
    }

    //天气转晴后也要继续倒计时，不能让中立队伍永久减速。
    pub(crate) fn advance_climate(&mut self, dt: f32) {
        if self.buffs.exposure.as_mut().is_some_and(|e| e.expired(dt)) { self.buffs.exposure = None; }
    }

    //近战、远程命中和详情面板共用天气修正后的攻击力。
    pub(crate) fn attack_power(&self) -> f32 {
        self.stats.power * self.buffs.weakened_power() * self.climate_modifiers().map_or(1.0, |m| m.attack)
    }
}

impl GameWorld {
    //实际卧床后才应用床铺保暖。预订床位或躺在地上不提供被褥。
    fn sleeping_cover(&self, c: &Citizen) -> u8 {
        if !c.is_incapacitated() && !matches!(c.task, CitizenTask::Sleep { in_bed: true, approach: Some(_), .. }) { return 0; }
        self.spatial.occupied_fixtures.get(&c.id).and_then(|&fi| self.furniture.get(fi))
            .and_then(|f| self.resources.find(&f.uri))
            .and_then(|id| self.resources.get(id).meta.furniture.as_ref())
            .map_or(0, |bed| bed.sleeping_cover)
    }

    //职业工装只在对应槽位仍然穿着时提供防护。
    fn protection(&self, c: &Citizen) -> Protection {
        let effects = self.mod_state.resident_effects(&self.resources, c);
        let mut cold = c.gear.bonuses.cold_resist.max(self.sleeping_cover(c));
        let mut heat = c.gear.bonuses.heat_resist.max(effects.heat_resist);
        let mut heatstroke = c.gear.bonuses.heatstroke_resist || effects.heatstroke_resist;
        for slot in [GearSlot::Torso, GearSlot::Helmet, GearSlot::Cape] {
            if let Some(item) = self.issued_gear(c, slot) {
                cold = cold.max(item.cold_resist);
                heat = heat.max(item.heat_resist);
                heatstroke |= item.heatstroke_resist;
            }
        }
        Protection { cold, heat, heatstroke, warmth: effects.cold_resist }
    }

    //面板与模组查询均返回当前实际防护。
    pub fn climate_protection(&self, c: &Citizen) -> (u8, u8) {
        let protection = self.protection(c);
        (protection.cold.max(protection.warmth), protection.heat)
    }

    //中暑与普通防暑分别判定。
    pub fn heatstroke_protected(&self, c: &Citizen) -> bool {
        self.protection(c).heatstroke
    }

    //水中状态离水即止。非致死冻伤不越过最低血线，中暑按正常受伤流程结算。
    pub(crate) fn advance_exposure(&mut self, i: usize, dt: f32, suspended: bool) {
        if !self.citizens[i].buffs.secondary_weather.is_empty() { self.advance_secondary(i, dt, suspended); }
        let c = &self.citizens[i];
        let Some(mut active) = c.buffs.exposure else { return };
        let expired = if active.modifiers.kind == Kind::Water {
            let p = c.cell_pos();
            !self.terrain.is_deep_water_swim(p.x, p.y, p.z)
                || !self.weather_definition(self.weather).exposure.as_ref().is_some_and(|r| r.in_water.is_some())
        } else { active.expired(dt) };
        let rank = active.modifiers.rank;
        let protected = match active.modifiers.kind {
            Kind::Heatstroke => c.gear.bonuses.heatstroke_resist,
            Kind::Soaked | Kind::Hail | Kind::Whiteout => false,
            _ if rank < 0 => c.gear.bonuses.cold_resist >= rank.unsigned_abs(),
            _ => c.gear.bonuses.heat_resist >= rank.unsigned_abs(),
        };
        if expired || protected
            || (self.tick_count + u64::from(c.id)).is_multiple_of(10) && self.protection(c).blocks(active.modifiers) {
            self.citizens[i].buffs.exposure = None;
            return;
        }
        if let Some(d) = active.damage {
            active.pulse -= dt;
            if active.pulse <= 0.0 {
                active.pulse += d.minutes * MINUTE;
                if !suspended && c.hp > 0.0 {
                    let amount = c.max_hp * d.amount;
                    if active.modifiers.kind == Kind::Heatstroke && d.minimum == 0.0 {
                        self.apply_citizen_damage(i, amount);
                    } else {
                        let floor = (c.max_hp * d.minimum).max(1.0);
                        if c.hp > floor { self.citizens[i].hp = (c.hp - amount).max(floor); }
                    }
                }
            }
        }
        self.citizens[i].buffs.exposure = Some(active);
    }

    //屋顶检查按天气间隔执行，寒水只在有对应规则时短间隔检查入水。
    pub(super) fn step_exposure(&mut self, dt: f32) {
        self.weather_events.npc_check = false;
        let Some(vanilla) = &self.resources.vanilla else { return };
        let slot = self.weather_slot(self.weather, 0);
        let Some(rules) = &vanilla.ecology.biome(self.biome).weather[slot].exposure else { return };
        self.weather_events.exposure_wait -= dt;
        let due = self.weather_events.exposure_wait <= 0.0;
        if !due && (rules.in_water.is_none() || !self.tick_count.is_multiple_of(10)) { return; }
        if due { self.weather_events.exposure_wait += rules.minutes * MINUTE; }
        //只复制共享目录指针，触发中暑时可以同时推进世界的随机序列。
        let vanilla = vanilla.clone();
        let Some(rules) = vanilla.ecology.biome(self.biome).weather[slot].exposure.as_ref().unwrap()
            .at(self.calendar.hour, self.calendar.is_night) else { return };
        if due && !rules.npc_populations.is_empty() {
            self.weather_events.npc_check = true;
            for m in &mut self.hostiles {
                if let Some(def) = m.tuning(&vanilla) {
                    NpcClimate::apply(&mut m.buffs.exposure, &def.population, m.pos, &self.terrain, rules, self.calendar.is_night, &Protection::default());
                }
            }
        }
        let outdoors = if self.calendar.is_night { rules.outdoors_night.as_ref().or(rules.outdoors.as_ref()) }
            else { rules.outdoors.as_ref() };
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.race == CitizenRace::Construct || c.is_incapacitated() || self.on_expedition(c) { continue; }
            let p = c.cell_pos();
            let water = rules.in_water.as_ref().filter(|_| self.terrain.is_deep_water_swim(p.x, p.y, p.z));
            if !due && (water.is_none() || c.buffs.exposure.is_some_and(|e| e.modifiers.kind == Kind::Water)) { continue; }
            let sheltered = self.terrain.is_sheltered(p.x, p.y, p.z);
            let protection = self.protection(c);
            if due && !sheltered && !rules.secondary.is_empty() {
                self.add_secondary(i, &rules.secondary, &protection);
            }
            let Some(effect) = water.or(if sheltered { rules.town.as_ref() } else { outdoors.or(rules.town.as_ref()) }) else { continue };
            if protection.blocks(effect.modifiers) { continue; }
            let mut stacks = Active::next_stacks(self.citizens[i].buffs.exposure, effect);
            let mut target = effect;
            if let Some(next) = &effect.evolution
                && stacks == effect.max_stacks && !protection.heatstroke && self.next_rand_f32() < next.chance {
                target = &next.effect;
                stacks = 1;
            }
            Active::refresh(&mut self.citizens[i].buffs.exposure, target, &protection, stacks);
            if let Some(rule) = effect.wound && stacks == effect.max_stacks
                && self.citizens[i].exposure_rank() == effect.modifiers.rank {
                self.try_frostbite(i, rule);
            }
        }
    }
}
