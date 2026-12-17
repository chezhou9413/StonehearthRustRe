use sh_assets::vanilla::town_trials::{GoldGoal, Population, TownTrial, TownTrials, TrialNeed};

use crate::quests::{QuestRequirement, QuestRequirementKind as Need};
use crate::{GameWorld, JobId};

impl GameWorld {
    //选项、邀请和任务按当前玩家所属的王国查询。
    pub fn town_trials(&self, owner: u8) -> &TownTrials {
        let kingdom = self.player_kingdom(owner) as usize;
        &self.resources.vanilla.as_ref().expect("城镇升级需要战役目录").town_trials[kingdom]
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
                TrialNeed::GiveMaterial { count, .. } => Need::PreparedFood(*count),
                TrialNeed::HaveItemQuality { count, .. } => Need::FineItems(*count),
                TrialNeed::GiveItem { uri, count, .. } => {
                    let id = self.resources.find(uri).expect("城镇试炼物品已在加载时校验");
                    Need::CraftedItem { key: uri.clone(), label: self.resources.get(id).display_name.clone(), count: *count }
                }
                TrialNeed::JobLevel { uri, level } => {
                    let Some(job) = JobId::by_alias(&self.resources, uri) else {
                        log::error!("城镇试炼 {} 引用了模拟端不支持的职业 {uri}", trial.scene);
                        return None;
                    };
                    Need::JobLevel(job, *level)
                }
                TrialNeed::NetWorth { value } => Need::NetWorth(*value),
                TrialNeed::PlacedItem { uri } => {
                    let Some(id) = self.resources.find(uri) else {
                        log::error!("城镇试炼 {} 缺少纪念碑 {uri}", trial.scene);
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
