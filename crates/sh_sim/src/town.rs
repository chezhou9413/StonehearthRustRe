use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceCatalog;

use crate::campaigns::TownBannerBuff;
use crate::combat::CombatParty;
use crate::ecology::TownProgression;
use crate::embark::KingdomKind;
use crate::multiplayer::PlayerId;
use crate::survival::DailyImmigrationReport;
use crate::world::GameWorld;

//临时索引覆盖全部玩家编号，城镇实体只按已分配的编号创建。
pub const MAX_TOWNS: usize = PlayerId::MAX as usize + 1;

pub mod journal;
mod combat;
pub(crate) mod safety;
mod scores;
mod saplings;
pub use saplings::GrowingSapling;
mod seeds;
pub use seeds::SeedStock;
pub use scores::{FoodLocation, TownScores, InventoryLine};

//每位玩家独立维护城镇警报、等级、解锁内容、编队与每日报告。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TownState {
    pub owner: PlayerId,
    pub town_alert: bool,
    pub(crate) combat: combat::TownCombat,
    pub(crate) safety: safety::Alert,
    //倒地立即求救，此项决定地面安置后是否继续等待转床。
    pub auto_rescue: bool,
    #[serde(default)]
    pub preferences: crate::quests::TownPreferences,
    //全镇工作许可独立于每位居民的个人分工。
    pub work_enabled: crate::WorkOrderFlags,
    //个人分工按职业和配方原始分类记录，语言切换不影响派工。
    #[serde(default)]
    pub craft_exclusions: std::collections::BTreeMap<u32, (crate::JobId, std::collections::BTreeSet<String>)>,
    #[serde(default)]
    pub ingredient_preferences: std::collections::BTreeMap<String, std::collections::BTreeMap<usize, crate::ResourceId>>,
    //已获接诊、正在前往病床或卧床等待送药的居民，按登记次序保存。
    pub medic_requests: Vec<u32>,
    pub town_progression: TownProgression,
    //联机快照一次携带多个城镇，剧情树单独分配，避免放大快照的栈占用。
    pub story: Box<crate::campaigns::TownCampaign>,
    pub(crate) town_step: Option<(crate::campaigns_town::TownStep, f32)>,
    pub(crate) serial: u8,
    pub banner_buff: TownBannerBuff,
    pub scores: TownScores,
    pub journal: Vec<journal::JournalDay>,
    pub peak_population: u32,
    pub(crate) last_full_notice: Option<f32>,
    pub daily_report: Option<DailyImmigrationReport>,
    pub last_daily_report_day: u32,
    //本城自然袭击剩余游戏小时，未安营和离线期间暂停。
    pub raid_hours_left: Option<f32>,
    pub(crate) forest: crate::campaigns_raids::forest::Schedule,
    //已抽到的档位等待独立推进，按任务入口记录需要缩放的出击次数。
    pub(crate) raid_pending: Option<(usize, f32)>,
    pub(crate) raid_runs: std::collections::BTreeMap<String, u32>,
    //面向本城玩家的敌袭序号，与全局战斗编队编号分开。
    #[serde(default)]
    pub(crate) raid_number: u32,
    //自然袭击和营地出兵共用本城的下一次出击时间。
    #[serde(default)]
    pub(crate) raid_rest_until: u64,
    pub cheer_day: Option<crate::buffs::BuffKind>,
    pub(crate) cheer_expires: u64,
    pub(crate) next_cheer_pulse: Option<u64>,
    pub parties: [CombatParty; 4],
    pub orders: crate::orders::TownOrders,
    //工坊见闻只用于配方相关的偏好。实际派工仍检查在任人数和等级。
    pub(crate) known_crafters: crate::jobs::JobSet,
    pub unlocked_recipes: HashSet<String>,
    pub unlocked_crops: HashSet<String>,
    pub(crate) visits: crate::traveler::VisitSchedule,
    pub(crate) farewell: Option<crate::reembark::Farewell>,
    pub(crate) hunting: crate::campaigns_quests::hunting::Hunting,
    //战役告知本城的据点，按位图下标和掩码保存，撤营后仍然记得位置。
    pub(crate) scouted_terrain: Vec<(u32, u32)>,
    pub(crate) caravans: crate::shop::Caravans,
    pub turret_count: u16,
    pub trap_count: u16,
}

impl TownState {
    //联机每次同步城镇时只比较稀疏的据点探索记录。
    pub fn same_scouting(&self, other: &Self) -> bool {
        self.scouted_terrain == other.scouted_terrain
    }

    //战斗音乐和守护来客共用本城居民实际参与的战斗。
    pub fn in_combat(&self) -> bool {
        self.combat.active()
    }

    //每个城镇单独保存警戒命令和交战状态。
    pub fn new(owner: PlayerId) -> Self {
        Self {
            owner,
            town_alert: false,
            combat: Default::default(),
            safety: Default::default(),
            auto_rescue: true,
            preferences: Default::default(),
            work_enabled: crate::WorkOrderFlags::default(),
            craft_exclusions: Default::default(),
            ingredient_preferences: Default::default(),
            medic_requests: Vec::new(),
            town_progression: TownProgression::default(),
            story: Default::default(),
            town_step: None,
            serial: 0,
            banner_buff: TownBannerBuff::None,
            scores: TownScores::default(),
            journal: Vec::new(),
            peak_population: 0,
            last_full_notice: None,
            daily_report: None,
            last_daily_report_day: 1,
            raid_hours_left: None,
            forest: Default::default(),
            raid_pending: None,
            raid_runs: Default::default(),
            raid_number: 0,
            raid_rest_until: 0,
            cheer_day: None,
            cheer_expires: 0,
            next_cheer_pulse: None,
            parties: CombatParty::default_parties(),
            orders: Default::default(),
            known_crafters: Default::default(),
            unlocked_recipes: HashSet::new(),
            unlocked_crops: HashSet::new(),
            visits: Default::default(),
            farewell: None,
            hunting: Default::default(),
            scouted_terrain: Vec::new(),
            caravans: Default::default(),
            turret_count: 0,
            trap_count: 0,
        }
    }

    //按本城的王国清单授予开局种子。
    pub fn init_kingdom_crops(&mut self, resources: &ResourceCatalog, kingdom: KingdomKind, profile: Option<u8>) {
        self.unlocked_crops.clear();
        if let Some(vanilla) = &resources.vanilla {
            self.unlocked_crops.extend(vanilla.initial_crops(kingdom as u8, profile).iter().cloned());
        }
    }
}

impl GameWorld {
    //读档和联机快照都按编号直接访问城镇，先检查城镇与成员的对应关系。
    pub fn valid_town_slots(towns: &[TownState], players: &[crate::ConnectedPlayer]) -> bool {
        (1..=MAX_TOWNS).contains(&towns.len())
            && towns.iter().enumerate().all(|(i, t)| t.owner as usize == i)
            && players.iter().all(|p| (p.player_id as usize) < towns.len())
    }

    //同步各城的工作通知槽位，保留已收到的任务。
    pub fn resize_town_requests(&mut self) {
        self.job_requests.resize_with(self.towns.len(), Default::default);
        self.farm_requests.resize(self.towns.len(), false);
        self.labor_requests.resize_with(self.towns.len(), Default::default);
    }

    //入房和客机同步共用编号顺序，空出来的编号留给下次分配。
    pub fn ensure_town(&mut self, owner: PlayerId) {
        if (owner as usize) < self.towns.len() { return; }
        while self.towns.len() <= owner as usize {
            self.towns.push(TownState::new(self.towns.len() as PlayerId));
        }
        self.resize_town_requests();
    }

    //读取指定玩家的城镇状态。
    #[inline]
    pub fn town(&self, owner: PlayerId) -> &TownState {
        &self.towns[owner as usize]
    }

    //获取指定玩家城镇的可变引用
    #[inline]
    pub fn town_mut(&mut self, owner: PlayerId) -> &mut TownState {
        &mut self.towns[owner as usize]
    }

    //查询指定城镇当前最高农夫等级（未有农夫时为 0）
    pub fn max_farmer_level(&self, owner: PlayerId) -> u8 {
        self.job_staff_stats(owner, crate::jobs::JobId::Farmer).1
    }

    //无官方王国数据时沿用基础作物目录。
    pub fn crop_known(&self, owner: PlayerId, key: &str) -> bool {
        self.resources.vanilla.is_none() || self.town(owner).unlocked_crops.contains(key)
    }

    //选种指令同时检查本城的种子解锁和农夫等级。
    pub(crate) fn check_crop(&self, owner: PlayerId, crop: sh_assets::defs::CropId)
        -> Result<(), crate::farming::FarmChangeError>
    {
        use crate::farming::FarmChangeError;
        let def = self.crops.get(crop);
        if !self.crop_known(owner, &def.key) { return Err(FarmChangeError::SeedRequired); }
        if self.max_farmer_level(owner) < def.level_requirement {
            return Err(FarmChangeError::LevelRequired(def.level_requirement));
        }
        Ok(())
    }

    //种子只供未学会对应作物的城镇使用。
    pub fn can_use_seed(&self, owner: PlayerId, id: crate::ResourceId) -> bool {
        self.resources.get(id).meta.unlock_crop.as_ref().is_some_and(|crop| {
            self.crops.contains_crop(crop) && !self.crop_known(owner, crop)
        })
    }

    //先核对整批用量，再领取点中的种子和同类余量。房主在同一条指令中完成扣除和解锁。
    pub(crate) fn use_crop_seed(&mut self, owner: PlayerId, key: &str, source: crate::installation::StockSelection) {
        let Some(kind) = self.resources.find(key) else { return };
        let (key, amount) = if let Some(key) = self.resources.get(kind).meta.unlock_crop.as_ref() {
            (key.clone(), 1)
        } else if let Some((key, amount)) = self.field_seed(owner, kind) {
            (key.to_owned(), amount)
        } else { return };
        if !self.crops.contains_crop(&key) { return; }
        let success = !self.crop_known(owner, &key) && (amount == 1 || self.owned_count(owner, kind) >= amount)
            && self.consume_selected_item(owner, kind, source);
        if success {
            for _ in 1..amount {
                self.take_owned_item(owner, kind).expect("刚核对过的散籽应能在同一条指令中领取");
            }
            self.unlock_crop_for(owner, &key);
        }
        self.events.push(crate::SimEvent::CropSeedUsed { owner, item: kind, success });
    }

    //先传授入门配方，再抽普通和压轴配方。本城没有可学配方时保留卷轴。
    pub fn use_recipe_scroll(&mut self, owner: PlayerId, key: &str, source: crate::installation::StockSelection) -> bool {
        let resources = self.resources.clone();
        let Some(kind) = resources.find(key) else { return false };
        let Some(groups) = resources.encounters.scrolls.get(&kind) else { return false };
        for group in groups {
            let choices: Vec<_> = group.iter().filter(|id| self.can_learn_mod_recipe(owner, id)).collect();
            if choices.is_empty() { continue; }
            if !self.consume_selected_item(owner, kind, source) { return false; }
            let picked = self.next_rand_u32() as usize % choices.len();
            return self.unlock_recipe_for(owner, choices[picked]);
        }
        self.push_bulletin_for(owner, crate::BulletinKind::Info, resources.get(kind).display_name.clone(),
            "i18n(sim.town.city_learned_all_drawings_scroll)".into(), None, Vec::new());
        false
    }

    //种子与剧情奖励共用城镇解锁记录。
    pub fn unlock_crop_for(&mut self, owner: PlayerId, crop_key: &str) -> bool {
        let changed = self.town_mut(owner).unlocked_crops.insert(crop_key.to_string());
        if changed {
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
        changed
    }

    //单张配方在首次学会时才发通知。
    pub fn unlock_recipe_for(&mut self, owner: PlayerId, recipe_key: &str) -> bool {
        self.unlock_recipes_for(owner, [recipe_key.to_owned()])
    }

    //同一批传授只更新一次世界版本，外族专属和默认开放的配方不计入远征传承。
    pub(crate) fn unlock_recipes_for(&mut self, owner: PlayerId, ids: impl IntoIterator<Item = String>) -> bool {
        let mut changed = false;
        for id in ids {
            if let Some(job) = self.learnable_recipe_job(owner, &id) {
                let town = self.town_mut(owner);
                if town.unlocked_recipes.insert(id) {
                    town.known_crafters.insert(job);
                    changed = true;
                }
            }
        }
        if changed {
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            self.refresh_recipe_preferences(owner);
            self.reconsider_workshops(owner);
        }
        changed
    }
}
