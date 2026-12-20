use std::collections::{BTreeMap, BTreeSet};
use serde::{Deserialize, Serialize};
use crate::GameWorld;

//每次指令只改变一项，避免替换同一帧中已确认的其他偏好。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum MarketChoice {
    Category { id: String, priority: MarketPriority },
    Exclusive { id: String, enabled: bool },
    Notice(MarketNotice),
    History(bool),
}

//每座城镇只保存偏离常规的分类。
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum MarketPriority {
    Block,
    #[default]
    Normal,
    Encourage,
}

//关闭弹出通知后仍可点选商人、摊位或集市列表。
#[derive(Debug, Clone, Copy, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum MarketNotice {
    #[default]
    All,
    Exclusive,
    None,
}

//记录按类别的取舍、停用的专属商队和本城的通知及档案选项。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MarketPreferences {
    categories: BTreeMap<String, MarketPriority>,
    disabled: BTreeSet<String>,
    pub notice: MarketNotice,
    pub history: bool,
}

impl MarketPreferences {
    //未指定的类别正常参与抽选。
    pub fn priority(&self, id: &str) -> MarketPriority {
        self.categories.get(id).copied().unwrap_or_default()
    }

    //专属商人不占用禁用名额。
    pub fn enabled(&self, id: &str) -> bool { !self.disabled.contains(id) }

    //按禁用、鼓励的顺序返回已用数量。
    pub fn used(&self) -> [u8; 2] {
        let mut counts = [0; 2];
        for &p in self.categories.values() { counts[usize::from(p == MarketPriority::Encourage)] += 1; }
        counts
    }
}

impl GameWorld {
    //查看指定玩家的商队偏好。
    pub fn market_preferences(&self, owner: u8) -> &MarketPreferences {
        &self.town(owner).caravans.preferences
    }

    //城镇升阶后立即开放对应配额。
    pub fn market_limits(&self, owner: u8) -> [u8; 2] {
        let Some(market) = self.resources.encounters.market.as_ref() else { return [0; 2] };
        market.preference_limits[usize::from(self.city_tier(owner).clamp(1, 3) - 1)]
    }

    //权威端按发送者和定义检查指令。改动只影响下次开市。
    pub(crate) fn apply_market_preference(&mut self, owner: u8, choice: MarketChoice) {
        let Some(market) = self.resources.encounters.market.as_ref() else { return };
        if !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed) { return; }
        match choice {
            MarketChoice::Category { id, priority } => {
                let prefs = self.market_preferences(owner);
                if !market.categories.iter().any(|c| c.id == id && c.min_tier <= self.city_tier(owner))
                    || prefs.priority(&id) == priority { return; }
                let index = usize::from(priority == MarketPriority::Encourage);
                if priority != MarketPriority::Normal && prefs.used()[index] >= self.market_limits(owner)[index] { return; }
                let categories = &mut self.town_mut(owner).caravans.preferences.categories;
                if priority == MarketPriority::Normal { categories.remove(&id); }
                else { categories.insert(id, priority); }
            }
            MarketChoice::Exclusive { id, enabled } => {
                if !market.merchants.get(&id).is_some_and(|m| m.category.is_none()) { return; }
                let disabled = &mut self.town_mut(owner).caravans.preferences.disabled;
                if enabled { disabled.remove(&id); } else { disabled.insert(id); }
            }
            MarketChoice::Notice(n) => self.town_mut(owner).caravans.preferences.notice = n,
            MarketChoice::History(enabled) => {
                if market.history.is_none() { return; }
                let caravans = &mut self.town_mut(owner).caravans;
                caravans.preferences.history = enabled;
                if !enabled { caravans.history.forget(); }
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
