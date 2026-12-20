use sh_assets::i18n::{self as lang, ExpectText as _};
use sh_assets::vanilla::town_trials::{GoldGoal, Population, TownTrial, TownTrials, TrialNeed};

use crate::quests::{QuestRequirement, QuestRequirementKind as Need};
use crate::{GameWorld, JobId};

impl GameWorld {
    //独立战役共用本体晋升流程，但只展示本王国登记的路线。
    pub fn town_campaign(&self, owner: u8) -> Option<&sh_assets::vanilla::kingdoms::Progression> {
        self.kingdom_profile(owner)?.progression.as_deref()
    }

    //只在完成神龛试炼后启用该路线的常驻加成。
    pub fn custom_shrine(&self, owner: u8) -> Option<sh_assets::vanilla::kingdoms::Shrine> {
        let path = self.town(owner).town_progression.tier3_shrine?;
        self.town_campaign(owner)?.shrines[path as usize]
    }

    //选项、邀请和任务按当前玩家所属的王国查询。
    pub fn town_trials(&self, owner: u8) -> &TownTrials {
        if let Some(p) = self.town_campaign(owner) { return &p.trials; }
        let kingdom = self.player_kingdom(owner) as usize;
        &self.resources.vanilla.as_ref().expect_text("sim.campaigns_town.town_upgrade_requires_battle_catalogue").town_trials[kingdom]
    }

    //路径编号是存档与命令共用的固定编号，与菜单显示顺序无关。
    pub(crate) fn town_trial(&self, owner: u8, tier: u8, path: u8) -> &TownTrial {
        &self.town_trials(owner).trials[(tier - 2) as usize][path as usize]
    }

    //接取时把条件转换成已有任务结构，完成时重新核对实物和居民状态。
    pub(crate) fn trial_requirements(&self, trial: &TownTrial) -> Option<Vec<QuestRequirement>> {
        let mut requirements = Vec::with_capacity(trial.quest.requirements.len());
        for condition in &trial.quest.requirements {
            let kind = match condition {
                TrialNeed::Happiness { min_value, min_citizens } => Need::HappyCitizens {
                    minimum: *min_value,
                    count: match min_citizens {
                        Population::Count(n) => Some(*n),
                        Population::All(_) => None,
                    },
                },
                TrialNeed::Gold { subtype, count } => match subtype {
                    GoldGoal::Have => Need::Gold(*count),
                    GoldGoal::Spent => Need::TradeSpent(*count),
                    GoldGoal::Earned => Need::TradeEarned(*count),
                },
                TrialNeed::StockGroup { items, count, label, .. } => Need::StockGroup {
                    items: items.clone(),
                    count: *count, label: label.clone(),
                },
                TrialNeed::GiveMaterial { count, .. } => Need::PreparedFood(*count),
                TrialNeed::HaveItemQuality { count, .. } => Need::FineItems(*count),
                TrialNeed::GiveItem { uri, count, .. } => {
                    let id = self.resources.find(uri).expect_text("sim.campaigns_town.municipal_test_items_were_checked");
                    Need::CraftedItem { key: uri.clone(), label: self.resources.get(id).display_name.clone(), count: *count }
                }
                TrialNeed::JobLevel { uri, level } => {
                    let Some(job) = JobId::by_alias(&self.resources, uri) else {
                        log::error!("{}", lang::trf("sim.campaigns_town.city_testing_reference_occupations_supported", &[format_args!("{}", trial.scene), format_args!("{uri}")]));
                        return None;
                    };
                    Need::JobLevel(job, *level)
                }
                TrialNeed::NetWorth { value } => Need::NetWorth(*value),
                TrialNeed::PlacedItem { uri } => {
                    let Some(id) = self.resources.find(uri) else {
                        log::error!("{}", lang::trf("sim.campaigns_town.city_testing_missing_memorials", &[format_args!("{}", trial.scene), format_args!("{uri}")]));
                        return None;
                    };
                    Need::Monument { uri: uri.clone(), name: self.resources.get(id).display_name.clone() }
                }
            };
            requirements.push(QuestRequirement { kind, keep_items: true });
        }
        Some(requirements)
    }
}
