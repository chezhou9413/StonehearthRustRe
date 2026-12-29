use std::collections::BTreeMap;
use serde::{Serialize, Deserialize};
use sh_assets::native::{Point, abi};
use crate::GameWorld;

mod damage;
mod skills;
mod summons;
pub(crate) use summons::BoundBeast;
mod targeting;
mod meals;

//实体类型参与存档键，宿主不向 DLL 返回世界内存地址。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Unit {
    pub enemy: bool,
    pub id: u32,
}

impl Unit {
    //居民和敌人使用各自的编号空间。
    pub fn citizen(id: u32) -> Self { Self { enemy: false, id } }
    //敌方状态不能转移到同编号的居民。
    pub fn hostile(id: u32) -> Self { Self { enemy: true, id } }

    //种类与 SELECT 使用相同的 ABI 编码。
    pub fn kind(self) -> u32 { if self.enemy { abi::ENTITY_HOSTILE } else { abi::ENTITY_CITIZEN } }
    //与居民状态一样，持久键不包含运行期内存地址。
    fn key(self) -> u64 { (u64::from(self.kind()) << 32) | u64::from(self.id) }
}

//定时状态记录最后一位施加者，叠层刷新时保留下一次脉冲的节拍。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Active {
    owner: u8,
    source: u32,
    stacks: u32,
    until: u64,
    next: Option<u64>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    focus: Vec<Focus>,
    statuses: BTreeMap<usize, Active>,
    cooldowns: BTreeMap<usize, u64>,
}

//每个包只更新自己的集火建议，同分时先登记的建议优先。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Focus {
    pub namespace: String,
    pub target: u32,
    pub priority: i32,
    pub until: u64,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
pub struct State {
    units: BTreeMap<u64, Entry>,
    #[serde(skip)] revision: u64,
    #[serde(skip)] due: u64,
}

//只为有人订阅的事件复制标识与数值，不在命中和状态循环中执行事件 DLL。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Notice {
    pub point: Point,
    pub subject: String,
    pub owner: u8,
    pub actor: u32,
    pub input: f64,
    pub args: [f64; 4],
    pub pos: [f32; 3],
}

impl State {
    //周期毒素每次跳伤增加一层衰弱，移动、威慑和恐慌判定读取相同的倍率。
    pub(crate) fn vigor(&self, id: u32, res: &sh_assets::defs::ResourceCatalog, movement: bool) -> f32 {
        let Some(entry) = self.units.get(&Unit::hostile(id).key()) else { return 1.0 };
        entry.statuses.iter().fold(1.0, |v, (&slot, state)| {
            let def = &res.abilities.statuses[slot];
            if def.restraint.is_some() { return 0.0; }
            let v = def.enemy_rates.map_or(v, |rates| v * f32::from(rates[usize::from(!movement)]) * 0.01);
            let Some(p) = def.pulse.filter(|p| p.weaken_pct > 0) else { return v };
            v * (1.0 - f32::from(p.weaken_pct) * 0.01).powi(state.stacks as i32)
        })
    }

    //调用方只读已编译的效果，不必把每位居民的属性计算转发给 DLL。
    pub(crate) fn resident_effects<'a>(&'a self, id: u32, r: &'a sh_assets::defs::ResourceCatalog)
        -> impl Iterator<Item = (sh_assets::needs::Modifiers, u32)> + 'a {
        self.units.get(&Unit::citizen(id).key()).into_iter().flat_map(|e| &e.statuses)
            .map(|(&slot, active)| (r.abilities.statuses[slot].resident, active.stacks))
    }

    //按受影响的角色同步，客户端不自行计算伤害或移除持续效果。
    pub(crate) fn changes(&mut self, current: &Self) -> Vec<(u64, Option<Entry>)> {
        let mut delta = Vec::new();
        if self.revision == current.revision { return delta; }
        self.units.retain(|key, _| {
            if current.units.contains_key(key) { return true; }
            delta.push((*key, None));
            false
        });
        for (&key, row) in &current.units {
            if self.units.get(&key) != Some(row) {
                delta.push((key, Some(row.clone())));
                self.units.insert(key, row.clone());
            }
        }
        self.revision = current.revision;
        delta
    }

    //应用服务端已确认的最终状态。
    pub(crate) fn apply(&mut self, delta: Vec<(u64, Option<Entry>)>) {
        for (key, row) in delta {
            if let Some(row) = row { self.units.insert(key, row); } else { self.units.remove(&key); }
        }
    }

    //只在选敌时读取仍有效的建议，不覆盖玩家命令。
    pub fn focus(&self, actor: u32, now: u64) -> Option<u32> {
        let row = self.units.get(&Unit::citizen(actor).key())?;
        row.focus.iter().filter(|f| f.until > now).min_by_key(|f| std::cmp::Reverse(f.priority)).map(|f| f.target)
    }

    //返回剩余层数与有效模拟步数。
    pub fn status(&self, target: Unit, slot: usize, tick: u64) -> (u32, u64) {
        self.units.get(&target.key()).and_then(|r| r.statuses.get(&slot))
            .map_or((0, 0), |s| (s.stacks, s.until.saturating_sub(tick)))
    }

    //技能冷却与普通攻击恢复分别记录。
    pub fn wait(&self, id: u32, slot: usize, tick: u64) -> u64 {
        self.units.get(&Unit::citizen(id).key()).and_then(|r| r.cooldowns.get(&slot))
            .map_or(0, |until| until.saturating_sub(tick))
    }
}

impl GameWorld {
    //战斗索引在本轮内有效，玩家命令也能选中本步刚创建的对象。
    fn unit_index(&self, unit: Unit) -> Option<usize> {
        if unit.enemy {
            self.hostiles.index_of(unit.id)
        } else {
            self.citizens.index_of(unit.id)
        }
    }

    //敌人必须仍处于敌对状态，居民不能已经倒地。
    fn active_unit(&self, unit: Unit) -> Option<usize> {
        let i = self.unit_index(unit)?;
        let alive = if unit.enemy {
            let m = &self.hostiles[i];
            m.hp > 0.0 && m.kind != crate::MonsterKind::TitanGary && !self.hostile_at_truce(m)
        } else { self.citizens[i].hp > 0.0 && !self.citizens[i].is_incapacitated() };
        alive.then_some(i)
    }

    //为主动操作与通知提供当前目标位置。
    fn unit_pos(&self, unit: Unit, i: usize) -> glam::Vec3 {
        if unit.enemy { glam::Vec3::from_array(self.hostiles[i].pos) } else { self.citizens[i].pos }
    }

    //按命名空间替换或撤销建议，冷却和状态独立保留。
    pub fn set_combat_focus(&mut self, id: u32, order: Focus) {
        let key = Unit::citizen(id).key();
        let state = &mut self.mod_state.battle;
        if order.target == 0 {
            let Some(row) = state.units.get_mut(&key) else { return };
            let Some(i) = row.focus.iter().position(|f| f.namespace == order.namespace) else { return };
            row.focus.remove(i);
            if row.focus.is_empty() && row.cooldowns.is_empty() && row.statuses.is_empty() { state.units.remove(&key); }
        } else {
            state.due = state.due.min(order.until);
            let orders = &mut state.units.entry(key).or_default().focus;
            if let Some(current) = orders.iter_mut().find(|f| f.namespace == order.namespace) { *current = order; }
            else { orders.push(order); }
        }
        self.battle_changed();
    }

    //全量存档与客机增量共用同一版号。
    fn battle_changed(&mut self) {
        self.mod_state.battle.revision = self.mod_state.battle.revision.wrapping_add(1);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //陷阱模型随状态消失，死亡和离开的单位不再渲染。
    pub fn restraint_model(&self, enemy: u32) -> Option<&str> {
        let row = self.mod_state.battle.units.get(&Unit::hostile(enemy).key())?;
        row.statuses.keys().find_map(|&i| self.resources.abilities.statuses[i].restraint.as_ref().map(|r| r.model.as_str()))
    }

    //层数到顶仍可刷新时限，但不会把脉冲推迟到效果结束以后。
    pub fn set_mod_status(&mut self, owner: u8, source: u32, target: Unit, slot: usize, remove: bool) {
        self.set_mod_status_scaled(owner, source, target, slot, remove, 1.0);
    }

    //按来源调整本次施加的持续时间，状态刷新和合成沿用同一倍率。
    fn set_mod_status_scaled(&mut self, owner: u8, source: u32, target: Unit, slot: usize, remove: bool, duration_mult: f32) {
        if !remove && duration_mult == 0.0 { return; }
        let Some(i) = self.active_unit(target) else { return };
        let resources = self.resources.clone();
        let def = &resources.abilities.statuses[slot];
        let key = target.key();
        if !remove && !def.excluded.is_empty() && self.mod_state.battle.units.get(&key)
            .is_some_and(|row| def.excluded.iter().any(|s| row.statuses.contains_key(s))) { return; }
        if !remove {
            for &other in &def.cleared {
                if self.mod_state.battle.status(target, other, self.tick_count).0 > 0 {
                    self.set_mod_status_scaled(owner, source, target, other, true, duration_mult);
                }
            }
        }
        let mut ticks = u64::from(def.ticks.get());
        if !remove && target.enemy && let Some(trap) = &def.restraint {
            let minute = crate::calendar::TICKS_PER_HOUR as f32 / 60.0;
            let base = ticks as f32 / minute - self.hostiles[i].max_hp.cbrt() * trap.health_factor;
            let jitter = self.next_rand_f32() * f32::from(trap.jitter_minutes);
            ticks = ((base.ceil().max(1.0) + jitter) * minute).round() as u64;
        }
        if !remove && !target.enemy && duration_mult != 1.0 {
            ticks = (ticks as f32 * duration_mult).round().clamp(1.0, u32::MAX as f32) as u64;
        }
        let state = &mut self.mod_state.battle;
        let (operation, value) = if remove {
            let Some(row) = state.units.get_mut(&key) else { return };
            let Some(old) = row.statuses.remove(&slot) else { return };
            if row.focus.is_empty() && row.statuses.is_empty() && row.cooldowns.is_empty() { state.units.remove(&key); }
            (abi::STATUS_CLEARED, old)
        } else {
            let statuses = &mut state.units.entry(key).or_default().statuses;
            let old = statuses.get(&slot);
            let operation = if old.is_some() { abi::STATUS_REFRESHED } else { abi::STATUS_GAINED };
            let stacks = old.map_or(1, |s| s.stacks.saturating_add(1)).min(def.max_stacks.map_or(1, |n| n.get()));
            let next = old.and_then(|s| s.next).or_else(|| def.pulse.as_ref().map(|p| self.tick_count + u64::from(p.interval.get())));
            let active = Active { owner, source, stacks, until: self.tick_count + ticks, next };
            statuses.insert(slot, active);
            state.due = state.due.min(active.until).min(next.unwrap_or(u64::MAX));
            (operation, active)
        };
        if !target.enemy && operation == abi::STATUS_GAINED && !def.blocked.is_empty() {
            self.clear_blocked_conditions(i, &def.blocked);
        }
        if operation == abi::STATUS_GAINED && let Some(pulse) = def.pulse.filter(|p| p.immediate) {
            self.mod_pulse(target, i, value, pulse);
        }
        if !target.enemy && operation == abi::STATUS_GAINED
            && let Some(stat) = self.resources.titles.supplies.get(&self.resources.abilities.statuses[slot].id).cloned() {
            self.record_stat(i, &stat, 1);
        }
        self.status_event(target, i, slot, value, operation);
        self.battle_changed();
        if !remove && let Some(&(partner, next)) = def.combined.iter()
            .find(|&&(other, _)| self.mod_state.battle.status(target, other, self.tick_count).0 > 0) {
            self.set_mod_status_scaled(owner, source, target, partner, true, duration_mult);
            self.set_mod_status_scaled(owner, source, target, slot, true, duration_mult);
            self.set_mod_status_scaled(owner, source, target, next, false, duration_mult);
            return;
        }
        if !remove && let Some(next) = &def.evolve
            && def.max_stacks.is_some_and(|n| value.stacks == n.get())
            && (next.chance == 1.0 || self.next_rand_f32() < next.chance) {
            self.set_mod_status_scaled(owner, source, target, slot, true, duration_mult);
            self.set_mod_status_scaled(owner, source, target, next.slot, false, duration_mult);
        }
    }

    //状态事件以目标为主体，移除时保留原施加者与最后层数。
    fn status_event(&mut self, unit: Unit, i: usize, slot: usize, s: Active, op: u32) {
        if self.resources.native.hooks(Point::StatusChanged).is_empty() { return; }
        self.mod_state.notices.push(Notice {
            point: Point::StatusChanged, subject: self.resources.abilities.statuses[slot].id.clone(),
            actor: unit.id, owner: s.owner, input: op.into(), pos: self.unit_pos(unit, i).to_array(),
            args: [unit.kind().into(), s.source.into(), s.stacks.into(), s.until.saturating_sub(self.tick_count) as f64],
        });
    }

    //在最近一次到期前直接跳过。读档后第一次执行时重建截止步。
    pub(crate) fn advance_mod_statuses(&mut self) {
        let now = self.tick_count;
        let state = &self.mod_state.battle;
        if state.units.is_empty() || state.due > now && !now.is_multiple_of(200) { return; }
        let mut changed = false;
        let mut due = u64::MAX;
        let mut updates = Vec::new();
        let mut units = std::mem::take(&mut self.mod_state.battle.units);
        units.retain(|key, row| {
            let unit = Unit { enemy: *key >> 32 == u64::from(abi::ENTITY_HOSTILE), id: *key as u32 };
            let Some(i) = self.unit_index(unit) else { changed = true; return false };
            row.focus.retain(|f| {
                if f.until <= now { changed = true; return false; }
                due = due.min(f.until);
                true
            });
            row.cooldowns.retain(|_, end| {
                if *end <= now { changed = true; return false; }
                due = due.min(*end);
                true
            });
            row.statuses.retain(|&slot, s| {
                let def = &self.resources.abilities.statuses[slot];
                if s.until <= now && let Some(count) = def.remove_stacks_on_expire
                    && s.stacks > count.get() {
                    s.stacks -= count.get();
                    s.until = now + u64::from(def.ticks.get());
                    changed = true;
                }
                let pulse = s.next.is_some_and(|t| t <= now);
                let expired = s.until <= now;
                if pulse && !expired && def.pulse.is_some_and(|p| p.weaken_pct > 0) {
                    s.stacks = (s.stacks + 1).min(def.max_stacks.map_or(1, |n| n.get()));
                }
                if pulse || expired { updates.push((unit, i, slot, *s, pulse, expired)); }
                if expired { return false; }
                if pulse {
                    s.next = self.resources.abilities.statuses[slot].pulse.as_ref().map(|p| now + u64::from(p.interval.get()));
                }
                due = due.min(s.until).min(s.next.unwrap_or(u64::MAX));
                true
            });
            !row.focus.is_empty() || !row.cooldowns.is_empty() || !row.statuses.is_empty()
        });
        self.mod_state.battle.units = units;
        self.mod_state.battle.due = due;
        if changed || !updates.is_empty() { self.battle_changed(); }
        for (unit, i, slot, s, pulse, expired) in updates {
            if pulse && let Some(p) = self.resources.abilities.statuses[slot].pulse {
                self.mod_pulse(unit, i, s, p);
            }
            if expired {
                self.status_event(unit, i, slot, s, abi::STATUS_EXPIRED);
                if let Some(next) = &self.resources.abilities.statuses[slot].on_expire {
                    let (to, chance) = (next.slot, next.chance);
                    if chance == 1.0 || self.next_rand_f32() < chance {
                        self.set_mod_status(s.owner, s.source, unit, to, false);
                    }
                }
            }
        }
    }
}
