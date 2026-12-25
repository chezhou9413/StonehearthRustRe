use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::{defs::ResourceId, vanilla::goblin_tribute::Rules};

use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::campaigns::{CampKind, GoblinWarStage};
use crate::campaigns_step::CampRaider;
use crate::combat::MonsterKind;
use crate::embark::GameModeKind;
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

//收件人查看的实物清单与交付条件。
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

impl Tribute {
    //重连时只顺延尚未触发的剧情，已经派出的队伍仍按战场时钟撤离。
    pub(crate) fn resume(&mut self, elapsed: f32) {
        self.due += elapsed;
        if let Some(at) = &mut self.aftermath.warning_at { *at += elapsed; }
        self.scouts.resume(elapsed);
        self.invasion.resume(elapsed);
    }
}

impl GameWorld {
    //两次收集任务在剧情上互斥，沿用同一份已预约物品和公告编号检查。
    fn is_blue_tribute(&self, owner: u8) -> bool {
        self.towns[owner as usize].story.tribute.camp.is_some() && self.towns[owner as usize].story.tribute.camp == self.towns[owner as usize].story.khan.camp
    }

    //蓝锣营地按自己的首领编号匹配，普通营地仍由酋长发信。
    fn tribute_boss(&self, owner: u8) -> Option<&crate::HostileUnit> {
        if self.is_blue_tribute(owner) { return self.khan_leader(owner); }
        let id = self.towns[owner as usize].story.tribute.camp?;
        self.hostiles.iter().find(|h| h.camp_id == Some(id) && h.kind == MonsterKind::GoblinChieftain && h.hp > 0.0)
    }

    //新一轮谈判从蓝锣的起价开始，不沿用以前哥布林营地的涨价记录。
    pub(crate) fn start_blue_tribute(&mut self, owner: u8) {
        let data = self.resources.vanilla.clone().unwrap();
        let story = &mut self.towns[owner as usize].story;
        let t = &mut story.tribute;
        t.camp = story.khan.camp;
        t.paid = 0;
        t.value = 0.0;
        self.ask_tribute(owner, &data.tribute);
    }

    //蓝锣收集结束时撤下失效通知，不能触发早期哥布林战役。
    pub(crate) fn end_blue_tribute(&mut self, owner: u8) {
        if !self.is_blue_tribute(owner) { return; }
        self.close_tribute_letter(owner);
        let t = &mut self.towns[owner as usize].story.tribute;
        t.camp = None;
        t.stage = Stage::Ended;
        t.items.clear();
    }

    //开场白未读完时，之前战役的交付次数不计入本营地。
    pub(crate) fn blue_payments(&self, owner: u8) -> u8 {
        if self.is_blue_tribute(owner) { self.towns[owner as usize].story.tribute.paid } else { 0 }
    }

    //从城镇面板重开本城的当前来信，包含已收起的备货页。
    pub fn tribute_bulletin(&self, owner: u8) -> Option<&crate::BulletinItem> {
        let id = self.town(owner).story.tribute.bulletin?;
        self.bulletins.iter().find(|b| b.id == id && b.recipient == Some(owner) && b.visible_for(owner))
    }

    //任务窗口和房主扣货使用相同的实物台账，排除已预约货物与开封余量。
    pub fn tribute_progress(&self, owner: u8, bulletin: u32) -> Option<TributeProgress> {
        let t = &self.towns[owner as usize].story.tribute;
        if t.bulletin != Some(bulletin) || !matches!(t.stage, Stage::Offer | Stage::Preparing | Stage::Due) {
            return None;
        }
        let stock = self.physical_stock(owner);
        Some(TributeProgress {
            items: t.items.iter().map(|&(id, count)| (id, stock[id.0 as usize], count)).collect(),
            preparing_hours: matches!(t.stage, Stage::Preparing).then(|| (t.due - self.sim_time).max(0.0) / SIM_SECONDS_PER_HOUR),
            due: matches!(t.stage, Stage::Due),
            round: Some((t.paid + 1, if self.is_blue_tribute(owner) { self.resources.vanilla.as_ref()?.orc_war.tribute.successes }
                else { self.resources.vanilla.as_ref()?.tribute.successes })),
        })
    }

    //记录酋长实际派出的队伍数，最后一波出发后保留进度直到撤营。
    pub fn tribute_raid_progress(&self, owner: u8) -> Option<(u8, u8)> {
        let total = self.resources.vanilla.as_ref()?.tribute.raid_count;
        let sent = match self.towns[owner as usize].story.tribute.stage {
            Stage::Raids(n) => n,
            Stage::Leaving => total,
            _ => return None,
        };
        Some((sent, total))
    }

    //战役面板区分首次邀请、停火、撤离和交战。
    pub fn tribute_status(&self, owner: u8) -> &'static str {
        if self.game_mode == GameModeKind::Peaceful { return lang::tr("sim.campaigns_tribute.will_looting_camp_peace_mode"); }
        match self.towns[owner as usize].story.tribute.stage {
            Stage::Initial | Stage::CheckWorth(_) => lang::tr("sim.campaigns_tribute.waiting_net_value_town_meet"),
            Stage::NewCamp if self.towns[owner as usize].story.tribute.value == 0.0 => lang::tr("sim.campaigns_tribute.waiting_chief_arrive"),
            Stage::NewCamp => lang::tr("sim.campaigns_tribute.goblin_withdrawn_waiting_next_team"),
            Stage::Offer => lang::tr("sim.campaigns_tribute.chief_waiting_answer"),
            Stage::Preparing => lang::tr("sim.campaigns_tribute.we_re_preparing_tributes_temporary"),
            Stage::Due => lang::tr("sim.campaigns_tribute.chief_returned_awaits_delivery"),
            Stage::Paid => lang::tr("sim.campaigns_tribute.chief_taken_tribute_awaits_confirmation"),
            Stage::Repeat => lang::tr("sim.campaigns_tribute.we_ve_delivered_tribute_waiting"),
            Stage::Refused | Stage::Failed => lang::tr("sim.campaigns_tribute.commitments_withdrawn_pending_confirmation_respo"),
            Stage::Recall | Stage::Talk { gift: true, .. } => lang::tr("sim.campaigns_tribute.ogo_about_recall_chief"),
            Stage::Leaving | Stage::Talk { gift: false, .. } => lang::tr("sim.campaigns_tribute.goblin_ready_evacuate"),
            _ => lang::tr("sim.campaigns_tribute.sheik_goblin_s_raiding_camp"),
        }
    }

    //保留物品种类的等概率抽样，命中豁免品也消耗一次机会。
    fn ask_tribute(&mut self, owner: u8, rules: &Rules) {
        let t = &self.towns[owner as usize].story.tribute;
        let blue = self.is_blue_tribute(owner).then(|| &self.resources.vanilla.as_ref().unwrap().orc_war.tribute);
        let filler = blue.map_or(&rules.fillers, |spec| &spec.fillers)[self.biome.climate as usize];
        let value = if t.value == 0.0 { blue.map_or(rules.initial_value, |spec| spec.initial) } else { t.value * rules.growth };
        let mut remaining = value;
        let stock = self.physical_stock(owner);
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
        self.towns[owner as usize].story.tribute.items = items;
        self.towns[owner as usize].story.tribute.value = value;
        self.tribute_letter(owner, Stage::Offer, rules);
    }

    //只有定时阶段读取到期时间，关窗和读档都不会重新计算起点。
    fn wait_tribute(&mut self, owner: u8, stage: Stage, hours: f32) {
        self.towns[owner as usize].story.tribute.stage = stage;
        self.towns[owner as usize].story.tribute.due = self.sim_time + hours * SIM_SECONDS_PER_HOUR;
    }

    //酋长离场立即撤销来信，防止收取已失去来源的贡品。
    fn stop_tribute(&mut self, owner: u8) {
        if matches!(self.towns[owner as usize].story.tribute.stage, Stage::Ended) { return; }
        self.close_tribute_letter(owner);
        self.towns[owner as usize].story.tribute.stage = Stage::Ended;
        self.towns[owner as usize].story.tribute.items.clear();
        if let Some(camp) = self.enemy_camps.iter_mut().find(|c| Some(c.id) == self.towns[owner as usize].story.tribute.camp) {
            camp.peaceful_truce = false;
        }
        self.on_chief_death(owner);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //哥布林战役按本城财富和战役时钟推进，其他支线邀请不占用战役入口。
    pub(crate) fn step_tribute(&mut self, owner: u8, waves: &mut Vec<CampRaider>) {
        if self.game_mode == GameModeKind::Peaceful ||
            (!self.is_blue_tribute(owner) && !matches!(self.towns[owner as usize].story.goblin_war, GoblinWarStage::NotStarted | GoblinWarStage::RaidCampActive)) {
            return;
        }
        let t = &self.towns[owner as usize].story.tribute;
        if matches!(t.stage, Stage::Ended) { return; }
        if t.camp.is_some() && self.tribute_boss(owner).is_none() {
            if self.is_blue_tribute(owner) { self.end_blue_tribute(owner); } else { self.stop_tribute(owner); }
            return;
        }
        if self.sim_time < t.due || t.bulletin.is_some() && !matches!(t.stage, Stage::Preparing) { return; }
        let Some(data) = self.resources.vanilla.clone() else { return; };
        let rules = &data.tribute;
        match t.stage {
            Stage::Initial => {
                let threshold = self.loot_count(rules.threshold);
                self.wait_tribute(owner, Stage::CheckWorth(threshold), rules.check_hours);
            }
            Stage::CheckWorth(threshold) => {
                let worth = self.town(owner).scores.net_worth();
                if worth > threshold { self.wait_tribute(owner, Stage::NewCamp, 0.0); }
                else { self.wait_tribute(owner, Stage::CheckWorth(threshold), rules.check_hours); }
            }
            Stage::NewCamp => {
                let kind = CampKind::GoblinRaidCamp;
                let stores = rules.stockpiles.iter().map(|s| s.offset).collect::<Vec<_>>();
                let Some(center) = self.campaign_camp_site(owner, rules.camp_range, rules.camp_radius, &stores) else {
                    if let Some([base, extra]) = rules.camp_retry {
                        let delay = base + self.next_rand_f32() * extra;
                        self.wait_tribute(owner, Stage::NewCamp, delay);
                    } else {
                        self.towns[owner as usize].story.tribute.stage = Stage::Ended;
                        self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    }
                    return;
                };
                let id = self.place_enemy_camp(owner, kind, kind.label(), center, kind.initial_garrison());
                self.scout_camp(id);
                self.enemy_camps.iter_mut().find(|c| c.id == id).unwrap().peaceful_truce = true;
                self.towns[owner as usize].story.goblin_war = GoblinWarStage::RaidCampActive;
                self.towns[owner as usize].story.tribute.camp = Some(id);
                self.towns[owner as usize].story.tribute.paid = 0;
                self.towns[owner as usize].story.tribute.raid_runs = vec![0; rules.raids.len()];
                self.remember_chief(owner, id);
                self.ask_tribute(owner, rules);
            }
            Stage::Preparing => self.tribute_letter(owner, Stage::Due, rules),
            Stage::Repeat => self.ask_tribute(owner, rules),
            Stage::Recall => self.tribute_letter(owner, Stage::Talk { gift: true, page: rules.recall.start_node.clone() }, rules),
            Stage::Raids(done) => self.tribute_raid(owner, done, rules, waves),
            Stage::Leaving => self.tribute_letter(owner, Stage::Talk { gift: false, page: rules.departure.start_node.clone() }, rules),
            _ => return,
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
