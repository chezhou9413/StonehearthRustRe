use sh_assets::i18n as lang;
use super::*;
use sh_assets::activities::Discovery;

impl GameWorld {
    //按群系分别归一化两组候选。等级只影响组内概率，不影响本地与异地的比例。
    fn discover(&mut self, i: usize, prize: &Discovery) -> bool {
        let crops = self.crops.clone();
        let Some(defs) = &crops.planters else { return false };
        let c = &self.citizens[i];
        let owner = c.owner;
        let biome = &self.resources.biomes[self.biome.slot as usize].id;
        let native = self.resources.activities.native.get(biome);
        let mut groups = [Vec::new(), Vec::new()];
        let mut count = 0;
        for plant in &defs.crops {
            if plant.hidden || plant.category != prize.category || self.crop_known(owner, &plant.key) { continue; }
            count += 1;
            let Some(diff) = c.job_level.saturating_add(1).checked_sub(plant.level) else { continue };
            let group = usize::from(!native.is_some_and(|s| s.contains(&plant.key)));
            groups[group].push((plant, u32::from(diff).pow(2) + 2));
        }
        let mut weights = prize.weights.map(u32::from);
        let mut none = u32::from(prize.none);
        for k in 0..2 {
            if groups[k].is_empty() {
                if prize.miss[k] { none += weights[k]; }
                weights[k] = 0;
            }
        }
        let total = none + weights[0] + weights[1];
        if total == 0 { return false; }
        let roll = self.next_rand_u32() % total;
        if roll < none { return false; }
        let choices = &groups[usize::from(roll >= none + weights[0])];
        let mut pick = self.next_rand_u32() % choices.iter().map(|(_, n)| n).sum::<u32>();
        for &(crop, weight) in choices {
            if pick < weight {
                if !self.unlock_crop_for(owner, &crop.key) { return false; }
                let name = &self.resources.get(crop.item).display_name;
                let title = if count == 1 { lang::tr("sim.activities.crop_all_discovered") } else { lang::tr("sim.activities.found_new_torrents") };
                self.push_bulletin_for(owner, crate::BulletinKind::Info, title.into(),
                    lang::message("sim.activities.i_ve_working_s_planting", &[format_args!("{}", self.citizens[i].name), format_args!("{name}")]), None, vec![]);
                return true;
            }
            pick -= weight;
        }
        false
    }

    //发现种子可提前结束本轮。耗尽后原地变为失效花园，不再派工。
    pub(super) fn complete_research(&mut self, i: usize, idx: usize, g: &Research, mode: usize, stage: usize) {
        let m = &g.modes[mode];
        let s = &m.stages[stage];
        let found = s.prize.as_ref().is_some_and(|p| self.discover(i, p));
        let done = found || stage + 1 == m.stages.len();
        let xp = u32::from(s.xp) + if done { u32::from(m.xp) } else { 0 };
        self.award_experience(i, xp as f32, true);
        let f = &mut self.furniture[idx];
        let completed = f.study_state().2 + u8::from(done);
        if completed == g.uses {
            self.replace_fixture(idx, g.expired.clone());
        } else {
            let ready = self.tick_count + TICKS_PER_HOUR * u64::from(if done { m.hours } else { s.hours });
            let stage = if done { 0 } else { stage + 1 };
            f.activity = Some(Box::new(Activity::Research { mode, stage, completed, ready }));
        }
    }
}
