use serde::{Deserialize, Serialize};
use sh_assets::{defs::ResourceId, vanilla::goblin_tribute::Rules};

use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::campaigns::{CampKind, GoblinWarStage};
use crate::campaigns_step::CampRaider;
use crate::combat::MonsterKind;
use crate::embark::GameModeKind;
use crate::survival::compute_town_net_worth;
use crate::GameWorld;

mod dialog;
mod raids;
mod mission;
mod stockpile;
mod aftermath;
pub(crate) mod scouts;
pub(crate) mod scout_letters;
mod invasion;
pub(crate) mod pillage;

//每个阶段只等一件事，定时器使用世界时间，答复使用当前公告编号。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
enum Stage {
    #[default]
    Initial,
    CheckWorth(u32),
    NewCamp,
    Offer,
    Preparing,
    Due,
    Refused,
    Failed,
    Paid,
    Repeat,
    Recall,
    Raids(u8),
    Leaving,
    Talk { gift: bool, page: String },
    Ended,
}

//上次索价随战役保留，连续交付次数只属于当前营地。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Tribute {
    stage: Stage,
    pub(crate) camp: Option<u32>,
    pub(crate) bulletin: Option<u32>,
    due: f32,
    value: f64,
    paid: u8,
    raid_runs: Vec<u8>,
    parties: Vec<mission::Party>,
    aftermath: aftermath::Aftermath,
    scouts: scouts::Scouts,
    invasion: invasion::Expedition,
    items: Vec<(ResourceId, u32)>,
}

//初次来信只展示需求，接受后再展示实际库存和收取时间。
pub struct TributeProgress {
    pub items: Vec<(ResourceId, u32, u32)>,
    pub preparing_hours: Option<f32>,
    pub due: bool,
    //酋长和蓝锣按轮收取，树精来信只附本次的清单。
    pub round: Option<(u8, u8)>,
}

impl TributeProgress {
    //到期且每种实物均够数才能交付。
    pub fn payable(&self) -> bool {
        self.due && self.items.iter().all(|(_, available, count)| available >= count)
    }
}

//重复抽取或补足同一物品时，合并为一项，以总量核验。
fn demand(items: &mut Vec<(ResourceId, u32)>, id: ResourceId, count: u32) {
    if count == 0 { return; }
    if let Some(row) = items.iter_mut().find(|(kind, _)| *kind == id) {
        row.1 = row.1.saturating_add(count);
    } else {
        items.push((id, count));
    }
}

impl GameWorld {
    //两次收集任务在剧情上互斥，沿用同一份已预约物品和公告编号检查。
    fn is_blue_tribute(&self) -> bool {
        self.campaigns.tribute.camp.is_some() && self.campaigns.tribute.camp == self.campaigns.khan.camp
    }

    //蓝锣营地按自己的首领编号匹配，普通营地仍由酋长发信。
    fn tribute_boss(&self) -> Option<&crate::HostileUnit> {
        if self.is_blue_tribute() { return self.khan_leader(); }
        let id = self.campaigns.tribute.camp?;
        self.hostiles.iter().find(|h| h.camp_id == Some(id) && h.kind == MonsterKind::GoblinChieftain && h.hp > 0.0)
    }

    //新一轮谈判从蓝锣的起价开始，不沿用以前哥布林营地的涨价记录。
    pub(crate) fn start_blue_tribute(&mut self) {
        let data = self.resources.vanilla.clone().unwrap();
        let t = &mut self.campaigns.tribute;
        t.camp = self.campaigns.khan.camp;
        t.paid = 0;
        t.value = 0.0;
        self.ask_tribute(&data.tribute);
    }

    //蓝锣收集结束时撤下失效通知，不能触发早期哥布林战役。
    pub(crate) fn end_blue_tribute(&mut self) {
        if !self.is_blue_tribute() { return; }
        self.close_tribute_letter();
        let t = &mut self.campaigns.tribute;
        t.camp = None;
        t.stage = Stage::Ended;
        t.items.clear();
    }

    //开场白未读完时，之前战役的交付次数不计入本营地。
    pub(crate) fn blue_payments(&self) -> u8 {
        if self.is_blue_tribute() { self.campaigns.tribute.paid } else { 0 }
    }

    //任务窗口和房主扣货使用相同的实物台账，排除已预约货物与开封余量。
    pub fn tribute_progress(&self, bulletin: u32) -> Option<TributeProgress> {
        let t = &self.campaigns.tribute;
        if t.bulletin != Some(bulletin) || !matches!(t.stage, Stage::Offer | Stage::Preparing | Stage::Due) {
            return None;
        }
        let stock = self.physical_stock(0);
        Some(TributeProgress {
            items: t.items.iter().map(|&(id, count)| (id, stock[id.0 as usize], count)).collect(),
            preparing_hours: matches!(t.stage, Stage::Preparing).then(|| (t.due - self.sim_time).max(0.0) / SIM_SECONDS_PER_HOUR),
            due: matches!(t.stage, Stage::Due),
            round: Some((t.paid + 1, if self.is_blue_tribute() { self.resources.vanilla.as_ref()?.orc_war.tribute.successes }
                else { self.resources.vanilla.as_ref()?.tribute.successes })),
        })
    }

    //战役面板区分首次邀请、停火、撤离和交战。
    pub fn tribute_status(&self) -> &'static str {
        if self.game_mode == GameModeKind::Peaceful { return "和平模式下不会出现掠夺营地"; }
        match self.campaigns.tribute.stage {
            Stage::Initial | Stage::CheckWorth(_) => "等待城镇净值达到酋长的要求",
            Stage::NewCamp if self.campaigns.tribute.value == 0.0 => "等待酋长到来",
            Stage::NewCamp => "哥布林已撤营，等待下一支队伍",
            Stage::Offer => "酋长正在等候答复",
            Stage::Preparing => "正在筹备贡品，暂时停火",
            Stage::Due => "酋长已返回，等待交付",
            Stage::Paid => "酋长已收下贡品，等待确认回信",
            Stage::Repeat => "已交付贡品，等待下次来访",
            Stage::Failed => "已撤回承诺，等待确认回信",
            Stage::Recall | Stage::Talk { gift: true, .. } => "奥戈即将召回酋长",
            Stage::Leaving | Stage::Talk { gift: false, .. } => "哥布林准备撤营",
            _ => "哥布林酋长掠夺营地交战中",
        }
    }

    //保留物品种类的等概率抽样，命中豁免品也消耗一次机会。
    fn ask_tribute(&mut self, rules: &Rules) {
        let t = &self.campaigns.tribute;
        let blue = self.is_blue_tribute().then(|| &self.resources.vanilla.as_ref().unwrap().orc_war.tribute);
        let filler = blue.map_or(&rules.fillers, |spec| &spec.fillers)[self.biome as usize];
        let value = if t.value == 0.0 { blue.map_or(rules.initial_value, |spec| spec.initial) } else { t.value * rules.growth };
        let mut remaining = value;
        let stock = self.physical_stock(0);
        let keys: Vec<_> = self.resources.ids().filter(|id| stock[id.0 as usize] != 0).collect();
        let mut items = Vec::new();
        for _ in 0..rules.attempts {
            if keys.is_empty() || remaining <= 0.0 { break; }
            let id = keys[self.loot_count([0, keys.len() as u32 - 1]) as usize];
            let worth = f64::from(rules.values[id.0 as usize]);
            if worth == 0.0 { continue; }
            let max = (remaining / worth + 1.0).min(f64::from(rules.max_per_draw)) as u32;
            let count = self.loot_count([1, max]);
            demand(&mut items, id, count);
            remaining -= worth * f64::from(count);
        }
        if remaining > 0.0 {
            let id = filler;
            let count = (remaining / f64::from(rules.values[id.0 as usize])).round() as u32;
            demand(&mut items, id, count);
        }
        self.campaigns.tribute.items = items;
        self.campaigns.tribute.value = value;
        self.tribute_letter(Stage::Offer, rules);
    }

    //只有定时阶段读取到期时间，关窗和读档都不会重新计算起点。
    fn wait_tribute(&mut self, stage: Stage, hours: f32) {
        self.campaigns.tribute.stage = stage;
        self.campaigns.tribute.due = self.sim_time + hours * SIM_SECONDS_PER_HOUR;
    }

    //酋长离场立即撤销来信，防止收取已失去来源的贡品。
    fn stop_tribute(&mut self) {
        if matches!(self.campaigns.tribute.stage, Stage::Ended) { return; }
        self.close_tribute_letter();
        self.campaigns.tribute.stage = Stage::Ended;
        self.campaigns.tribute.items.clear();
        if let Some(camp) = self.enemy_camps.iter_mut().find(|c| Some(c.id) == self.campaigns.tribute.camp) {
            camp.peaceful_truce = false;
        }
        self.on_chief_death();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //新营地仍与其他自主邀请共享当天的名额，已接取的任务按各自时间推进。
    pub(crate) fn step_tribute(&mut self, waves: &mut Vec<CampRaider>) {
        if !self.is_camp_placed || self.game_mode == GameModeKind::Peaceful ||
            (!self.is_blue_tribute() && !matches!(self.campaigns.goblin_war, GoblinWarStage::NotStarted | GoblinWarStage::RaidCampActive)) {
            return;
        }
        let t = &self.campaigns.tribute;
        if matches!(t.stage, Stage::Ended) { return; }
        if t.camp.is_some() && self.tribute_boss().is_none() {
            if self.is_blue_tribute() { self.end_blue_tribute(); } else { self.stop_tribute(); }
            return;
        }
        if self.sim_time < t.due || t.bulletin.is_some() && !matches!(t.stage, Stage::Preparing) { return; }
        let Some(data) = self.resources.vanilla.clone() else { return; };
        let rules = &data.tribute;
        match t.stage {
            Stage::Initial => {
                let threshold = self.loot_count(rules.threshold);
                self.wait_tribute(Stage::CheckWorth(threshold), rules.check_hours);
            }
            Stage::CheckWorth(threshold) => {
                let worth = self.players.first().map_or_else(|| compute_town_net_worth(self), |p| p.net_worth);
                if worth > threshold { self.wait_tribute(Stage::NewCamp, 0.0); }
                else { self.wait_tribute(Stage::CheckWorth(threshold), rules.check_hours); }
            }
            Stage::NewCamp if self.can_offer_story() => {
                let kind = CampKind::GoblinRaidCamp;
                let Some(id) = self.spawn_enemy_camp(kind, kind.label(), rules.camp_distance) else { return; };
                self.enemy_camps.iter_mut().find(|c| c.id == id).unwrap().peaceful_truce = true;
                self.campaigns.goblin_war = GoblinWarStage::RaidCampActive;
                self.campaigns.last_story_offer_day = self.calendar.total_day();
                self.campaigns.tribute.camp = Some(id);
                self.campaigns.tribute.paid = 0;
                self.campaigns.tribute.raid_runs = vec![0; rules.raids.len()];
                self.install_raid_stores(id, &rules.stockpiles);
                self.remember_chief(id);
                self.ask_tribute(rules);
            }
            Stage::Preparing => self.tribute_letter(Stage::Due, rules),
            Stage::Repeat => self.ask_tribute(rules),
            Stage::Recall => self.tribute_letter(Stage::Talk { gift: true, page: rules.recall.start_node.clone() }, rules),
            Stage::Raids(done) => self.tribute_raid(done, rules, waves),
            Stage::Leaving => self.tribute_letter(Stage::Talk { gift: false, page: rules.departure.start_node.clone() }, rules),
            _ => return,
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
