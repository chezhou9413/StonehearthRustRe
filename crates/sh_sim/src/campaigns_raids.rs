use sh_assets::i18n::{self as lang, ExpectText as _};
use serde::{Deserialize, Serialize};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::campaigns_tribute::pillage::Warband;
use crate::embark::GameModeKind;
use crate::{BulletinKind, CitizenRace, GameWorld, GearSlot};
use sh_assets::vanilla::raids::AmbientRaids;

pub(crate) mod formation;
pub(crate) mod forest;

//活跃队伍与下一波生成器各自推进，允许多个城镇同时遇袭。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Raid {
    pub(super) band: Warband,
    pillage: [i32; 2],
    sighting: String,
    cleanup: f32,
    departure: [u32; 2],
    leaving: Vec<(u32, f32)>,
}

//普通袭击在等待结束时确定具体队伍，森林反击按独立的战役定义入场。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct PendingRaid {
    pub(super) owner: u8,
    party: Option<(usize, String)>,
    announcement: Option<String>,
    search: crate::encounter_ground::OutskirtsSearch,
}

impl GameWorld {
    //职业能力、默认装备和实际穿戴共同构成军力，同槽换装只计一次。
    pub fn town_military_strength(&self, owner: u8) -> u32 {
        let mut score = 0;
        for c in self.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
            if let Some(job) = self.job_definition(owner, c.job) {
                score += job.military_abilities;
                for slot in GearSlot::ALL {
                    if let Some(item) = self.issued_gear(c, slot) { score += item.score; }
                }
            }
            for item in c.gear.slots.iter().flatten() {
                let contribution = self.resources.find(&item.uri)
                    .and_then(|id| self.resources.get(id).meta.equipment.as_ref())
                    .map_or_else(|| (item.atk + item.def).floor() as u32, |e| e.military_score);
                score += contribution;
            }
        }
        score
    }

    //和平模式没有自然袭击生成器。
    pub(crate) fn raid_rules(&self) -> Option<&AmbientRaids> {
        let mode = match self.game_mode {
            GameModeKind::Peaceful => return None,
            GameModeKind::Normal => 0,
            GameModeKind::Hard => 1,
        };
        self.resources.vanilla.as_ref()?.monsters_gm.raids[mode].as_ref()
    }

    //世界开局季节不计入难度，新城也要先经历低档袭击。
    pub(crate) fn raid_ceiling(&self, owner: u8, rules: &AmbientRaids) -> usize {
        let unlocked = rules.progression.tier_days.partition_point(|&day| day <= self.calendar.elapsed_days);
        (unlocked - 1).min(self.town(owner).raid_number as usize)
    }

    //各城独立休整，按模拟时间结算，暂停和读档不会跳过间隔。
    pub(crate) fn next_raid_tick(&self) -> u64 {
        let hours = self.raid_rules().map_or(0.0, |r| r.progression.rest_hours);
        self.tick_count + (hours * crate::calendar::TICKS_PER_HOUR as f32).round() as u64
    }

    //自然生成的队伍共享间隔，手动挑战和剧情首战不需要排队。
    pub(crate) fn mark_raid(&mut self, owner: u8) {
        self.town_mut(owner).raid_rest_until = self.next_raid_tick();
    }

    //原版带加号的等待时间从一秒到随机段上限等概率取整，固定时间不消耗随机数。
    pub(crate) fn encounter_delay(&mut self, [base, spread]: [f32; 2]) -> f32 {
        let seconds = (spread * 3600.0).round() as u32;
        if seconds == 0 { base } else { base + self.loot_count([1, seconds]) as f32 / 3600.0 }
    }

    //只对自动袭击使用难度表中的等待倍率。
    fn raid_settings(&self) -> sh_assets::modifiers::Raid {
        let raids = self.resources.modifiers.raids;
        match self.game_mode {
            GameModeKind::Hard => raids.hard,
            GameModeKind::Normal => raids.normal,
            GameModeKind::Peaceful => raids.peaceful,
        }
    }

    //生成器决定档位，队伍在等待节点结束后才检查实际出发时段。
    pub(crate) fn step_ambient_threats(&mut self, dt: f32) {
        let Some(rules) = self.raid_rules() else { return };
        let [first, start] = rules.before_first;
        let interval = rules.interval;
        let generator_modifier = rules.generator_modifier;
        let pace = self.raid_settings().pace;
        if !self.campaigns.raiders.is_empty() {
            let data = self.resources.vanilla.clone().expect_text("sim.campaigns_raids.field_teams_need_battle_data");
            let mut raids = std::mem::take(&mut self.campaigns.raiders);
            raids.retain_mut(|r| {
                if self.sim_time >= r.cleanup {
                    return r.band.depart(self, &mut r.leaving, r.departure);
                }
                self.tick_count % 5 != 0 || r.band.step(self, Some(r.pillage), &r.sighting, &data.tribute, false)
            });
            self.campaigns.raiders = raids;
        }
        for i in 0..self.players.len() {
            let p = &self.players[i];
            if !p.is_camp_placed || !p.online { continue; }
            let owner = p.player_id;
            self.step_forest_tribute(owner, generator_modifier);
            if let Some((tier, left)) = self.town(owner).raid_pending {
                let left = left - dt / SIM_SECONDS_PER_HOUR;
                self.town_mut(owner).raid_pending = (left > 0.0).then_some((tier, left));
                if left <= 0.0 { self.send_ambient_party(owner, tier, None); }
            }
            if self.town(owner).raid_pending.is_some()
                || self.campaigns.raid_searches.iter().any(|req| req.owner == owner && req.announcement.is_none()) {
                continue;
            }
            let remaining = match self.town(owner).raid_hours_left {
                Some(hours) => hours,
                None => {
                    //到达同一开局节点后，野外事件和进攻队伍各自计时。
                    let gate = self.encounter_delay(first) / pace;
                    self.town_mut(owner).story.wild.remaining = Some(gate);
                    gate + self.encounter_delay(start) / pace
                }
            } - dt / SIM_SECONDS_PER_HOUR;
            if remaining > 0.0 {
                self.town_mut(owner).raid_hours_left = Some(remaining);
                continue;
            }
            let delay = self.encounter_delay(interval) / pace;
            self.town_mut(owner).raid_hours_left = Some(delay + remaining);
            self.spawn_ambient_raid_for(owner, false);
        }
        self.advance_raid_search();
    }

    //手动召袭同样使用发令城镇的档位，单独反馈未满足的条件。
    pub(crate) fn summon_ambient_raid(&mut self, owner: u8) {
        self.spawn_ambient_raid_for(owner, true);
    }

    //各档门槛彼此重叠，先判定所有可用档，再从中按权重抽取。
    fn spawn_ambient_raid_for(&mut self, owner: u8, manual: bool) {
        let Some(rules) = self.raid_rules() else { return };
        let bands = rules.bands;
        let hard = self.game_mode == GameModeKind::Hard;
        let days = self.calendar.elapsed_days;
        let ceiling = self.raid_ceiling(owner, rules);
        let pop = self.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct).count() as u32;
        let value = if hard { pop } else { self.town_military_strength(owner) };
        let weights = bands.map(|b| {
            let main = days >= b.days && (b.minimum..=b.maximum).contains(&value);
            let early = b.earlier.is_some_and(|(lo, hi)| (lo..=hi).contains(&value));
            if main || early { b.weight } else { 0 }
        });
        let total: u32 = weights.iter().sum();
        let metric = if hard { lang::message("sim.campaigns_raids.population_s_over_days", &[format_args!("{pop}"), format_args!("{days}")]) } else { lang::message("sim.campaigns_raids.military_strength", &[format_args!("{value}")]) };
        if total == 0 {
            if manual {
                let id = self.push_bulletin(BulletinKind::Info, "i18n(sim.campaigns_raids.available_attacks_time)".into(),
                    lang::message("sim.campaigns_raids.city_lower_limit_first_slot", &[format_args!("{metric}"), format_args!("{}", bands[0].minimum)]), None, Vec::new());
                if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
            }
            return;
        }
        let mut roll = self.loot_count([0, total - 1]);
        let Some(tier) = weights.iter().position(|&weight| {
            if roll < weight { return true; }
            roll -= weight;
            false
        }) else { return };
        let tier = tier.min(ceiling);
        if manual {
            self.send_ambient_party(owner, tier, Some(metric));
        } else {
            let delay = self.resources.vanilla.as_ref().unwrap().raid_parties.tiers[tier].delay / self.raid_settings().pace;
            self.town_mut(owner).raid_pending = Some((tier, delay));
        }
    }

    //没有击杀者的战利品归发起该遭遇的城镇。
    pub(crate) fn raid_loot_owner(&self, wave: u32) -> Option<u8> {
        self.campaigns.raiders.iter().find(|r| r.band.wave == wave).map(|r| r.band.owner)
            .or_else(|| self.towns.iter().find(|t| t.story.wild.contains(wave)).map(|t| t.owner))
    }
}
