use sh_assets::i18n as lang;
mod allies;
mod blessings;
mod cheer;
mod letters;
mod party;
mod ceremony;
mod progression;
mod stock;
mod trials;

pub(crate) use letters::TownLetter;
pub use progression::TownStep;

use crate::combat::MonsterKind;
use crate::ecology::BulletinKind;
use crate::world::GameWorld;

pub use ceremony::TownCeremony;

impl GameWorld {
    //试炼、镜头定位和庆典选用同一件仍在原位的纪念碑。
    pub fn trial_monument(&self, owner: u8, uri: &str) -> Option<&crate::PlacedFurniture> {
        self.furniture.iter().find(|f| f.owner == owner && f.built && f.uri == uri && !f.should_restock
            && !self.fixture_relocating(f.id) && !self.dismantling_fixture(f))
    }

    //只登记已成交金额，利息、宝物及任务赠金不计为交易。
    pub(crate) fn record_town_trade(&mut self, owner: u8, buy: bool, total: u32) {
        let city = &mut self.town_mut(owner).town_progression;
        let value = if buy { &mut city.trade_spent } else { &mut city.trade_earned };
        *value = value.saturating_add(total);
        if owner == 0 {
            self.town_progression = city.clone();
        }
    }

    //每日按各城炉火触发祝福与利息，荣耀挑战只检查本次召出的波次。
    pub(crate) fn step_town_bonuses(&mut self) {
        let day = self.calendar.total_day();
        let hour = self.calendar.hour;
        for index in 0..self.towns.len() {
            let owner = index as u8;
            let city = &self.town(owner).town_progression;
            let Some(path) = city.tier2_hearth else { continue };
            let due = city.next_bonus_day <= day;
            let wave = city.glory_wave;
            match path {
                0 if due && hour >= crate::calendar::SUNRISE_HOUR => {
                    self.begin_cheer_day(owner);
                    self.town_mut(owner).town_progression.next_bonus_day = day + 1;
                }
                0 => {
                    self.pulse_cheer_day(owner);
                    continue;
                }
                1 if due && hour >= 18.0 => {
                    let balance = self.shop_gold(owner);
                    let interest = (balance / 20).min(300);
                    self.set_player_gold(owner, balance.saturating_add(interest));
                    self.town_mut(owner).town_progression.next_bonus_day = day + 1;
                    if interest > 0 {
                        let id = self.push_bulletin(BulletinKind::Info, "i18n(sim.campaigns_town.furnace_craftsman_interest_today)".into(),
                            lang::message("sim.campaigns_town.registered_today_gold", &[format_args!("{interest}")]), None, Vec::new());
                        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
                    }
                }
                2 if wave.is_some_and(|id| !self.hostiles.iter().any(|h| h.wave_id == id)) => {
                    let city = &mut self.town_mut(owner).town_progression;
                    city.glory_wave = None;
                    city.glory_level += 1;
                    let level = city.glory_level;
                    let id = self.push_bulletin(BulletinKind::LevelUp, "i18n(sim.campaigns_town.glory_challenge_success)".into(),
                        lang::message("sim.campaigns_town.glory_rises_level_net_urban", &[format_args!("{level}"), format_args!("{level}")]), None, Vec::new());
                    if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                        b.recipient = Some(owner);
                        b.expires_at = Some(self.sim_time + 2.0 * crate::calendar::SIM_SECONDS_PER_HOUR);
                    }
                }
                _ => continue,
            }
            if owner == 0 {
                self.town_progression = self.town(0).town_progression.clone();
            }
            self.refresh_player_summaries();
        }
    }

    //荣耀等级的各个二进制位分别对应一组亡灵，组合成本次挑战阵容。
    pub(crate) fn glory_challenge(&mut self, owner: u8, abandon: bool) {
        use MonsterKind::*;
        let city = &self.town(owner).town_progression;
        if city.tier2_hearth != Some(2) {
            return;
        }
        if abandon {
            let Some(id) = city.glory_wave else { return };
            self.hostiles.retain(|h| h.wave_id != id);
            self.town_mut(owner).town_progression.glory_wave = None;
        } else {
            let level = city.glory_level;
            if city.glory_wave.is_some() || level > 511 {
                return;
            }
            if self.offer_glory_wave(owner, level) { return; }
            let Some((_, near_hearth)) = self.town_arrival(owner) else {
                let id = self.push_bulletin(BulletinKind::Info, "i18n(sim.campaigns_town.we_t_start_challenge_now)".into(),
                    "i18n(sim.campaigns_town.please_clear_open_areas_around)".into(), None, Vec::new());
                if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
                return;
            };
            let origin = near_hearth.to_array();
            let mut squad = Vec::new();
            let mut add = |mask: u16, kind: MonsterKind, min: u32, max: u32| {
                if level & mask != 0 {
                    let count = min + self.next_rand_u32() % (max - min + 1);
                    squad.extend(std::iter::repeat_n(kind, count as usize));
                }
            };
            add(1, Zombie, 1, 1);
            add(2, Skeleton, 1, 1);
            add(4, Zombie, 0, 1);
            add(4, Skeleton, 1, 1);
            add(4, WolfSkeleton, 1, 1);
            add(8, Necromancer, 1, 1);
            add(8, Zombie, 1, 2);
            add(16, Necromancer, 1, 1);
            add(16, Zombie, 1, 1);
            add(16, SkeletonGiant, 1, 1);
            add(32, Necromancer, 1, 1);
            add(32, Zombie, 1, 1);
            add(32, SkeletonGiant, 1, 2);
            add(64, WolfSkeleton, 1, 2);
            for (mask, min, max) in [(64, 2, 3), (128, 3, 5), (256, 5, 8)] {
                add(mask, Necromancer, 1, 1);
                for kind in [Zombie, Skeleton, SkeletonGiant] {
                    add(mask, kind, min, max);
                }
            }
            let wave = self.spawn_town_squad(Some(owner), origin, &squad, squad.len());
            self.town_mut(owner).town_progression.glory_wave = Some(wave);
        }
        if owner == 0 {
            self.town_progression = self.town(0).town_progression.clone();
        }
    }
}
