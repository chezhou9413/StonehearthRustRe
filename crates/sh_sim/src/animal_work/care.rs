use sh_assets::i18n::ExpectText as _;
use sh_assets::defs::ResourceCatalog;

use super::{LivestockAnimal, LivestockKind};

impl LivestockAnimal {
    //已有照料的绵羊剪毛后直接按加速周期生长。
    pub(super) fn start_wool(&mut self, hours: f32, resources: &ResourceCatalog) {
        self.renewal_left = if self.care_hours > 0.0 {
            hours * resources.herding.shepherd(self.improved_care).renewal_multiplier
        } else { hours };
    }

    //进食获得普通关怀，不会冲掉或延长牧羊人亲手施加的强化关怀。
    pub(super) fn care(&mut self, resources: &ResourceCatalog, was_malnourished: bool, improved: bool) {
        if self.hp == 0 { return; }
        let rule = resources.herding.shepherd(improved || self.improved_care);
        if self.kind == LivestockKind::Sheep && self.growth_left <= 0.0 && !self.malnourished(resources) {
            if was_malnourished || self.care_hours <= 0.0 {
                self.renewal_left *= rule.renewal_multiplier;
            } else if improved && !self.improved_care {
                self.renewal_left *= rule.renewal_multiplier / resources.herding.shepherd(false).renewal_multiplier;
            }
        }
        if self.improved_care && !improved { return; }
        if self.care_hours <= 0.0 || self.improved_care != improved {
            self.care_pulse = rule.healing.map_or(0.0, |p| p.pulse_hours);
            if let Some(pulse) = rule.healing.filter(|p| p.immediate) {
                let health = self.stage(resources).animal.as_ref().expect_text("sim.animal_work.animals_cared_must_hatch").health;
                self.hp = self.hp.saturating_add(pulse.amount).min(health);
            }
        }
        self.improved_care = improved;
        self.care_hours = rule.care_hours;
    }

    //同级关怀续期保留治疗进度，结束时与最后一次定时治疗合并。
    pub(super) fn step_care(&mut self, resources: &ResourceCatalog, hours: f32, health: u8) {
        if self.care_hours <= 0.0 || self.hp == 0 { return; }
        self.care_hours = (self.care_hours - hours).max(0.0);
        if let Some(pulse) = resources.herding.shepherd(self.improved_care).healing {
            self.care_pulse -= hours;
            if self.care_pulse <= 0.0 || self.care_hours == 0.0 && pulse.on_end {
                self.hp = self.hp.saturating_add(pulse.amount).min(health);
                self.care_pulse += pulse.pulse_hours;
            }
        }
        if self.care_hours == 0.0 {
            self.improved_care = false;
            self.care_pulse = 0.0;
        }
    }
}
