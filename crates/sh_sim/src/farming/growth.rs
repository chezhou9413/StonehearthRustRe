use sh_assets::i18n as lang;
use std::collections::BTreeSet;

use sh_assets::palette::{BiomeKind, Season};

use super::{FarmPlotCell, FarmPlotState};
use crate::calendar::{FIXED_TICK_DT, TICKS_PER_HOUR};
use crate::{CitizenTask, CropDef, CropId, GameWorld, MAX_TOWNS, SimEvent};

//记录本阶段的起止模拟步，保留小数以免多阶段累积舍入误差。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GrowthDeadline {
    start: f64,
    pub(super) due: f64,
}

impl GrowthDeadline {
    //阶段开始时锁定天气和城镇倍率，基础时长使用模拟秒。
    pub(crate) fn after(start: f64, duration: f32, rate: f32) -> Self {
        Self { start, due: start + f64::from(duration) / f64::from(FIXED_TICK_DT) / f64::from(rate) }
    }

    //播种时按当前群系的适宜季调整首阶段，后续自然推进采用作物基础周期。
    pub(super) fn sow(now: u64, def: &CropDef, biome: BiomeKind, season: Season, rate: f32) -> Self {
        Self::after(now as f64, def.stage_duration / def.growth_rate_in_biome(biome, season), rate)
    }

    //重新计时时先扣去自上次计时开始后经过的时间，再对余时应用新倍率。
    pub(crate) fn recalculate(&mut self, now: f64, duration: f32, rate: f32) {
        let left = (self.start + f64::from(duration) / f64::from(FIXED_TICK_DT) - now).max(0.0);
        self.start = now;
        self.due = now + left / f64::from(rate);
    }

    //树苗只需比较到期步，界面查看时才换算小时。
    pub(crate) fn due_by(self, tick: u64) -> bool {
        self.due <= tick as f64
    }

    //切换灌溉倍率只缩放剩余工时，反复开关不会重新开始当前阶段。
    pub(super) fn adjust_rate(&mut self, now: u64, previous: f32, next: f32) {
        let now = now as f64;
        if self.due <= now { return; }
        self.due = now + (self.due - now) * f64::from(previous) / f64::from(next);
    }

    //树苗和农田面板都按模拟步读取当前阶段余时。
    pub(crate) fn remaining_hours(self, tick: u64) -> f32 {
        ((self.due - tick as f64).max(0.0) / TICKS_PER_HOUR as f64) as f32
    }
}

impl FarmPlotState {
    //永久保鲜的成熟作物、枯株和空田都不占用计时队列。
    fn due_tick(self) -> Option<u64> {
        match self {
            Self::Growing { timer, .. } | Self::Renewing { timer: Some(timer), .. }
            | Self::Mature { rot_remaining: Some(timer), .. } =>
                Some(timer.due.ceil() as u64),
            _ => None,
        }
    }

    //自然成熟与催熟都从成熟模型所在阶段开始逐期计时。
    fn mature(def: &CropDef, start: f64, rate: f32) -> Self {
        let rot_remaining = def.rot_stage.map(|_| GrowthDeadline::after(start, def.stage_duration, rate));
        Self::Mature { crop: def.id, stage: def.mature_stage(), rot_remaining }
    }
}

//同一步按田格下标结算。索引由田格派生，不写进存档和网络包。
#[derive(Default, Debug)]
pub(crate) struct GrowthIndex {
    due: BTreeSet<(u64, usize)>,
    pub(super) harvest: BTreeSet<usize>,
    pub(super) soil: BTreeSet<usize>,
    rates: Option<(BiomeKind, Season, [f32; MAX_TOWNS])>,
    recalculate: bool,
}

impl GrowthIndex {
    //换包、转移归属和繁茂日生效时，按当前阶段重新计时。
    pub(crate) fn invalidate_rates(&mut self) {
        self.recalculate = true;
    }

    //读档、重连和撤田重排后从现有田格恢复到期顺序。
    pub(crate) fn rebuild(&mut self, plots: &[FarmPlotCell]) {
        self.due.clear();
        self.harvest.clear();
        self.soil.clear();
        for (i, plot) in plots.iter().enumerate() {
            self.insert(i, plot.state);
        }
    }

    //待收和待耕的田格各自保持原地块顺序。
    fn candidates(&mut self, state: FarmPlotState) -> Option<&mut BTreeSet<usize>> {
        match state {
            FarmPlotState::Mature { .. } | FarmPlotState::Withered { .. } => Some(&mut self.harvest),
            FarmPlotState::Untilled | FarmPlotState::TilledEmpty => Some(&mut self.soil),
            _ => None,
        }
    }

    //新划田地及读档时同时登记派工和生长时间。
    pub(crate) fn insert(&mut self, i: usize, state: FarmPlotState) {
        if let Some(set) = self.candidates(state) { set.insert(i); }
        if let Some(at) = state.due_tick() { self.due.insert((at, i)); }
    }

    //替换作物或收到联机差分时同步旧条目，只改预约无需重排。
    pub(crate) fn replace(&mut self, i: usize, old: FarmPlotState, new: FarmPlotState) {
        if std::mem::discriminant(&old) != std::mem::discriminant(&new) {
            if let Some(set) = self.candidates(old) { set.remove(&i); }
            if let Some(set) = self.candidates(new) { set.insert(i); }
        }
        let (before, after) = (old.due_tick(), new.due_tick());
        if before == after { return; }
        if let Some(at) = before { self.due.remove(&(at, i)); }
        if let Some(at) = after { self.due.insert((at, i)); }
    }
}

impl GameWorld {
    //按已分配的城镇填写倍率，未分配的编号不参与生长计算。
    fn town_growth_rates(&self) -> [f32; MAX_TOWNS] {
        let mut rates = [0.0; MAX_TOWNS];
        for town in &self.towns { rates[town.owner as usize] = town.crop_growth_mult(); }
        rates
    }

    //恢复快照时以存档季节和各城加成为基准，重建索引不改写已经保存的起止时间。
    pub(crate) fn restore_plant_timers(&mut self) {
        self.crop_growth.rebuild(&self.farm_plots);
        let rates = self.town_growth_rates();
        self.crop_growth.rates = Some((self.biome, self.season, rates));
        self.crop_growth.recalculate = false;
    }

    //农夫完成播种后才开始生长。
    pub(super) fn sow_plot(&mut self, i: usize, crop: CropId, level: u8) {
        let rate = self.crop_clock_rate() * self.town(self.farm_plots[i].owner).crop_growth_mult();
        let factor = self.farm_rate(self.farm_plots[i].zone_id, crop);
        let timer = GrowthDeadline::sow(self.tick_count, self.crops.get(crop), self.biome, self.season, rate * factor);
        let state = FarmPlotState::Growing { crop, stage: 0, timer };
        self.crop_growth.replace(i, self.farm_plots[i].state, state);
        let variants = self.crops.get(crop).mature_models.len() as u32;
        let mature_model = self.loot_count([0, variants]) as u8;
        let giant = self.crops.get(crop).giant.as_ref().filter(|g| level >= g.level).map(|g| (g.chance, g.scale));
        let giant_roll = giant.map(|_| self.next_rand_f32());
        let giant_scale = if let Some((chance, scale)) = giant && giant_roll.is_some_and(|roll| roll < chance) {
            scale + self.next_rand_f32() * 0.1 - 0.05
        } else { 1.0 };
        let p = &mut self.farm_plots[i];
        p.state = state;
        p.pollinated = false;
        p.fertilizer = None;
        p.giant_roll = giant_roll;
        p.quality = crate::storage::ItemQuality::Normal;
        p.mature_model = mature_model;
        p.giant_scale = giant_scale;
    }

    //灾害、动物啃食和催熟会使在途农活失效，只撤销指向此格的任务。
    pub(crate) fn replace_field_crop(&mut self, i: usize, state: FarmPlotState) {
        if let Some(id) = self.farm_plots[i].reserved_by
            && let Some(worker) = self.citizen_index_if(id, |c| matches!(c.task, CitizenTask::FarmWork { plot_idx, .. } | CitizenTask::Fertilize(super::FertilizeWork { plot_idx, .. }) if plot_idx == i))
        {
            crate::scheduler::interrupt_citizen_task(self, worker, false);
        }
        let plot = &mut self.farm_plots[i];
        self.crop_growth.replace(i, plot.state, state);
        plot.state = state;
        if matches!(state, FarmPlotState::TilledEmpty | FarmPlotState::Withered { .. }) { plot.fertilizer = None; }
        plot.reserved_by = None;
        self.farm_requests[plot.owner as usize] = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //保留耕地和选种，通知本城农夫补种。
    pub(crate) fn clear_field_crop(&mut self, i: usize) {
        self.replace_field_crop(i, FarmPlotState::TilledEmpty);
    }

    //催熟从现在开始计算可收获时间。
    pub(crate) fn force_crop_mature(&mut self, i: usize, crop: CropId) {
        let rate = self.crop_clock_rate() * self.town(self.farm_plots[i].owner).crop_growth_mult();
        let state = FarmPlotState::mature(self.crops.get(crop), self.tick_count as f64, rate);
        self.replace_field_crop(i, state);
    }

    //普通换天供下一阶段取样。适宜季切换、繁茂日和城镇生长加成才影响当前计时。
    fn refresh_growth_rates(&mut self, base: f32) {
        let rates = self.town_growth_rates();
        let current = (self.biome, self.season, rates);
        let previous = self.crop_growth.rates.replace(current).unwrap_or(current);
        let reset = std::mem::take(&mut self.crop_growth.recalculate) || previous.0 != self.biome;
        if !reset && previous == current { return; }
        let changed = std::array::from_fn(|i| reset || rates[i] != previous.2[i]);
        if changed.contains(&true) { self.recalculate_saplings(base, &changed); }
        for (_, i) in std::mem::take(&mut self.crop_growth.due) {
            //采收后的结果周期只按季节和灌溉调整，独立于幼苗生长加成。
            if let FarmPlotState::Renewing { timer: Some(timer), .. } = self.farm_plots[i].state {
                self.crop_growth.due.insert((timer.due.ceil() as u64, i));
                continue;
            }
            let factor = self.plot_rate(i);
            let plot = &mut self.farm_plots[i];
            let (crop, timer) = match &mut plot.state {
                FarmPlotState::Growing { crop, timer, .. }
                | FarmPlotState::Mature { crop, rot_remaining: Some(timer), .. } => (*crop, timer),
                _ => unreachable!("{}", lang::tr("sim.farming.growth_timed_fields_enter_due")),
            };
            let def = self.crops.get(crop);
            let owner = plot.owner as usize;
            if changed[owner] || def.is_preferred_in_biome(self.biome, previous.1) != def.is_preferred_in_biome(self.biome, self.season) {
                let duration = def.stage_duration / def.growth_rate_in_biome(self.biome, self.season);
                timer.recalculate(self.tick_count as f64, duration, base * rates[owner] * factor);
            }
            self.crop_growth.due.insert((timer.due.ceil() as u64, i));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //预约不会冻结生长和枯萎。未到期时无需扫描农田或改写田格。
    pub(crate) fn step_crop_growth(&mut self, base: f32) {
        if self.crop_growth.due.is_empty() && self.growing_saplings.is_empty() {
            self.crop_growth.rates = None;
            self.crop_growth.recalculate = false;
            return;
        }
        self.refresh_growth_rates(base);
        let now = self.tick_count;
        while let Some(&(at, i)) = self.crop_growth.due.first() && at <= now {
            let factor = self.plot_rate(i);
            let plot = &mut self.farm_plots[i];
            let rate = base * self.towns[plot.owner as usize].crop_growth_mult();
            let old = plot.state;
            plot.state = match old {
                FarmPlotState::Growing { crop, mut stage, mut timer } => {
                    let def = self.crops.get(crop);
                    while timer.due_by(now) && stage < def.mature_stage() {
                        stage += 1;
                        if stage < def.mature_stage() {
                            timer = GrowthDeadline::after(timer.due, def.stage_duration, rate * factor);
                        }
                    }
                    let dormant = stage >= def.mature_stage()
                        && def.renewal.is_some_and(|rule| rule.duration[self.season as usize].is_none());
                    let mature = !dormant && stage >= def.mature_stage();
                    self.events.push(SimEvent::FarmCropGrown { owner: plot.owner, pos: plot.world_center(), crop, mature });
                    if dormant {
                        FarmPlotState::Renewing { crop, timer: None }
                    } else if mature {
                        self.farm_requests[plot.owner as usize] = true;
                        FarmPlotState::mature(def, timer.due, rate)
                    } else {
                        FarmPlotState::Growing { crop, stage, timer }
                    }
                }
                FarmPlotState::Renewing { crop, timer: Some(timer) } => {
                    self.farm_requests[plot.owner as usize] = true;
                    self.events.push(SimEvent::FarmCropGrown {
                        owner: plot.owner, pos: plot.world_center(), crop, mature: true,
                    });
                    FarmPlotState::mature(self.crops.get(crop), timer.due, rate)
                }
                FarmPlotState::Mature { crop, stage, rot_remaining: Some(timer) } => {
                    let def = self.crops.get(crop);
                    let stage = stage + 1;
                    if Some(stage) == def.rot_stage {
                        self.farm_requests[plot.owner as usize] = true;
                        plot.fertilizer = None;
                        FarmPlotState::Withered { crop }
                    } else {
                        let next = GrowthDeadline::after(timer.due, def.stage_duration, rate);
                        FarmPlotState::Mature { crop, stage, rot_remaining: Some(next) }
                    }
                }
                _ => unreachable!("{}", lang::tr("sim.farming.empty_fields_dead_plants_should")),
            };
            self.crop_growth.replace(i, old, plot.state);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }
}
