use std::collections::BTreeMap;
use sh_assets::native::{Point, automation::{AutoWork, Number, Priority, Stage}};
use crate::{Citizen, CitizenTask, GameWorld, ResourceId, mod_components};
use super::WorkIssue;

//各城本轮独立记账，避免多人同时领取最后一批原料或重复补同一个库存缺口。
#[derive(Default)]
struct Town {
    active: BTreeMap<usize, u32>,
    needed: BTreeMap<ResourceId, u32>,
    expected: BTreeMap<ResourceId, u32>,
    stock: Option<Vec<u32>>,
}

impl Town {
    //在制数量按固定产量估算，实际品质、额外产出和产量补丁仍在完工时结算。
    fn record(&mut self, w: &GameWorld, slot: usize, mut secured: u32) {
        *self.active.entry(slot).or_default() += 1;
        let plan = &w.resources.mod_work[slot];
        for &(item, n) in &plan.inputs {
            let left = n.saturating_sub(secured);
            secured = secured.saturating_sub(n);
            let total = self.needed.entry(item).or_default();
            *total = total.saturating_add(left);
        }
        for &(item, n) in &plan.outputs {
            let total = self.expected.entry(item).or_default();
            *total = total.saturating_add(n);
        }
    }

    //同城手动安排的工作也占用原料、工位和在制名额。
    fn collect(w: &GameWorld, owner: u8) -> Self {
        let mut town = Self::default();
        for c in &w.citizens {
            if c.owner == owner && let CitizenTask::ModWork { slot, activity, .. } = c.task {
                town.record(w, slot, activity.secured());
            }
        }
        town
    }

    //无耗材且没有库存目标的行为不扫描货源。
    fn check(&mut self, w: &GameWorld, owner: u8, slot: usize, rule: &AutoWork) -> Result<(), WorkIssue> {
        if rule.max_active.is_some_and(|n| self.active.get(&slot).copied().unwrap_or(0) >= n.get()) {
            return Err(WorkIssue::Limit);
        }
        let plan = &w.resources.mod_work[slot];
        if plan.inputs.is_empty() && rule.maintain.is_none() { return Ok(()); }
        let stock = self.stock.get_or_insert_with(|| w.physical_stock(owner));
        let available = |item: ResourceId| stock[item.0 as usize].saturating_sub(*self.needed.get(&item).unwrap_or(&0));
        if let (Some(product), Some(target)) = (rule.product, &rule.maintain)
            && available(product).saturating_add(*self.expected.get(&product).unwrap_or(&0)) >= target.count.get() {
            return Err(WorkIssue::Satisfied);
        }
        if plan.inputs.iter().any(|&(item, n)| available(item) < n) { return Err(WorkIssue::MissingInput); }
        Ok(())
    }
}

//候选区按居民复用，只有本轮涉及的城镇才建立物料统计。
#[derive(Default)]
pub(crate) struct Dispatch {
    towns: BTreeMap<u8, Town>,
    candidates: Vec<(i64, usize, Option<u32>)>,
}

impl Dispatch {
    //同阶段先试高优先级工作，同分按绑定顺序。工位占用或缺料时继续尝试下一项。
    pub(crate) fn assign(&mut self, w: &mut GameWorld, i: usize, stage: Stage) -> bool {
        let schedule = &w.resources.mod_schedule;
        if schedule.jobs.is_empty() { return false; }
        let c = &w.citizens[i];
        let owner = c.owner;
        let Some(stages) = schedule.jobs.get(c.job.alias(&w.resources)) else { return false };
        self.candidates.clear();
        for &slot in &stages[stage as usize] {
            let rule = schedule.rules[slot].as_ref().unwrap();
            if let Ok((priority, target)) = w.auto_candidate(c, slot, rule) {
                self.candidates.push((priority, slot, target));
            }
        }
        if self.candidates.is_empty() { return false; }
        self.candidates.sort_unstable_by_key(|&(score, slot, _)| (std::cmp::Reverse(score), slot));
        let town = self.towns.entry(owner).or_insert_with(|| Town::collect(w, owner));
        for &(_, slot, target) in &self.candidates {
            let rule = schedule.rules[slot].as_ref().unwrap();
            if town.check(w, owner, slot, rule).is_err() { continue; }
            let Ok(station) = w.plan_work_for(i, slot, &[], target) else { continue };
            town.record(w, slot, 0);
            w.start_mod_work(i, slot, station, true);
            return true;
        }
        false
    }
}

impl GameWorld {
    //已挂载的手动组件也可以使用定义默认值，未挂载时不满足条件。
    pub(crate) fn policy_number(&self, c: &Citizen, n: &Number) -> Option<i64> {
        let key = mod_components::key(sh_assets::components::Kind::Citizen, c.id);
        let row = self.mod_state.components.read(key, &n.component);
        if row.is_none() && !n.automatic { return None; }
        Some(row.and_then(|v| v.numbers.get(&n.field)).copied().unwrap_or(n.default))
    }

    //权重可由居民组件动态提供，非正数停用自动派工。
    pub fn mod_auto_priority(&self, c: &Citizen, slot: usize) -> i64 {
        let Some(Some(rule)) = self.resources.mod_schedule.rules.get(slot) else { return 0 };
        if self.resources.native.hooks(Point::Work)[slot].def.subject != c.job.alias(&self.resources) { return 0; }
        match &rule.priority {
            Priority::Fixed(n) => n.get().into(),
            Priority::Field(n) => self.policy_number(c, n).unwrap_or(0).max(0),
        }
    }

    //使用绝对模拟步保存截止时间，暂停和读档时不丢失剩余时间。
    pub fn mod_auto_wait(&self, citizen: u32, slot: usize) -> u64 {
        self.mod_state.work_cooldowns.get(&citizen).and_then(|timers| timers.get(&slot))
            .map_or(0, |until| until.saturating_sub(self.tick_count))
    }

    //先检查不需要扫描工位、物资或道路的条件。跨午夜的时段按两个半开区间判断。
    fn auto_candidate(&self, c: &Citizen, slot: usize, rule: &AutoWork) -> Result<(i64, Option<u32>), WorkIssue> {
        let def = &self.resources.native.hooks(Point::Work)[slot].def;
        if c.job.alias(&self.resources) != def.subject || c.job_level < def.work.as_ref().unwrap().min_level {
            return Err(WorkIssue::Role);
        }
        let priority = self.mod_auto_priority(c, slot);
        if priority == 0 { return Err(WorkIssue::Disabled); }
        if rule.can_level && !self.job_can_level(c) { return Err(WorkIssue::Condition); }
        if let Some([start, end]) = rule.hours {
            let hour = self.calendar.hour as u8;
            let on_shift = if start < end { (start..end).contains(&hour) } else { hour >= start || hour < end };
            if !on_shift { return Err(WorkIssue::OffShift); }
        }
        if self.mod_auto_wait(c.id, slot) > 0 { return Err(WorkIssue::Cooldown); }
        for condition in &rule.when {
            let n = self.policy_number(c, &condition.value).ok_or(WorkIssue::Condition)?;
            if condition.min.is_some_and(|min| n < min) || condition.max.is_some_and(|max| n > max) {
                return Err(WorkIssue::Condition);
            }
        }
        let target = if let Some(field) = &rule.station_from {
            let n = self.policy_number(c, field).ok_or(WorkIssue::Condition)?;
            if n == 0 { None } else { Some(u32::try_from(n).map_err(|_| WorkIssue::NoStation)?) }
        } else { None };
        Ok((priority, target))
    }

    //窗口或批量计划器只预览本项可行性，最终人选仍由权威端统一调度。
    pub fn mod_auto_status(&self, c: &Citizen, slot: usize) -> Result<(), WorkIssue> {
        let rule = self.resources.mod_schedule.rules.get(slot).and_then(Option::as_ref).ok_or(WorkIssue::Manual)?;
        let (_, target) = self.auto_candidate(c, slot, rule)?;
        if self.current_order(c).0 != crate::PartyOrder::None { return Err(WorkIssue::Unavailable); }
        Town::collect(self, c.owner).check(self, c.owner, slot, rule)?;
        self.plan_mod_work(c.owner, c.id, slot, &[], target).map(|_| ())
    }
}
