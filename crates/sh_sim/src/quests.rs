use sh_assets::i18n::{self as lang, ExpectText as _};
mod delivery;
mod storage;
pub use storage::{NetworkData, QuestStorage, TownPreferences};
mod mod_delivery;
mod defence;
mod tricks;
pub(crate) mod festival;
pub(crate) use tricks::Shower;

use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::building_template::BuildMaterial;
use sh_assets::defs::{ResourceCategory, ResourceId};

use crate::building::ConstructionPhase;
use crate::ecology::{BulletinKind, TownProgression};
use crate::entity::CitizenRace;
use crate::jobs::JobId;
use crate::resources::SimEvent;
use crate::storage::ItemQuality;
use crate::survival::{
    DailyImmigrationReport, food_score_for, morale_for, compute_town_net_worth,
    upsert_thought,
};
use crate::world::GameWorld;

// 单个任务目标需求类型（覆盖收集/交付、城镇净值、人口、建筑、士气、战力等级、精良品质与放置家具）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum QuestRequirementKind {
    Wood(u32),
    Stone(u32),
    Clay(u32),
    Fiber(u32),
    Food(u32),
    Vegetables(u32),
    Gold(u32),
    CraftedItem { key: String, label: String, count: u32 },
    PlacedFurniture { keyword: String, label: String, count: u32 },
    NetWorth(u32),
    Citizens(usize),
    CompletedBuildings(usize),
    TownMorale(u32),
    CombatJobLevel { min_level: u8, count: usize },
    FineItems(u32),
    PreparedFood(u32),
    HappyCitizens { minimum: u8, count: Option<u32> },
    TradeSpent(u32),
    TradeEarned(u32),
    JobLevel(JobId, u8),
    Monument { uri: String, name: String },
    StockGroup { items: Vec<ResourceId>, label: String, count: u32 },
    OneOf(Vec<ResourceId>),
}

// 任务目标条目（keep_items = true 仅校验达标不扣除，false 表示交付时消耗对应物品/金币）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QuestRequirement {
    pub kind: QuestRequirementKind,
    #[serde(default)]
    pub keep_items: bool,
}

// 界面展示用的单条实时进度快照
#[derive(Debug, Clone)]
pub struct RequirementProgress {
    pub label: String,
    pub current: u32,
    pub target: u32,
    pub met: bool,
    pub keep_items: bool,
    pub icon_path: &'static str,
}

// 活跃任务目标模式
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum QuestObjective {
    Deliver {
        requirements: Vec<QuestRequirement>,
        deadline_hours: Option<f32>,
        #[serde(default)]
        elapsed_hours: f32,
    },
    EndTitanstorm,
    EndGoblinWar,
    KhanChallenge,
    DefeatCamp {
        camp_id: u32,
        camp_name: String,
        total_guards: usize,
        total_props: usize,
    },
    DispatchSelection { mission: crate::ClanDispatch },
    DispatchTimer {
        mission: crate::ClanDispatch,
        map: ironvoxel::MapId,
        label: String,
        remaining_hours: f32,
        total_hours: f32,
    },
    TownUpgradeTrial {
        target_tier: u8,
        path_id: u8,
        path_name: String,
        icon_path: String,
        requirements: Vec<QuestRequirement>,
    },
    HuntHerd {
        remaining_hours: f32,
        total_hours: f32,
        initial_critters: usize,
    },
}

// 任务完成奖励定义
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct QuestReward {
    pub gold: u32,
    #[serde(default)]
    pub items: Vec<(String, u32)>,
    #[serde(default)]
    pub talisman_job: Option<u8>,
    pub summary: String,
}

// 玩家当前追踪中的完整任务记录
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveQuest {
    pub id: u32,
    pub owner: u8,
    pub tag: String,
    pub title: String,
    pub description: String,
    pub speaker_name: String,
    pub portrait_path: String,
    #[serde(default)]
    pub focus_pos: Option<[f32; 3]>,
    pub objective: QuestObjective,
    pub reward: QuestReward,
    #[serde(default)]
    pub can_abandon: bool,
    #[serde(default)]
    pub bulletin_id: Option<u32>,
}

const IC_FOOD: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/food.png";
const IC_GOLD: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/gold.png";
const IC_COMBAT: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/combat.png";
const IC_HAPPINESS: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/happiness.png";
const IC_PLACED: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/placed.png";
const IC_QUALITY: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/delivery_quest_dialog/images/quality.png";
const IC_NETWORTH: &str = "stonehearth/ui/game/bulletin/bulletin_dialog/city_tier_dialog/images/netWorthCriteria.png";

impl GameWorld {
    //按本城实际选定的炉火或纪念碑查询该王国的诏书。
    pub fn proclamation(&self, owner: u8, tier: u8) -> Option<&sh_assets::vanilla::proclamation::Proclamation> {
        let city = &self.town(owner).town_progression;
        let path = match tier {
            2 => city.tier2_hearth?,
            3 => city.tier3_shrine?,
            _ => return None,
        };
        Some(&self.town_trial(owner, tier, path).proclamation)
    }

    //根据本城当前人口、库存和炉火奖励预览审核结果。
    pub fn live_immigration_preview(&self, owner: u8) -> DailyImmigrationReport {
        let town_size = self
            .citizens
            .iter()
            .filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
            .count();
        let player = self.players.iter().find(|p| p.player_id == owner).unwrap();
        let hearth_bonus = self.immigration_bonus(owner);
        DailyImmigrationReport {
            date: self.calendar.clone(),
            town_name: player.town_name.clone(),
            town_size,
            food_available: food_score_for(self, owner),
            food_target: DailyImmigrationReport::vanilla_food_target(town_size),
            net_worth: player.net_worth.saturating_add(hearth_bonus),
            hearth_bonus,
            net_worth_target: DailyImmigrationReport::vanilla_net_worth_target(town_size),
            pending_decision: false,
            admitted_id: None,
        }
    }

    // 统计某类资源（木/石/黏土/纤维/食物/成品）的当前可用数量
    fn count_matching_resource(&self, owner: u8, pred: impl Fn(ResourceId) -> bool) -> u32 {
        self.owned_units(owner, pred)
    }

    //统计成品账本与实体库存中某关键物品的合计数量
    pub fn count_quest_item(&self, owner: u8, key: &str) -> u32 {
        let Some(id) = self.resources.find(key) else { return self.reserve_count(owner, key) };
        let free = self.free_fixture_account(owner, id).map_or(0, |(_, n)| n);
        free.saturating_add(self.owned_count(owner, id))
    }

    //界面和提交共用进度判定，普通交货与试炼按各自的库存范围核算。
    fn evaluate_quest_requirement(&self, owner: u8, objective: &QuestObjective,
        req: &QuestRequirement, available: Option<u32>) -> RequirementProgress {
        let (label, current, target, icon_path) = match &req.kind {
            QuestRequirementKind::Wood(n) => (
                "i18n(sim.quests.timber_reserves)".to_string(),
                available.unwrap_or_else(|| crate::material_stock(self, owner, BuildMaterial::Wood)),
                *n,
                IC_PLACED,
            ),
            QuestRequirementKind::Stone(n) => (
                "i18n(sim.quests.stone_reserve)".to_string(),
                available.unwrap_or_else(|| crate::material_stock(self, owner, BuildMaterial::Stone)),
                *n,
                IC_PLACED,
            ),
            QuestRequirementKind::Clay(n) => (
                "i18n(sim.quests.clay_reserves)".to_string(),
                available.unwrap_or_else(|| crate::material_stock(self, owner, BuildMaterial::Clay)),
                *n,
                IC_PLACED,
            ),
            QuestRequirementKind::Fiber(n) => (
                "i18n(sim.quests.fibres_fabric_raw_materials)".to_string(),
                available.unwrap_or_else(|| self.count_matching_resource(owner, |id| {
                    self.resources.get(id).category == ResourceCategory::Fiber
                })),
                *n,
                IC_PLACED,
            ),
            QuestRequirementKind::Vegetables(n) => (
                "i18n(sim.quests.fresh_vegetable_basket)".to_owned(),
                available.unwrap_or_else(|| self.count_matching_resource(owner, |id| self.is_vegetable_basket(id))),
                *n, IC_FOOD,
            ),
            QuestRequirementKind::Food(n) => (
                "i18n(sim.quests.value_urban_food)".to_string(),
                available.unwrap_or_else(|| food_score_for(self, owner)),
                *n,
                IC_FOOD,
            ),
            QuestRequirementKind::Gold(n) => (
                "i18n(sim.quests.city_gold_coins)".to_string(),
                available.unwrap_or_else(|| self.shop_gold(owner)),
                *n,
                IC_GOLD,
            ),
            QuestRequirementKind::CraftedItem { key, label, count } => (
                label.clone(),
                available.unwrap_or_else(|| if matches!(objective, QuestObjective::TownUpgradeTrial { .. }) {
                    self.trial_stored_item(owner, key)
                } else {
                    self.count_quest_item(owner, key)
                }),
                *count,
                IC_QUALITY,
            ),
            QuestRequirementKind::PlacedFurniture { keyword, label, count } => {
                let cur = self
                    .furniture
                    .iter()
                    .filter(|f| f.owner == owner && f.built && (keyword.is_empty() || f.uri.contains(keyword.as_str())))
                    .count() as u32;
                (label.clone(), cur, *count, IC_PLACED)
            }
            QuestRequirementKind::NetWorth(n) => {
                let nw = self
                    .players
                    .iter()
                    .find(|p| p.player_id == owner)
                    .map_or_else(|| compute_town_net_worth(self), |p| p.net_worth);
                ("i18n(sim.quests.total_net_town_value)".to_string(), nw, *n, IC_NETWORTH)
            }
            QuestRequirementKind::Citizens(n) => {
                let cits = self
                    .citizens
                    .iter()
                    .filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
                    .count() as u32;
                ("i18n(sim.quests.number_urban_hearthlings)".to_string(), cits, *n as u32, IC_HAPPINESS)
            }
            QuestRequirementKind::CompletedBuildings(n) => {
                let blds = self
                    .buildings
                    .iter()
                    .filter(|b| b.owner == owner && b.phase == ConstructionPhase::Completed)
                    .count() as u32;
                ("i18n(sim.quests.number_completed_buildings)".to_string(), blds, *n as u32, IC_PLACED)
            }
            QuestRequirementKind::TownMorale(n) => (
                "i18n(sim.quests.town_morale)".to_string(),
                morale_for(self, owner).round().max(0.0) as u32,
                *n,
                IC_HAPPINESS,
            ),
            QuestRequirementKind::CombatJobLevel { min_level, count } => {
                let n_ok = self
                    .citizens
                    .iter()
                    .filter(|c| c.owner == owner && c.job.is_combat() && c.job_level >= *min_level)
                    .count() as u32;
                (lang::message("sim.quests.lv_number_combat_professions", &[format_args!("{min_level}")]), n_ok, *count as u32, IC_COMBAT)
            }
            QuestRequirementKind::PreparedFood(n) => (
                "i18n(sim.quests.cooking_products)".into(), available.unwrap_or_else(|| self.trial_prepared_food(owner)), *n, IC_FOOD,
            ),
            QuestRequirementKind::StockGroup { items, label, count } => (
                label.clone(), available.unwrap_or_else(|| self.count_matching_resource(owner, |id| items.contains(&id))), *count, IC_QUALITY,
            ),
            QuestRequirementKind::OneOf(ids) => (
                ids.iter().map(|&id| self.resources.get(id).display_name.as_str()).collect::<Vec<_>>().join("i18n(sim.quests.or)"),
                available.unwrap_or_else(|| self.count_matching_resource(owner, |id| ids.contains(&id))), 1, IC_QUALITY,
            ),
            QuestRequirementKind::HappyCitizens { minimum, count } => {
                let mut population = 0;
                let mut happy = 0;
                for c in self.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
                    population += 1;
                    if c.happiness >= f32::from(*minimum) {
                        happy += 1;
                    }
                }
                let group = if count.is_some() { "i18n(sim.quests.citizens)" } else { "i18n(sim.quests.total_population)" };
                (lang::message("sim.quests.happiness", &[format_args!("{group}"), format_args!("{minimum}")]), happy, count.unwrap_or(population), IC_HAPPINESS)
            }
            QuestRequirementKind::TradeSpent(n) => (
                "i18n(sim.quests.cumulative_transaction_expenditure)".into(), self.town(owner).town_progression.trade_spent, *n, IC_GOLD,
            ),
            QuestRequirementKind::TradeEarned(n) => (
                "i18n(sim.quests.cumulative_transaction_income)".into(), self.town(owner).town_progression.trade_earned, *n, IC_GOLD,
            ),
            QuestRequirementKind::JobLevel(job, level) => {
                let best = self.citizens.iter().filter(|c| c.owner == owner && c.job == *job)
                    .map(|c| c.job_level).max().unwrap_or(0);
                (lang::message("sim.quests.level", &[format_args!("{}", self.job_display_name(owner, *job))]), u32::from(best), u32::from(*level), IC_COMBAT)
            }
            QuestRequirementKind::Monument { uri, name } => {
                let placed = self.trial_monument(owner, uri).is_some();
                (lang::message("sim.quests.build", &[format_args!("{name}")]), u32::from(placed), 1, IC_PLACED)
            }
            QuestRequirementKind::FineItems(n) => {
                let QuestObjective::TownUpgradeTrial { target_tier, path_id, .. } = objective else {
                    unreachable!("{}", lang::tr("sim.quests.quality_checks_produced_only_city"))
                };
                let trial = self.town_trial(owner, *target_tier, *path_id);
                let grade = trial.minimum_quality.expect_text("sim.quests.quality_testing_must_specify_minimum");
                let label = if grade == 1 {
                    "i18n(sim.quests.quality_goods_general_above)".to_owned()
                } else {
                    sh_assets::i18n::t(&format!("stonehearth.ui.game.bulletin.delivery_quest.quality_label.quality_{grade}"))
                };
                (label, self.trial_quality_items(owner, ItemQuality::from_u8(grade)), *n, IC_QUALITY)
            }
        };
        RequirementProgress {
            label: lang::resolve_text(&label),
            current,
            target,
            met: current >= target,
            keep_items: req.keep_items,
            icon_path,
        }
    }

    //注册一条新的活跃任务并向客户端派发接取反馈事件
    pub fn add_active_quest(&mut self, mut quest: ActiveQuest) -> u32 {
        if quest.id == 0 {
            quest.id = self.alloc_entity_id();
        }
        let qid = quest.id;
        let owner = quest.owner;
        let pos = quest.focus_pos.map(Vec3::from_array).unwrap_or_else(|| self.player_camp(owner));
        self.campaigns.active_quests.retain(|q| q.owner != owner || q.tag != quest.tag);
        self.link_quest_bulletin(&mut quest);
        self.campaigns.active_quests.push(quest);
        self.open_quest_storage(self.campaigns.active_quests.len() - 1);
        self.events.push(SimEvent::QuestAccepted { quest_id: qid, pos, owner });
        qid
    }

    //选择后锁定本城路线，只有放弃原试炼才能改选。
    pub fn choose_town_upgrade_path(&mut self, owner: u8, target_tier: u8, path_id: u8) {
        if !(2..=3).contains(&target_tier) || target_tier != self.city_tier(owner) + 1 || path_id > 2
            || !self.town_choice_pending(owner)
            || self.campaigns.active_quests.iter().any(|q| {
                q.owner == owner && matches!(q.objective, QuestObjective::TownUpgradeTrial { .. })
            })
        {
            return;
        }
        let trial = self.town_trial(owner, target_tier, path_id);
        let Some(reqs) = self.trial_requirements(trial) else { return };
        let spec = TownProgression::upgrade_choices(self.player_kingdom(owner), target_tier)[path_id as usize];
        let Some(card) = self.town_trials(owner).choices[(target_tier - 1) as usize].iter()
            .find(|c| c.path == path_id) else { return };
        let summary = if self.town_campaign(owner).is_some() { card.description.clone() } else { spec.buff_summary.to_owned() };
        let path_name = sh_assets::i18n::resolve_text(&card.name);
        let icon_path = card.icon.trim_start_matches('/').to_owned();
        let notice = sh_assets::i18n::resolve_text(&trial.quest.title);
        let title = sh_assets::i18n::resolve_text(&trial.quest.dialog_title);
        let desc = sh_assets::i18n::resolve_text(&trial.quest.text);
        let on_choice = trial.rewards.on_choice.clone();
        self.unlock_recipes_for(owner, on_choice);
        let (speaker, portrait) = self.faction_herald_identity(owner);
        self.bulletins.retain(|b| b.kind != BulletinKind::CityTier || b.recipient != Some(owner));
        let focus_pos = self.players.iter().find(|p| p.player_id == owner).map(|p| p.camp_center);
        let tag = format!("town_tier_{target_tier}");
        let qid = self.alloc_entity_id();
        let bid = self.push_bulletin(BulletinKind::CityTier, notice, desc.clone(), None, Vec::new());
        self.add_active_quest(ActiveQuest {
            id: qid,
            owner,
            tag,
            title,
            description: desc,
            speaker_name: speaker.to_string(),
            portrait_path: portrait.to_string(),
            focus_pos,
            objective: QuestObjective::TownUpgradeTrial {
                target_tier,
                path_id,
                path_name,
                icon_path,
                requirements: reqs,
            },
            reward: QuestReward {
                gold: 0,
                items: Vec::new(),
                talisman_job: None,
                summary,
            },
            can_abandon: true,
            bulletin_id: Some(bid),
        });
    }

    // 执行任务交付与奖励发放，驱动剧情链或城镇晋升大典
    pub fn complete_active_quest(&mut self, owner: u8, quest_id: u32) -> bool {
        let Some(pos_idx) = self.campaigns.active_quests.iter().position(|q| q.id == quest_id && q.owner == owner) else {
            return false;
        };
        let payment = self.plan_delivery(owner, &self.campaigns.active_quests[pos_idx]);
        if !payment.ready { return false; }
        //先确定能入籍再扣款，营地不通时可保留委托和原料。
        let tag = &self.campaigns.active_quests[pos_idx].tag;
        if self.resources.encounters.quests.get(tag).is_some_and(|d| d.recruit)
            && self.welcome_immigrant(owner, None).is_none() { return false; }
        payment.pay(self, owner);
        self.campaigns.quest_storage.remove(&quest_id);
        if self.request_mod_dispatch(pos_idx) { return true; }
        let quest = self.campaigns.active_quests.remove(pos_idx);
        self.thank_guest(&quest);
        self.finish_mod_delivery(owner, quest.id, &quest.tag, true);
        if let Some(bid) = quest.bulletin_id
            && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid)
        {
            b.resolved = true;
        }
        //金币、实物和职业信物都发往接取任务的城镇。
        let center = self.player_camp(owner);
        if quest.reward.gold > 0 {
            self.set_player_gold(owner, self.player_gold(owner).saturating_add(quest.reward.gold));
        }
        let mut lots = Vec::new();
        for (item_key, qty) in &quest.reward.items {
            if let Some(rid) = self.resources.find(item_key) {
                lots.push((rid, *qty as usize, ItemQuality::Normal));
            } else {
                *self.reserve_entry(owner, item_key) += *qty;
            }
        }
        self.land_supplies(owner, self.resources.vanilla.as_ref().unwrap().embark.gift_radius, &lots);
        if let Some(ji) = quest.reward.talisman_job
            && let Some(job) = JobId::from_index(&self.resources, ji as usize)
        {
            self.drop_promotion_tools(owner, job, 1, ItemQuality::Normal);
        }
        // 触发任务专属后继剧情与城镇晋升状态变更
        if let QuestObjective::TownUpgradeTrial { target_tier, path_id, path_name, .. } = &quest.objective {
            self.apply_town_upgrade_ceremony(owner, *target_tier, *path_id, path_name);
        } else if quest.tag == "amberstone_delivery" {
            self.finish_amberstone_delivery(owner, true);
        }
        //晋升由专属庆典发放心情和声音，不叠加普通委托的完成奖励。
        if !matches!(quest.objective, QuestObjective::TownUpgradeTrial { .. }) {
            for c in &mut self.citizens {
                if c.owner == owner {
                    upsert_thought(c, "quest_complete", "i18n(sim.quests.town_successfully_completed_important_commission)", 6, 10.0);
                }
            }
            self.events.push(SimEvent::QuestCompleted {
                owner, quest_id,
                pos: center,
                is_epic: false,
            });
        }
        self.equipment_dirty = true;
        self.ledger.mark_dirty();
        self.refresh_player_summaries();
        true
    }

    // 放弃指定可取消的任务（用于重选城镇晋升路线或取消限时商队委托）
    pub fn abandon_active_quest(&mut self, owner: u8, quest_id: u32) -> bool {
        let Some(idx) = self.campaigns.active_quests.iter().position(|q| {
            q.id == quest_id && q.owner == owner && q.can_abandon
        }) else {
            return false;
        };
        let q = self.campaigns.active_quests.remove(idx);
        self.release_quest_storage(q.id);
        self.guest_trick(&q);
        self.finish_mod_delivery(owner, q.id, &q.tag, false);
        if let QuestObjective::TownUpgradeTrial { .. } = q.objective {
            self.repeat_town_choice(owner);
        }
        if q.tag == "amberstone_delivery" {
            self.finish_amberstone_delivery(owner, false);
        } else if let QuestObjective::DispatchSelection { mission } = q.objective {
            self.abandon_clan_dispatch(owner, mission);
        }
        if let Some(bid) = q.bulletin_id
            && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == bid)
        {
            b.resolved = true;
        }
        self.events.push(SimEvent::QuestFailed { quest_id, owner });
        true
    }

    // 每帧推进活跃任务的限时倒计时、外派计时器与敌营清除同步
    pub fn step_active_quests(&mut self, dt: f32) {
        self.step_walking_visitors(dt);
        let sim_h = dt / crate::calendar::SIM_SECONDS_PER_HOUR;
        let mut expired = Vec::new();
        let mut finished_dispatch: Vec<u32> = Vec::new();
        for q in &mut self.campaigns.active_quests {
            let online = self.players.iter().any(|p| p.player_id == q.owner && p.online);
            if !online && !matches!(q.objective, QuestObjective::DispatchTimer { .. }) { continue; }
            match &mut q.objective {
                QuestObjective::Deliver { deadline_hours: Some(limit), elapsed_hours, .. } => {
                    *elapsed_hours += sim_h;
                    if *elapsed_hours >= *limit {
                        expired.push((q.id, q.owner, q.title.clone()));
                    }
                }
                QuestObjective::DispatchTimer { map, remaining_hours, .. } => {
                    use ironvoxel::SimulationRate;
                    //平时每秒合并一步，最后一秒逐步结算，离线不消耗归期。
                    let rate = if !online {
                        SimulationRate::Sleeping
                    } else if *remaining_hours * crate::calendar::SIM_SECONDS_PER_HOUR <= 1.0 {
                        SimulationRate::Full
                    } else {
                        SimulationRate::Reduced(std::num::NonZeroU32::new(20).unwrap())
                    };
                    self.campaigns.expeditions.advance(*map, dt, rate, |_, elapsed| {
                        *remaining_hours = (*remaining_hours - elapsed / crate::calendar::SIM_SECONDS_PER_HOUR).max(0.0);
                        if *remaining_hours <= 0.0 { finished_dispatch.push(q.id); }
                    });
                }
                QuestObjective::HuntHerd { remaining_hours, .. } => {
                    *remaining_hours = (*remaining_hours - sim_h).max(0.0);
                    if *remaining_hours <= 0.0 {
                        expired.push((q.id, q.owner, q.title.clone()));
                    }
                }
                _ => {}
            }
        }
        for (qid, owner, title) in expired {
            let idx = self.campaigns.active_quests.iter().position(|q| q.id == qid).unwrap();
            let quest = self.campaigns.active_quests.remove(idx);
            self.release_quest_storage(quest.id);
            if let Some(id) = quest.bulletin_id && let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.resolved = true;
            }
            self.guest_trick(&quest);
            self.finish_mod_delivery(owner, quest.id, &quest.tag, false);
            self.events.push(SimEvent::QuestFailed { quest_id: qid, owner });
            self.push_bulletin_for(owner,
                BulletinKind::Info,
                lang::message("sim.quests.time_bound_commission_expired", &[format_args!("{title}")]),
                "i18n(sim.quests.commission_terminated_visitors_have_left)".into(),
                None,
                Vec::new(),
            );
        }
        for qid in finished_dispatch {
            if let Some(idx) = self.campaigns.active_quests.iter().position(|q| q.id == qid) {
                let q = self.campaigns.active_quests.remove(idx);
                if let QuestObjective::DispatchTimer { mission, map, label, .. } = q.objective {
                    let volunteers = self.campaigns.expeditions.unmount(map).expect("外派任务必须持有队伍");
                    if let Some(b) = self.bulletins.iter_mut().find(|b| b.quest_id == Some(qid)) {
                        b.resolved = true;
                    }
                    self.complete_amberstone_dispatch(q.owner, qid, mission, volunteers, label);
                    if matches!(mission, crate::ClanDispatch::Mod { .. }) {
                        self.finish_mod_delivery(q.owner, q.id, &q.tag, true);
                    }
                }
            }
        }
        //撤军等非胜利事件也会移走营地，保留其余营地的追踪任务。
        self.campaigns.active_quests.retain(|q| match q.objective {
            QuestObjective::DefeatCamp { camp_id, .. } => self.enemy_camps.iter().any(|camp| camp.id == camp_id),
            _ => true,
        });
        self.step_quest_storage();
        self.prune_bulletins();
    }

    //按本城选择发放炉火或纪念碑奖励，两个阶段的祝福同时保留。
    fn apply_town_upgrade_ceremony(&mut self, owner: u8, target_tier: u8, path_id: u8, path_name: &str) {
        let kingdom = self.player_kingdom(owner);
        let spec = TownProgression::upgrade_choices(kingdom, target_tier)[path_id as usize];
        let blessing = if self.town_campaign(owner).is_some() {
            path_name.to_owned()
        } else { format!("{}（{}）", path_name, spec.buff_summary) };
        let p = self.players.iter_mut().find(|p| p.player_id == owner).expect_text("sim.quests.promotion_tasks_must_belong_camped");
        p.town_tier = target_tier;
        let center = Vec3::from_array(p.camp_center);
        let day = self.calendar.total_day();
        let hour = self.calendar.hour;
        let city = &mut self.town_mut(owner).town_progression;
        city.tier = target_tier;
        if target_tier == 2 {
            city.tier2_hearth = Some(path_id);
            city.next_bonus_day = day + u32::from(hour >= if path_id == 0 { 6.0 } else { 18.0 });
            city.glory_level = u16::from(path_id == 2);
            city.shrine_blessing = blessing.clone();
        } else {
            city.tier3_shrine = Some(path_id);
            city.shrine_blessing = format!("{} · {}", city.shrine_blessing, blessing);
        }
        if owner == 0 { self.town_progression = city.clone(); }
        if target_tier == 3 {
            self.sync_town_shrine(owner);
            let rewards = self.town_trial(owner, target_tier, path_id).rewards.clone();
            self.unlock_recipes_for(owner, rewards.recipes);
            for crop in rewards.crops { self.unlock_crop_for(owner, &crop); }
        }
        if self.town_campaign(owner).is_none() { self.after_town_trial(owner, target_tier, path_id); }
        self.grant_town_progression_thought(owner, target_tier);
        let center = self.schedule_ceremony(owner, target_tier, path_id, center);
        self.grant_event_drops(owner, sh_assets::event_rules::Trigger::TownTierUp, center, None);
        self.events.push(SimEvent::TownTierUp {
            pos: center,
            owner,
            tier: target_tier,
        });
        let title = self.proclamation(owner, target_tier)
            .map(|d| sh_assets::i18n::resolve_text(&d.title))
            .unwrap_or_else(|| lang::message("sim.quests.town_s_up_levels_done", &[format_args!("{target_tier}"), format_args!("{path_name}")]));
        self.push_bulletin_for(owner, BulletinKind::CityTierAchieved { tier: target_tier }, title, blessing, None, Vec::new());
    }

    //建旗、炉火和纪念碑分别由城镇发展想法提供四天幸福度。
    pub(crate) fn grant_town_progression_thought(&mut self, owner: u8, tier: u8) {
        let (key, label, bonus) = match tier {
            1 => ("stonehearth:thoughts:town:progression:outpost", "i18n(sim.quests.establishment_outposts)", 10),
            2 => ("stonehearth:thoughts:town:progression:settlement", "i18n(sim.quests.village_establishment)", 15),
            3 => ("stonehearth:thoughts:town:progression:town", "i18n(sim.quests.establishment_towns)", 20),
            _ => return,
        };
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
            crate::survival::add_vanilla_thought(c, catalog, key, label, bonus, 96.0);
        }
    }

}
