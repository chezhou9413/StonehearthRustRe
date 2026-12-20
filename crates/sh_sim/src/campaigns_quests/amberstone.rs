use sh_assets::i18n::ExpectText as _;
use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceId;
use sh_assets::vanilla::amberstone::Supply;

use super::{ActiveQuest, AmberstoneStage as State, BulletinKind, GameWorld, JobId, KingdomKind,
    P_BUNNY_ENVOY, QuestObjective, QuestRequirement, QuestRequirementKind as Need, QuestReward};
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::campaigns_step::EVT_AMBERSTONE_1;

mod dialog;
mod dispatch;
mod garden;
mod gifts;
mod housing;
mod relations;
mod text;

pub use dispatch::ClanDispatch;
pub use housing::ClanHousing;
mod rescue;

const HOODED: &str = "stonehearth/data/gm/campaigns/amberstone/images/hooded-figure.png";
const VISITOR: &str = "stonehearth/data/gm/campaigns/amberstone/images/traveler.png";

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
enum Request {
    #[default]
    Sighting,
    Trade,
    Welcome,
    Heirbloom,
    Relief,
    Bandages,
    Pursuit,
    Rescue,
    Crystal,
    Housing,
    Borrow(JobId),
}

//来访间隔与居民外派分别计时。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Progress {
    pub reputation: u32,
    pub stage: u8,
    started_at: f32,
    next_check: f32,
    next_thanks: f32,
    next_settler: f32,
    victory_at: Option<f32>,
    titan_already_defeated: bool,
    dialogs: Vec<dialog::Dialog>,
    visitor: String,
    gift_expires: Option<f32>,
    ready_at: f32,
    request: Request,
    heirbloom_known: bool,
    first_harvest: bool,
    pub charge: u8,
    pursuit_wave: u32,
    night_raid: f32,
}

impl Progress {
    //普通等待延续剩余时长，晨间取货和夜袭仍在指定的钟点进行。
    pub(crate) fn resume(&mut self, stage: State, now: f32, hour: f32, elapsed: f32) {
        if stage == State::NotStarted { return; }
        self.started_at += elapsed;
        self.next_check += elapsed;
        if self.next_thanks > 0.0 { self.next_thanks += elapsed; }
        self.next_settler += elapsed;
        if let Some(due) = &mut self.victory_at { *due += elapsed; }
        if stage == State::WaitingForDawn {
            self.ready_at = now + (4.0 - hour).rem_euclid(24.0) * HOUR;
        } else {
            self.ready_at += elapsed;
        }
        if stage == State::Charging && self.night_raid < now {
            self.night_raid = now + (1.0 - hour).rem_euclid(24.0) * HOUR;
        }
    }
}

impl GameWorld {
    //按发起任务的城镇选择盟约，避免联机玩家共用外派条件。
    fn clan_profile(&self, owner: u8) -> Option<&sh_assets::vanilla::amberstone::Partnership> {
        let kingdom = self.kingdom_profile(owner)?;
        self.resources.vanilla.as_ref()?.amberstone.partnerships.get(&kingdom.id)
    }

    //公告给出的配方数量与最终解锁清单保持一致。
    fn clan_recipes(&self, owner: u8) -> &[String] {
        if let Some(p) = self.clan_profile(owner) { return &p.recipes; }
        &self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.takes_definition_clan_study").amberstone.shared_recipes
    }

    //蔬菜要求同时满足三种材料标签，熟食和果篮不能抵用。
    pub(crate) fn is_vegetable_basket(&self, id: ResourceId) -> bool {
        self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.definition_clan_yet_loaded")
            .amberstone.vegetable_baskets[id.0 as usize]
    }

    //一项委托结束后等到下一次三小时检查，研修和定居邀请各自计时。
    pub(crate) fn wait_for_clan(&mut self, owner: u8, hours: f32, variation: f32) {
        self.towns[owner as usize].story.amberstone = State::Waiting;
        let due = self.sim_time + (hours + self.next_rand_f32() * variation) * HOUR;
        let p = &mut self.towns[owner as usize].story.amberstone_progress;
        let step = 3.0 * HOUR;
        p.ready_at = p.started_at + ((due - p.started_at) / step).ceil() * step;
    }

    //二级建城两天后开启探索。首次留下的蔬菜要等下一个清晨四点才会被取走。
    pub(crate) fn step_amberstone(&mut self, owner: u8) {
        if self.towns[owner as usize].story.amberstone == State::NotStarted {
            if self.city_tier(owner) < 2 { return; }
            let start = self.sim_time + (48.0 + 12.0 * self.next_rand_f32()) * HOUR;
            let check = start + (4.0 + self.next_rand_f32()) * HOUR;
            let p = &mut self.towns[owner as usize].story.amberstone_progress;
            p.started_at = start;
            p.ready_at = start + 3.0 * HOUR;
            p.next_check = check;
            p.next_settler = start + 168.0 * HOUR;
            self.towns[owner as usize].story.amberstone = State::Waiting;
        }
        self.expire_clan_gift(owner);
        self.step_clan_relations(owner);
        match self.towns[owner as usize].story.amberstone {
            State::Pursuit => self.step_pursuit(owner),
            State::Charging => self.step_charging(owner),
            State::Housing if self.sim_time >= self.towns[owner as usize].story.amberstone_progress.ready_at => {
                self.towns[owner as usize].story.amberstone_progress.ready_at = self.sim_time + HOUR / 4.0;
                self.check_clan_housing(owner);
            }
            State::WaitingForDawn if self.sim_time >= self.towns[owner as usize].story.amberstone_progress.ready_at => {
                let intro = if self.player_kingdom(owner) == KingdomKind::Ascendancy { "00_sighting_outro" } else { "00b_sighting_outro" };
                self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, intro);
            }
            State::Waiting if self.sim_time >= self.towns[owner as usize].story.amberstone_progress.ready_at => self.offer_clan_request(owner),
            _ => {}
        }
    }

    //先按准入条件抽委托类型，再在合格的职业中选定借调对象。
    fn offer_clan_request(&mut self, owner: u8) {
        use Request::*;
        let p = &self.towns[owner as usize].story.amberstone_progress;
        let mut options = Vec::new();
        if p.stage == 0 { options.push(Sighting); }
        if (1..=10).contains(&p.stage) && p.reputation <= 5 { options.push(Trade); }
        if p.stage == 1 && p.reputation >= 4 { options.push(Welcome); }
        if p.stage >= 10 {
            options.extend([Relief, Pursuit, Crystal]);
            if self.clan_profile(owner).is_none_or(|p| p.heirbloom) { options.push(Heirbloom); }
        }
        if p.stage >= 20 && !self.towns[owner as usize].story.rabbit_residents_settled { options.push(Housing); }
        if p.stage >= 20 {
            let jobs = self.borrow_jobs(owner);
            if !jobs.is_empty() { options.push(Borrow(jobs[self.next_rand_u32() as usize % jobs.len()])); }
        }
        let request = options[self.next_rand_u32() as usize % options.len()];
        self.towns[owner as usize].story.amberstone_progress.request = request;
        let p = &self.towns[owner as usize].story.amberstone_progress;
        let intro = match request {
            Sighting if self.player_kingdom(owner) == KingdomKind::Ascendancy => "00_sighting_intro",
            Sighting => "00_sighting_intro_rc_na",
            Trade => "01_strange_trading_intro",
            Welcome => "02a_hello_friend_intro",
            Heirbloom if !p.heirbloom_known => "12_heirbloom_intro",
            Heirbloom if !p.first_harvest => "12_heirbloom_return",
            Heirbloom => "12_heirbloom_return_repeated",
            Relief => "11_shook_down_intro",
            Pursuit => "14_chase_scene_intro",
            Crystal => "15_crystal_charging_intro",
            Housing => "21_residents_intro",
            Borrow(job) => &format!("borrow_intro_{}", job.alias(&self.resources).rsplit(':').next().unwrap()),
            Bandages | Rescue => unreachable!(),
        };
        self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, intro);
    }

    //拒绝首次接触或交易时，额外等待对应的冷却期。
    fn decline_clan_request(&mut self, owner: u8) {
        let delay = match self.towns[owner as usize].story.amberstone_progress.request {
            Request::Sighting => {
                self.towns[owner as usize].story.amberstone_progress.stage = 1;
                192.0 + self.next_rand_f32() * 48.0
            }
            Request::Trade => 22.0 + self.next_rand_f32() * 12.0,
            _ => 0.0,
        };
        self.wait_for_clan(owner, 22.0 + delay, 28.0);
    }

    //对话选中具体委托后才创建交付清单或派遣任务。
    fn accept_clan_request(&mut self, owner: u8, req: Request) -> bool {
        use Request::*;
        self.towns[owner as usize].story.amberstone_progress.request = req;
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_quests.definition_clan_yet_loaded").amberstone;
        let order = match req {
            Welcome => {
                self.clan_loot(owner, "02a_hello_friend_reward");
                self.towns[owner as usize].story.amberstone_progress.stage = 10;
                self.wait_for_clan(owner, 22.0, 28.0);
                return true;
            }
            Housing => {
                self.towns[owner as usize].story.amberstone = State::Housing;
                self.offer_housing(owner);
                return true;
            }
            Borrow(job) => {
                self.start_amberstone_dispatch(owner, ClanDispatch::Borrow(job));
                return true;
            }
            Sighting if self.player_kingdom(owner) == KingdomKind::Ascendancy => &rules.carrots,
            Sighting | Trade => &rules.trade,
            Heirbloom => &rules.heirbloom,
            Relief => self.clan_profile(owner).map_or(&rules.relief, |p| &p.relief),
            Bandages => self.clan_profile(owner).map_or(&rules.bandages, |p| &p.bandages),
            Crystal => return self.start_charging(owner),
            Pursuit => return self.start_pursuit(owner),
            Rescue => self.clan_profile(owner).map_or(&rules.rescue, |p| &p.rescue),
        };
        let title = order.title.clone();
        let requirements = order.items.iter().map(|supply| {
            let kind = match supply {
                Supply::Item { key, label, count } => Need::CraftedItem {
                    key: key.clone(), label: label.clone(), count: *count,
                },
                Supply::Vegetables { count } => Need::Vegetables(*count),
            };
            QuestRequirement { kind, keep_items: false }
        }).collect();
        self.towns[owner as usize].story.amberstone = State::EnvoyRequestSent;
        let summary = if req == Sighting { "i18n(sim.campaigns_quests.check_letter_after_m_clan)" } else { "i18n(sim.campaigns_quests.famous_clan)" };
        let description = "i18n(sim.campaigns_quests.delivery_visitors_after_following_items)";
        let bid = self.clan_message(owner, BulletinKind::Quest, &title, description, P_BUNNY_ENVOY,
            None, Vec::new(), Some(self.player_camp(owner).to_array()));
        self.add_active_quest(ActiveQuest {
            id: 0, owner, tag: "amberstone_delivery".into(), title, description: description.into(),
            speaker_name: "i18n(sim.campaigns_quests.amberstone_clan)".into(), portrait_path: P_BUNNY_ENVOY.into(), focus_pos: Some(self.player_camp(owner).to_array()),
            objective: QuestObjective::Deliver {
                requirements,
                deadline_hours: None, elapsed_hours: 0.0,
            },
            reward: QuestReward { summary: summary.into(), ..Default::default() },
            can_abandon: true, bulletin_id: Some(bid),
        });
        true
    }

    //只有实际交付的委托才会结算声望和报酬。
    pub(crate) fn finish_amberstone_delivery(&mut self, owner: u8, paid: bool) {
        let req = self.towns[owner as usize].story.amberstone_progress.request;
        if !paid {
            match req {
                Request::Sighting => {
                    self.towns[owner as usize].story.amberstone_progress.stage = 1;
                    self.wait_for_clan(owner, 22.0, 28.0);
                }
                Request::Rescue => self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, "14_chase_scene_abandon"),
                _ => self.decline_clan_request(owner),
            }
            return;
        }
        if req == Request::Sighting {
            let hours = 4.0 - self.calendar.hour;
            self.towns[owner as usize].story.amberstone_progress.ready_at = self.sim_time + HOUR * if hours <= 0.0 { hours + 24.0 } else { hours };
            self.towns[owner as usize].story.amberstone = State::WaitingForDawn;
            self.clan_note(owner, "i18n(sim.campaigns_quests.visitor_night)", "i18n(sim.campaigns_quests.basket_set_wait_till_m)", VISITOR);
            return;
        }
        if req == Request::Heirbloom && !self.towns[owner as usize].story.amberstone_progress.first_harvest {
            self.begin_clan_dialog(owner, EVT_AMBERSTONE_1, "12_heirbloom_outro");
            return;
        }
        self.clan_thanks(owner, req);
    }
}
