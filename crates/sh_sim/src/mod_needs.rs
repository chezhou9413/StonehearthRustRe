use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use sh_assets::{native::Point, needs::Need};
use crate::{CitizenRace, GameWorld, ResourceId, mod_combat::Notice};

mod consume;
pub use consume::ConsumeNeed;

//每行按存档已核对的需求目录排序。初值没有变化的居民不分配记录。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct State {
    levels: BTreeMap<u32, Vec<u32>>,
    #[serde(skip)]
    revision: u64,
}

impl State {
    //需求整点结算，普通网络步无需扫描全部居民。
    pub(crate) fn changes(&mut self, current: &Self) -> Vec<(u32, Option<Vec<u32>>)> {
        if self.revision == current.revision { return Vec::new(); }
        let mut delta = Vec::new();
        self.levels.retain(|id, _| {
            if current.levels.contains_key(id) { return true; }
            delta.push((*id, None));
            false
        });
        for (&id, row) in &current.levels {
            if self.levels.get(&id) != Some(row) {
                self.levels.insert(id, row.clone());
                delta.push((id, Some(row.clone())));
            }
        }
        self.revision = current.revision;
        delta
    }

    //客机仅显示服务端结果，不执行阈值事件。
    pub(crate) fn apply(&mut self, delta: Vec<(u32, Option<Vec<u32>>)>) {
        for (id, row) in delta {
            if let Some(row) = row { self.levels.insert(id, row); }
            else { self.levels.remove(&id); }
        }
    }
}

//一次变动跨越多个阈值时只产生一条通知。
fn band(def: &Need, level: u32) -> u8 {
    if level <= def.critical { 2 } else if level <= def.threshold { 1 } else { 0 }
}

//以百分比统一汇总。零工速会导致已预约的工作永不完成，因此最低保留百分之一。
#[derive(Default)]
pub struct ResidentEffects {
    pub cold_resist: u8,
    pub heat_resist: u8,
    pub heatstroke_resist: bool,
    pub collapse_loss: f32,
    pub diligence: f32,
    pub curiosity: f32,
    pub inspiration: f32,
    pub speed: f32,
    pub courage: f32,
    pub willpower: f32,
    pub compassion: f32,
    pub stamina: f32,
    pub muscle: f32,
    pub menace: f32,
    pub happiness: f32,
    pub rates: Rates,
    work: f32,
    experience: f32,
    calories: f32,
}

//百分比修正在基础属性和固定加值结算后相乘。
pub struct Rates {
    pub speed: f32,
    pub diligence: f32,
    pub willpower: f32,
    pub stamina: f32,
    pub social_loss: f32,
    pub courage: f32,
    pub healing: f32,
}

impl Default for Rates {
    fn default() -> Self {
        Self { speed: 1.0, diligence: 1.0, willpower: 1.0, stamina: 1.0, social_loss: 1.0, courage: 1.0, healing: 1.0 }
    }
}

impl ResidentEffects {
    //同类修正按层数累加。
    fn add(&mut self, effects: sh_assets::needs::Modifiers, stacks: u32) {
        let levels = stacks as f32;
        self.cold_resist = self.cold_resist.max(effects.cold_resist);
        self.heat_resist = self.heat_resist.max(effects.heat_resist);
        self.heatstroke_resist |= effects.heatstroke_resist;
        self.collapse_loss += f32::from(effects.collapse_loss) * levels;
        //临时三围加成只参与当前派工与战斗，不能写回角色天赋。
        let mind = f32::from(effects.mind);
        let body = f32::from(effects.body);
        let spirit = f32::from(effects.spirit);
        self.diligence += (f32::from(effects.diligence) + mind * 10.0) * levels;
        self.curiosity += (f32::from(effects.curiosity) + mind * 10.0) * levels;
        self.inspiration += (f32::from(effects.inspiration) + spirit) * levels;
        self.speed += (f32::from(effects.speed) + body * 3.0) * levels;
        self.courage += (f32::from(effects.courage) + spirit * 10.0) * levels;
        self.willpower += (f32::from(effects.willpower) + spirit * 10.0) * levels;
        self.compassion += (f32::from(effects.compassion) + spirit * 10.0) * levels;
        self.stamina += (f32::from(effects.stamina) + body * 10.0) * levels;
        self.muscle += (f32::from(effects.muscle) + body * 10.0) * levels;
        self.menace += f32::from(effects.menace) * levels;
        self.happiness += f32::from(effects.happiness) * levels;
        let factor = |pct: i16| (1.0 + f32::from(pct) * 0.01).max(0.0);
        self.rates.speed *= factor(effects.speed_pct);
        self.rates.courage *= factor(effects.courage_pct);
        self.rates.healing *= factor(effects.healing_pct);
        self.rates.diligence *= factor(effects.diligence_pct);
        self.rates.willpower *= factor(effects.willpower_pct);
        self.rates.stamina *= factor(effects.stamina_pct);
        if effects.social_loss_pct != 0 {
            self.rates.social_loss *= factor(effects.social_loss_pct).powi(stacks as i32);
        }
        self.work += f32::from(effects.work_rate_pct) * levels;
        self.experience += f32::from(effects.experience_pct) * levels;
        self.calories += f32::from(effects.calorie_burn_pct) * levels;
    }

    //工作量按速率计算，和固定时长的动画分开。
    pub fn work_rate(&self) -> f32 { (1.0 + self.work * 0.01).max(0.01) }

    //负数修正最多抵消本次经验。
    pub fn experience_rate(&self) -> f32 { (1.0 + self.experience * 0.01).max(0.0) }

    //仅改变消耗，不能通过负消耗凭空补充食物。
    pub fn calorie_rate(&self) -> f32 { (1.0 + self.calories * 0.01).max(0.0) }
}

impl crate::mod_state::ModState {
    //每项需求取当前一档，严重档不重复叠加普通档。
    pub fn resident_effects(&self, r: &sh_assets::defs::ResourceCatalog, c: &crate::Citizen) -> ResidentEffects {
        let mut result = ResidentEffects::default();
        if c.race != CitizenRace::Construct && !r.needs.is_empty() {
            let levels = self.needs.levels.get(&c.id);
            for (slot, def) in r.needs.iter().enumerate() {
                match band(def, levels.map_or(def.initial, |row| row[slot])) {
                    2 => result.add(def.critical_effect, 1),
                    1 => result.add(def.threshold_effect, 1),
                    _ => {}
                }
            }
        }
        for (effect, stacks) in self.battle.resident_effects(c.id, r) { result.add(effect, stacks); }
        result
    }
}

impl GameWorld {
    //选中居民的需求值可供面板和权威端回调查询。
    pub fn mod_need_level(&self, id: u32, slot: usize) -> u32 {
        self.mod_state.needs.levels.get(&id).map_or_else(|| self.resources.needs[slot].initial, |row| row[slot])
    }

    //DLL 只能调整当前城镇的居民，操作在回调成功后按提交顺序执行。
    pub fn change_mod_need(&mut self, owner: u8, id: u32, slot: usize, amount: i64) {
        if let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner && c.race != CitizenRace::Construct) {
            self.update_need(i, slot, amount, None);
        }
    }

    //衰减与恢复经过同一范围检查。饮用品即使没有跨档也通知一次，以便应用额外效果。
    fn update_need(&mut self, i: usize, slot: usize, amount: i64, supply: Option<ResourceId>) {
        let c = &self.citizens[i];
        let def = &self.resources.needs[slot];
        let old = self.mod_need_level(c.id, slot);
        let value = i64::from(old).saturating_add(amount).clamp(0, i64::from(def.maximum)) as u32;
        if value == old { return; }
        let state = &mut self.mod_state.needs;
        state.levels.entry(c.id).or_insert_with(|| self.resources.needs.iter().map(|n| n.initial).collect())[slot] = value;
        state.revision = state.revision.wrapping_add(1);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if self.resources.native.hooks(Point::NeedChanged).is_empty() { return; }
        let (from, to) = (band(def, old), band(def, value));
        if from == to && supply.is_none() { return; }
        self.mod_state.notices.push(Notice {
            point: Point::NeedChanged, subject: def.id.clone(), actor: c.id, owner: c.owner,
            pos: c.pos.to_array(), input: value.into(),
            args: [old.into(), from.into(), to.into(), supply.map_or(-1.0, |id| id.0.into())],
        });
    }

    //按模拟小时批量结算，暂停时不衰减。清除已经离开世界的居民记录。
    pub(crate) fn decay_mod_needs(&mut self) {
        if self.resources.needs.is_empty() { return; }
        let state = &mut self.mod_state.needs;
        let alive: std::collections::HashSet<_> = self.citizens.iter().map(|c| c.id).collect();
        let len = state.levels.len();
        state.levels.retain(|id, _| alive.contains(id));
        if state.levels.len() != len {
            state.revision = state.revision.wrapping_add(1);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        for i in 0..self.citizens.len() {
            if self.citizens[i].race == CitizenRace::Construct { continue; }
            for slot in 0..self.resources.needs.len() {
                let need = &self.resources.needs[slot];
                let mut loss = need.decay_per_hour;
                if need.drink_satiety && let Some(effect) = self.citizens[i].buffs.exposure {
                    //按累计值取差，使每小时不足一点的额外消耗也能生效。
                    let hour = (self.tick_count / crate::calendar::TICKS_PER_HOUR % 100) as f64;
                    let hourly = f64::from(loss) * f64::from(effect.modifiers.drink_loss);
                    loss = (((hour + 1.0) * hourly).round() - (hour * hourly).round()) as u32;
                }
                if loss != 0 { self.update_need(i, slot, -i64::from(loss), None); }
            }
        }
    }
}
