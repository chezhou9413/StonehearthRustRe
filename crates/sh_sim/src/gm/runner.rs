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
    #[serde(skip)]
    checked: Option<(u32, u8)>,
}

impl GmGraphRunner {
    //一天内按游戏小时检查条件，玩家选择后可立即推进依赖的节点。
    pub(crate) fn step(world: &mut GameWorld) {
        let day = world.calendar.total_day();
        let stamp = (day, world.calendar.hour.floor() as u8);
        if world.gm.checked == Some(stamp) {
            return;
        }
        world.gm.checked = Some(stamp);
        let resources = world.resources.clone();
        let mut worth = None;
        for node in &resources.settlement_events {
            if node.min_day > day
                || node.min_tier > world.town_progression.tier
                || node.min_population > world.citizens.len()
                || (node.requires_conflict && world.game_mode == GameModeKind::Peaceful)
                || !node
                    .after
                    .iter()
                    .all(|id| world.gm.last_fired.contains_key(id) && !world.gm.pending.values().any(|p| p == id))
                || node
                    .choice
                    .as_ref()
                    .is_some_and(|(parent, which)| world.gm.choices.get(parent) != Some(which))
            {
                continue;
            }
            if let Some(interval) = node.repeat_days {
                if world.town(0).last_daily_report_day != day
                    || !day.is_multiple_of(interval.get())
                    || world.gm.last_fired.get(&node.id) == Some(&day)
                    || world.gm.pending.values().any(|p| p == &node.id)
                {
                    continue;
                }
            } else if world.gm.last_fired.contains_key(&node.id) {
                continue;
            }
            if node.min_worth != 0
                && *worth.get_or_insert_with(|| crate::survival::compute_town_net_worth(world)) < node.min_worth
            {
                continue;
            }
            let new_offer = node.after.is_empty() && node.choice.is_none()
                && !matches!(node.action, EventAction::Trader);
            if new_offer && !world.can_offer_story() { continue; }
            if new_offer { world.campaigns.last_story_offer_day = day; }
            match &node.action {
                EventAction::Trader => {
                    //显式触发商店的事件使用手动选货表，常规商旅由各城自己计时。
                    let owners: Vec<_> = world.players.iter().filter(|p| p.is_camp_placed
                        && world.player_kingdom(p.player_id) != crate::embark::KingdomKind::RayyasChildren)
                        .map(|p| p.player_id).collect();
                    for owner in owners {
                        world.spawn_trader_visit(owner, true);
                    }
                }
                EventAction::Encounter => world.trigger_gm_encounter(),
                EventAction::Native { handler } => world.mod_state.stories.push(handler.clone()),
                EventAction::Bulletin {
                    title,
                    message,
                    choices,
                } => {
                    let id = world.push_bulletin(
                        BulletinKind::Quest,
                        title.clone(),
                        message.clone(),
                        None,
                        choices.clone(),
                    );
                    if !choices.is_empty() {
                        world.gm.choices.remove(&node.id);
                        world.gm.pending.insert(id, node.id.clone());
                    }
                }
            }
            world.gm.last_fired.insert(node.id.clone(), day);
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
