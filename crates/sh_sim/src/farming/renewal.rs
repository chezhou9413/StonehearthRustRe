use sh_assets::palette::Season;
use super::{FarmPlotState, GrowthDeadline, plot_indices};
use crate::{CropId, GameWorld};

impl GameWorld {
    //当季结果时长由作物定义和田间水分共同决定。休耕或换种后不再留株。
    pub(super) fn after_harvest(&self, index: usize, crop: CropId) -> FarmPlotState {
        let plot = &self.farm_plots[index];
        let Some(rule) = self.crops.get(crop).renewal else { return FarmPlotState::TilledEmpty };
        let zone = self.farm_zones.binary_search_by_key(&plot.zone_id, |z| z.id).expect("田格应属于现有农田");
        let zone = &self.farm_zones[zone];
        if zone.crop != Some(crop) { return FarmPlotState::TilledEmpty; }
        let timer = rule.duration[self.season as usize].map(|seconds| {
            let rate = zone.water.factor(&self.resources.water, Some(crop));
            GrowthDeadline::after(self.tick_count as f64, seconds, rate)
        });
        FarmPlotState::Renewing { crop, timer }
    }

    //换种时休眠株没有最后一茬可采，立即腾出田格，保留普通作物的原有收获流程。
    pub(crate) fn clear_unripe_perennials(&mut self, zone: u32) {
        for i in plot_indices(&self.farm_plots, zone) {
            if let FarmPlotState::Growing { crop, .. } | FarmPlotState::Renewing { crop, .. } = self.farm_plots[i].state
                && self.crops.get(crop).renewal.is_some()
            {
                self.clear_field_crop(i);
            }
        }
    }

    //只在换季时访问在田植株。连续结果季按未完成比例变速，休眠结束后重新开花。
    pub(crate) fn change_fruiting_season(&mut self, previous: Season) {
        for i in 0..self.farm_plots.len() {
            let state = self.farm_plots[i].state;
            let next = match state {
                FarmPlotState::Mature { crop, .. } => {
                    if !self.crops.get(crop).renewal.is_some_and(|r| r.shed[self.season as usize]) { continue; }
                    self.after_harvest(i, crop)
                }
                FarmPlotState::Renewing { crop, timer } => {
                    let rule = self.crops.get(crop).renewal.expect("结果中的作物应具有再生周期");
                    match (timer, rule.duration[previous as usize], rule.duration[self.season as usize]) {
                        (Some(mut clock), Some(before), Some(after)) => {
                            clock.adjust_rate(self.tick_count, after, before);
                            FarmPlotState::Renewing { crop, timer: Some(clock) }
                        }
                        _ => self.after_harvest(i, crop),
                    }
                }
                _ => continue,
            };
            if state != next { self.replace_field_crop(i, next); }
        }
    }
}
