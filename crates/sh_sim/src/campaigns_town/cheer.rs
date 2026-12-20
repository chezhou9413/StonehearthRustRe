use sh_assets::i18n as lang;
use crate::buffs::{BuffKind, CheerDay};
use crate::calendar::{FIXED_TICK_DT, TICKS_PER_HOUR};
use crate::resources::SimEvent;
use crate::{BulletinKind, Citizen, CitizenRace, GameWorld, JobId, ResourceCatalog};

//由固定步数表示游戏时间，读档和倍速不会重置下一次生效时刻。
fn ticks(minutes: f32) -> u64 {
    ((minutes * TICKS_PER_HOUR as f32 / 60.0).round() as u64).max(1)
}

impl Citizen {
    //周期回血要求居民仍有生命且意志已经恢复。
    fn recover_health_day(&mut self, resources: &ResourceCatalog) {
        if self.hp > 0.0 && self.guts >= resources.max_guts() && !self.is_incapacitated() {
            self.hp = (self.hp + resources.town_bonuses().recovery.amount).min(self.max_hp);
        }
    }

    //康复日是个人增益，居民在有效期内转城仍沿用清晨取得的周期。
    pub(crate) fn advance_health_day(&mut self, resources: &ResourceCatalog, dt: f32) {
        let Some(health) = self.buffs.active.iter().find(|b| b.kind == BuffKind::Cheer(CheerDay::Health)) else { return };
        let rules = resources.town_bonuses();
        let remaining = (health.remaining_secs / dt).round() as u64;
        let duration = ticks(rules.day(CheerDay::Health).minutes);
        let due = if remaining <= 1 {
            rules.recovery.on_expiry
        } else {
            (duration + 1).checked_sub(remaining).is_some_and(|elapsed| elapsed > 0 && elapsed % ticks(rules.recovery.minutes) == 0)
        };
        if due { self.recover_health_day(resources); }
    }
}

impl GameWorld {
    //繁茂日只改变一次全图植物生长速度。
    pub(crate) fn jungle_day_growth(&self) -> f32 {
        if self.towns.iter().any(|town| town.cheer_day == Some(BuffKind::Cheer(CheerDay::Jungle))) {
            self.resources.town_bonuses().growth_multiplier
        } else { 1.0 }
    }

    //只在晨间抽取时按本城职业表确定个人祝福的领取者。
    fn cheer_jobs(&self, owner: u8, day: CheerDay) -> Vec<bool> {
        JobId::all(&self.resources).map(|job| match day {
            CheerDay::Peasant => job == JobId::Worker,
            CheerDay::Hero => self.job_definition(owner, job).is_some_and(|j| j.is_combat),
            CheerDay::Muse => self.job_definition(owner, job).is_some_and(|j| j.roles.iter().any(|r| r == "crafter")),
            CheerDay::Racing | CheerDay::Health | CheerDay::Wisdom => true,
            _ => false,
        }).collect()
    }

    //选择新的一日祝福。斋戒和守夜直接作用于全城，不为每个居民复制炉火的状态。
    pub(super) fn begin_cheer_day(&mut self, owner: u8) {
        self.end_cheer_day(owner);
        let roll = self.next_rand_f32();
        let rules = self.resources.town_bonuses();
        let day = rules.choose(roll);
        let kind = BuffKind::Cheer(day);
        let duration = ticks(rules.day(day).minutes);
        let jobs = self.cheer_jobs(owner, day);
        let hearth = self.props.iter().find(|p| p.kind == crate::PropKind::Firepit && p.owner == owner);
        let source = hearth.map_or(0, |p| p.id);
        if let Some(fire) = hearth {
            self.events.push(SimEvent::HearthBlessed { pos: fire.pos });
        }
        if jobs.contains(&true) {
            for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != CitizenRace::Construct && jobs[c.job.index()]) {
                c.buffs.apply(kind, duration as f32 * FIXED_TICK_DT, source);
                if day == CheerDay::Health && rules.recovery.immediate { c.recover_health_day(&self.resources); }
            }
        }
        let now = self.tick_count;
        let town = self.town_mut(owner);
        town.cheer_day = Some(kind);
        town.cheer_expires = now + duration;
        town.next_cheer_pulse = Some(now);
        if day == CheerDay::Jungle { self.crop_growth.invalidate_rates(); }
        self.pulse_cheer_day(owner);
        let description = kind.town_bonus_description(&self.resources);
        let hours = self.resources.town_bonuses().day(day).minutes / 60.0;
        let id = self.push_bulletin(BulletinKind::Info, lang::message("sim.campaigns_town.fire_joy", &[format_args!("{}", kind.label())]),
            lang::message("sim.campaigns_town.ongoing_hours", &[format_args!("{description}"), format_args!("{hours}")]), None, Vec::new());
        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
    }

    //结束城镇周期效果，个人祝福按自己剩余的时间消退。
    pub(crate) fn end_cheer_day(&mut self, owner: u8) {
        let town = self.town_mut(owner);
        town.cheer_day = None;
        town.next_cheer_pulse = None;
        town.cheer_expires = 0;
    }

    //最后一次触发不会排到祝福失效之后，界面也不显示已取消的倒计时。
    pub fn cheer_next_minutes(&self, owner: u8) -> Option<u32> {
        let at = self.town(owner).next_cheer_pulse?;
        Some((at.saturating_sub(self.tick_count) * 60).div_ceil(TICKS_PER_HOUR) as u32)
    }

    //炉火每次触发都重新取本城人口，新移民从下一次斋戒或守夜开始受益。
    pub(super) fn pulse_cheer_day(&mut self, owner: u8) {
        let town = self.town(owner);
        let Some(BuffKind::Cheer(day)) = town.cheer_day else { return };
        if self.tick_count >= town.cheer_expires {
            self.end_cheer_day(owner);
            return;
        }
        let Some(at) = town.next_cheer_pulse.filter(|&at| self.tick_count >= at) else { return };
        let rules = self.resources.town_bonuses();
        let minutes = match day {
            CheerDay::Health => rules.recovery.minutes,
            CheerDay::Fast => f32::from(rules.fast_minutes),
            CheerDay::Vigil => f32::from(rules.vigil_minutes),
            CheerDay::Poultry => {
                let [min, max] = rules.poultry_minutes;
                f32::from(min) + self.next_rand_f32() * f32::from(max - min)
            }
            _ => {
                self.town_mut(owner).next_cheer_pulse = None;
                return;
            }
        };
        let next = at + ticks(minutes);
        let town = self.town_mut(owner);
        town.next_cheer_pulse = (next < town.cheer_expires).then_some(next);
        match day {
            CheerDay::Poultry => self.visit_poyo(owner),
            CheerDay::Fast | CheerDay::Vigil => {
                for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
                    if day == CheerDay::Fast { c.food_energy = c.max_food_energy(self.resources.meal_rules()); }
                    else { c.sleepiness = 0.0; }
                }
            }
            _ => {}
        }
    }
}
