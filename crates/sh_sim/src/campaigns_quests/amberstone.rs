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

//探索章节的阶段号与原版计数器相同，来访间隔与居民外派分别计时。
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

impl GameWorld {
    //蔬菜要求同时满足三种原版材料标签，熟食和果篮不能抵用。
    pub(crate) fn is_vegetable_basket(&self, id: ResourceId) -> bool {
        self.resources.vanilla.as_ref().expect("氏族定义尚未加载")
            .amberstone.vegetable_baskets[id.0 as usize]
    }

    //一项委托结束后等到下一次三小时检查，研修和定居邀请各自计时。
    pub(crate) fn wait_for_clan(&mut self, hours: f32, variation: f32) {
        self.campaigns.amberstone = State::Waiting;
        let due = self.sim_time + (hours + self.next_rand_f32() * variation) * HOUR;
        let p = &mut self.campaigns.amberstone_progress;
        let step = 3.0 * HOUR;
        p.ready_at = p.started_at + ((due - p.started_at) / step).ceil() * step;
    }

    //二级建城两天后开启探索。首次留下的蔬菜要等下一个清晨四点才会被取走。
    pub(crate) fn step_amberstone(&mut self) {
        if self.campaigns.amberstone == State::NotStarted {
            if self.city_tier(0) < 2 { return; }
            let start = self.sim_time + (48.0 + 12.0 * self.next_rand_f32()) * HOUR;
            let check = start + (4.0 + self.next_rand_f32()) * HOUR;
            let p = &mut self.campaigns.amberstone_progress;
            p.started_at = start;
            p.ready_at = start + 3.0 * HOUR;
            p.next_check = check;
            p.next_settler = start + 168.0 * HOUR;
            self.campaigns.amberstone = State::Waiting;
        }
        self.expire_clan_gift();
        self.step_clan_relations();
        match self.campaigns.amberstone {
            State::Pursuit => self.step_pursuit(),
            State::Charging => self.step_charging(),
            State::Housing if self.sim_time >= self.campaigns.amberstone_progress.ready_at => {
                self.campaigns.amberstone_progress.ready_at = self.sim_time + HOUR / 4.0;
                self.check_clan_housing();
            }
            State::WaitingForDawn if self.sim_time >= self.campaigns.amberstone_progress.ready_at => {
                let intro = if self.kingdom == KingdomKind::Ascendancy { "00_sighting_outro" } else { "00b_sighting_outro" };
                self.begin_clan_dialog(EVT_AMBERSTONE_1, intro);
            }
            State::Waiting if self.sim_time >= self.campaigns.amberstone_progress.ready_at => self.offer_clan_request(),
            _ => {}
        }
    }

    //先按准入条件抽委托类型，再在合格的职业中选定借调对象。
    fn offer_clan_request(&mut self) {
        use Request::*;
        let p = &self.campaigns.amberstone_progress;
        let mut options = Vec::new();
        if p.stage == 0 { options.push(Sighting); }
        if (1..=10).contains(&p.stage) && p.reputation <= 5 { options.push(Trade); }
        if p.stage == 1 && p.reputation >= 4 { options.push(Welcome); }
        if p.stage >= 10 { options.extend([Relief, Heirbloom, Pursuit, Crystal]); }
        if p.stage >= 20 && !self.campaigns.rabbit_residents_settled { options.push(Housing); }
        if p.stage >= 20 {
            let jobs = self.borrow_jobs();
            if !jobs.is_empty() { options.push(Borrow(jobs[self.next_rand_u32() as usize % jobs.len()])); }
        }
        let request = options[self.next_rand_u32() as usize % options.len()];
        self.campaigns.amberstone_progress.request = request;
        let p = &self.campaigns.amberstone_progress;
        let intro = match request {
            Sighting if self.kingdom == KingdomKind::Ascendancy => "00_sighting_intro",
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
            Borrow(job) => &format!("borrow_intro_{}", job.key()),
            Bandages | Rescue => unreachable!(),
        };
        self.begin_clan_dialog(EVT_AMBERSTONE_1, intro);
    }

    //拒绝首次接触或交易时，额外等待对应的冷却期。
    fn decline_clan_request(&mut self) {
        let delay = match self.campaigns.amberstone_progress.request {
            Request::Sighting => {
                self.campaigns.amberstone_progress.stage = 1;
                192.0 + self.next_rand_f32() * 48.0
            }
            Request::Trade => 22.0 + self.next_rand_f32() * 12.0,
            _ => 0.0,
        };
        self.wait_for_clan(22.0 + delay, 28.0);
    }

    //对话选中具体委托后才创建交付清单或派遣任务。
    fn accept_clan_request(&mut self, req: Request) -> bool {
        use Request::*;
        self.campaigns.amberstone_progress.request = req;
        let rules = &self.resources.vanilla.as_ref().expect("氏族定义尚未加载").amberstone;
        let order = match req {
            Welcome => {
                self.clan_loot("02a_hello_friend_reward");
                self.campaigns.amberstone_progress.stage = 10;
                self.wait_for_clan(22.0, 28.0);
                return true;
            }
            Housing => {
                self.campaigns.amberstone = State::Housing;
                self.offer_housing();
                return true;
            }
            Borrow(job) => {
                self.start_amberstone_dispatch(ClanDispatch::Borrow(job));
                return true;
            }
            Sighting if self.kingdom == KingdomKind::Ascendancy => &rules.carrots,
            Sighting | Trade => &rules.trade,
            Heirbloom => &rules.heirbloom,
            Relief => &rules.relief,
            Bandages => &rules.bandages,
            Crystal => return self.start_charging(),
            Pursuit => return self.start_pursuit(),
            Rescue => &rules.rescue,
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
        self.campaigns.amberstone = State::EnvoyRequestSent;
        let summary = if req == Sighting { "清晨四点后查看来信，氏族声望 +2" } else { "氏族声望 +1" };
        let description = "备齐下列实物后交付给来客，已被其他工人预约的物品不能交付。";
        let bid = self.clan_message(BulletinKind::Quest, &title, description, P_BUNNY_ENVOY,
            None, Vec::new(), Some(self.camp_center.to_array()));
        self.add_active_quest(ActiveQuest {
            id: 0, tag: "amberstone_delivery".into(), title, description: description.into(),
            speaker_name: "琥珀石氏族".into(), portrait_path: P_BUNNY_ENVOY.into(), focus_pos: Some(self.camp_center.to_array()),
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
    pub(crate) fn finish_amberstone_delivery(&mut self, paid: bool) {
        let req = self.campaigns.amberstone_progress.request;
        if !paid {
            match req {
                Request::Sighting => {
                    self.campaigns.amberstone_progress.stage = 1;
                    self.wait_for_clan(22.0, 28.0);
                }
                Request::Rescue => self.begin_clan_dialog(EVT_AMBERSTONE_1, "14_chase_scene_abandon"),
                _ => self.decline_clan_request(),
            }
            return;
        }
        if req == Request::Sighting {
            let hours = 4.0 - self.calendar.hour;
            self.campaigns.amberstone_progress.ready_at = self.sim_time + HOUR * if hours <= 0.0 { hours + 24.0 } else { hours };
            self.campaigns.amberstone = State::WaitingForDawn;
            self.clan_note("夜里的访客", "菜篮已经放好。等到清晨四点，再来看看留下的痕迹吧。", VISITOR);
            return;
        }
        if req == Request::Heirbloom && !self.campaigns.amberstone_progress.first_harvest {
            self.begin_clan_dialog(EVT_AMBERSTONE_1, "12_heirbloom_outro");
            return;
        }
        self.clan_thanks(req);
    }
}
