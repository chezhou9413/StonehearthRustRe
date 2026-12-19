use std::collections::HashMap;

use crate::ecology::BulletinKind;
use crate::embark::GameModeKind;
use crate::world::GameWorld;
use serde::{Deserialize, Serialize};
use sh_assets::settlement_events::EventAction;

//保存节点最近执行日和玩家已经作出的选择，读档后从同一个分支继续。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GmGraphRunner {
    last_fired: HashMap<String, u32>,
    pending: HashMap<u32, String>,
    choices: HashMap<String, u8>,
    pub(crate) deliveries: std::collections::BTreeSet<String>,
    #[serde(skip)]
    checked: Option<(u32, u8)>,
}

impl GmGraphRunner {
    //一天内按游戏小时检查条件，玩家选择后可立即推进依赖的节点。
    pub(crate) fn step(world: &mut GameWorld) {
        if world.resources.settlement_events.is_empty() { return; }
        let stamp = (world.calendar.total_day(), world.calendar.hour.floor() as u8);
        for i in 0..world.players.len() {
            let p = &world.players[i];
            let owner = p.player_id;
            if !p.is_camp_placed || !p.online || world.town(owner).story.gm.checked == Some(stamp) { continue; }
            world.town_mut(owner).story.gm.checked = Some(stamp);
            Self::step_town(world, owner, stamp.0);
        }
    }

    //剧情按扎营后的天数和本城人口、财富及前置选择判定，日报仍按世界日历发放。
    fn step_town(world: &mut GameWorld, owner: u8, today: u32) {
        let resources = world.resources.clone();
        let day = today - world.town(owner).story.settled_day;
        let mut population = None;
        for node in &resources.settlement_events {
            let town = world.town(owner);
            let gm = &town.story.gm;
            if node.min_day > day
                || node.min_tier > world.city_tier(owner)
                || (node.min_population > 0 && node.min_population > *population.get_or_insert_with(|| world.immigration_capacity(owner).0))
                || (node.requires_conflict && world.game_mode == GameModeKind::Peaceful)
                || !node
                    .after
                    .iter()
                    .all(|id| gm.last_fired.contains_key(id) && !gm.pending.values().any(|p| p == id))
                || node
                    .choice
                    .as_ref()
                    .is_some_and(|(parent, which)| gm.choices.get(parent) != Some(which))
            {
                continue;
            }
            if let Some(interval) = node.repeat_days {
                if town.last_daily_report_day != today
                    || !day.is_multiple_of(interval.get())
                    || gm.last_fired.get(&node.id) == Some(&day)
                    || gm.pending.values().any(|p| p == &node.id)
                {
                    continue;
                }
            } else if gm.last_fired.contains_key(&node.id) {
                continue;
            }
            if node.min_worth != 0
                && town.scores.net_worth() < node.min_worth
            {
                continue;
            }
            let new_offer = node.after.is_empty() && node.choice.is_none()
                && !matches!(node.action, EventAction::Trader);
            if new_offer && !world.can_offer_story(owner) { continue; }
            match &node.action {
                EventAction::Merchant { merchant } => {
                    if world.invite_merchant(owner, merchant, 0).is_none() { continue; }
                }
                EventAction::Delivery { quest } => {
                    if world.start_mod_delivery(owner, quest).is_none() { continue; }
                }
                EventAction::Trader => {
                    //显式触发商店的事件使用手动选货表，常规商旅由各城自己计时。
                    if world.player_kingdom(owner) != crate::embark::KingdomKind::RayyasChildren {
                        world.spawn_trader_visit(owner, true);
                    }
                }
                EventAction::Encounter => world.trigger_gm_encounter(owner),
                EventAction::Native { handler } => world.mod_state.stories.push((owner, handler.clone())),
                EventAction::Bulletin {
                    title,
                    message,
                    choices,
                } => {
                    let id = world.push_bulletin_for(owner,
                        BulletinKind::Quest,
                        title.clone(),
                        message.clone(),
                        None,
                        choices.clone(),
                    );
                    if !choices.is_empty() {
                        let gm = &mut world.town_mut(owner).story.gm;
                        gm.choices.remove(&node.id);
                        gm.pending.insert(id, node.id.clone());
                    }
                }
            }
            if new_offer { world.town_mut(owner).story.last_story_offer_day = today; }
            world.town_mut(owner).story.gm.last_fired.insert(node.id.clone(), day);
        }
    }

    //先记录所选分支，再求值后继节点。同一公告只能结算一次。
    pub(crate) fn choose(&mut self, bulletin: u32, index: u8) -> bool {
        let Some(node) = self.pending.remove(&bulletin) else {
            return false;
        };
        self.choices.insert(node, index);
        self.checked = None;
        true
    }
}

impl GameWorld {
    //仅开放执行城镇的已知剧情节点。返回负一表示尚未触发或选择。
    pub fn story_field(&self, owner: u8, key: &str, choice: bool) -> Option<i64> {
        if !self.resources.settlement_events.iter().any(|n| n.id == key) { return None; }
        let gm = &self.town(owner).story.gm;
        Some(if choice { gm.choices.get(key).map_or(-1, |&n| n.into()) }
            else { gm.last_fired.get(key).map_or(-1, |&n| n.into()) })
    }
}
