use std::collections::{BTreeMap, HashMap};

use crate::ecology::BulletinKind;
use crate::embark::GameModeKind;
use crate::world::GameWorld;
use serde::{Deserialize, Serialize};
use sh_assets::settlement_events::EventAction;
use sh_assets::i18n::resolve_text;

//保存节点最近执行日和玩家已经作出的选择，读档后从同一个分支继续。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GmGraphRunner {
    pub(crate) settled_minute: u16,
    last_fired: HashMap<String, u32>,
    pending: HashMap<u32, String>,
    choices: HashMap<String, u8>,
    pub(crate) deliveries: std::collections::BTreeSet<String>,
    pub(crate) arrivals: std::collections::BTreeMap<String, u64>,
    pub(crate) welcomed: std::collections::BTreeSet<String>,
    pub defences: std::collections::BTreeMap<String, Defence>,
    pub(crate) showers: Vec<crate::quests::Shower>,
    pub(crate) festivals: BTreeMap<String, crate::quests::festival::Progress>,
    pub(crate) alterations: BTreeMap<u32, u16>,
    pub(crate) instrument: Option<(u32, u16, u64)>,
    //每组援军记录撤离时刻和随队居民编号，存读档不重置召唤。
    pub(crate) allies: [Option<(u64, Vec<u32>)>; 2],
    pub(crate) appearance_pending: bool,
    pub(crate) foundlings: BTreeMap<u32, u8>,
    pub(crate) helpers: BTreeMap<String, u64>,
    pub(crate) nests: BTreeMap<u32, super::nursery::Nest>,
    pub(crate) children: BTreeMap<u32, super::child::Child>,
    pub(crate) wave_members: BTreeMap<u32, super::outpost::Appearance>,
    pub(crate) outpost: Option<super::outpost::Outpost>,
    pub(crate) glory_offer: Option<(u32, usize)>,
    pub(super) waits: BTreeMap<String, u64>,
    pub(super) fights: BTreeMap<String, super::campaign::Fight>,
    pub(super) founders_checked: bool,
    pub(crate) night_lights: Vec<[f32; 3]>,
    #[serde(skip)]
    checked: Option<(u32, u16)>,
}

//记住每波敌人的实体编号，其他城镇或战役的战斗不影响结算。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Defence {
    pub peaceful: bool,
    pub start: u64,
    pub notice: u32,
    pub markers: Vec<[f32; 3]>,
    pub cleared: u8,
    pub due: u64,
    pub hostiles: Vec<u32>,
}

impl GmGraphRunner {
    //战斗或公告尚未处理时，不推进该节点的后继。
    pub(super) fn finished(&self, id: &str) -> bool {
        self.last_fired.contains_key(id) && !self.fights.contains_key(id) && !self.pending.values().any(|p| p == id)
    }

    //战役按游戏分钟计时，常规委托和日报仍然每小时检查一次。
    pub(crate) fn step(world: &mut GameWorld, reply: Option<(u8, u32, &str)>) {
        //即使没有额外的城镇事件，遗迹守卫、援军和开拓队仍有独立的计时。
        let stamp = (world.calendar.total_day(), (world.calendar.hour * 60.0) as u16);
        for i in 0..world.players.len() {
            let p = &world.players[i];
            let owner = p.player_id;
            if !p.is_camp_placed || !p.online || world.town(owner).story.gm.checked == Some(stamp) { continue; }
            let hourly = world.town(owner).story.gm.checked.is_none_or(|(d,m)| d != stamp.0 || m / 60 != stamp.1 / 60);
            world.town_mut(owner).story.gm.checked = Some(stamp);
            if !hourly { world.step_festivals(owner, false); }
            let gm = &world.town(owner).story.gm;
            if !hourly && gm.nests.is_empty() && gm.helpers.is_empty() && world.town_campaign(owner).is_none() { continue; }
            let previous = reply.and_then(|(sender, id, node)| (sender == owner).then_some((id, node)));
            Self::step_town(world, owner, stamp.0, u64::from(stamp.0) * 1440 + u64::from(stamp.1), hourly, previous);
            if hourly { world.step_mod_arrivals(owner); }
        }
    }

    //剧情按扎营后的天数和本城人口、财富及前置选择判定，日报仍按世界日历发放。
    fn step_town(world: &mut GameWorld, owner: u8, today: u32, now: u64, hourly: bool, previous: Option<(u32, &str)>) {
        let resources = world.resources.clone();
        if !world.town(owner).story.gm.founders_checked { world.check_founders(owner); }
        if hourly { world.step_landmark_guards(owner); }
        world.step_allies(owner, now);
        world.step_nursery(owner, now);
        let gm = &mut world.towns[owner as usize].story.gm;
        gm.wave_members.retain(|id, _| world.hostiles.iter().any(|h| h.id == *id));
        gm.foundlings.retain(|id, _| world.citizens.iter().any(|c| c.id == *id));
        gm.children.retain(|id, _| world.citizens.iter().any(|c| c.id == *id));
        let day = today - world.town(owner).story.settled_day;
        let mut population = None;
        for node in &resources.settlement_events {
            if !hourly && node.campaign.is_none() { continue; }
            if let EventAction::Battle { battle } = &node.action
                && world.town(owner).story.gm.fights.contains_key(&node.id) {
                world.step_story_battle(owner, &node.id, battle, now);
                continue;
            }
            let town = world.town(owner);
            let gm = &town.story.gm;
            if node.min_day > day
                || node.min_tier > world.city_tier(owner)
                || (node.min_population > 0 && node.min_population > *population.get_or_insert_with(|| world.immigration_capacity(owner).0))
                || (node.requires_conflict && world.game_mode == GameModeKind::Peaceful)
                || !node
                    .after
                    .iter()
                    .all(|id| gm.finished(id))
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
            if let Some(c) = &node.campaign && !world.campaign_ready(owner, &node.id, c, now) { continue; }
            let new_offer = node.campaign.is_none() && node.after.is_empty() && node.choice.is_none()
                && !matches!(node.action, EventAction::Trader);
            if new_offer && !world.can_offer_story(owner) { continue; }
            //只接续这次选择直接触发的下一页，定时来信和其他城镇的剧情仍各自通知。
            let continued = previous.and_then(|(id, parent)| {
                (node.after.iter().any(|s| s == parent) || node.choice.as_ref().is_some_and(|(s, _)| s == parent)
                    || node.campaign.as_ref().is_some_and(|c| c.any_after.iter().any(|s| s == parent))).then_some(id)
            });
            match &node.action {
                EventAction::TownChoice { tier } => {
                    if world.city_tier(owner) + 1 < *tier { continue; }
                    if world.city_tier(owner) < *tier { world.post_town_choice(owner, continued); }
                }
                EventAction::Outpost { camp, residents, landmark } => {
                    if !world.establish_outpost(owner, camp, residents, landmark.as_ref().and_then(|l| l.shape.as_deref())) {
                        world.town_mut(owner).story.gm.waits.insert(node.id.clone(), now + 60);
                        continue;
                    }
                }
                EventAction::OutpostHearth { model } => {
                    if let Some(camp) = &mut world.town_mut(owner).story.gm.outpost {
                        camp.pieces[0].0 = model.clone();
                    }
                }
                EventAction::DepartOutpost => world.town_mut(owner).story.gm.outpost = None,
                EventAction::Battle { battle } => {
                    if !world.start_story_battle(owner, &node.id, battle, now) { continue; }
                }
                EventAction::Settler { settler } => {
                    if !world.invite_story_settler(owner, settler) { continue; }
                }
                EventAction::Grant { recipes, items } => {
                    for (uri, &count) in items {
                        world.mod_supplies(owner, resources.find(uri).unwrap(), count.into());
                    }
                    world.unlock_recipes_for(owner, recipes.iter().cloned());
                }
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
                    portrait,
                    choices,
                } => {
                    let id = world.push_bulletin_for(owner,
                        BulletinKind::Quest,
                        resolve_text(title),
                        resolve_text(message),
                        None,
                        choices.iter().map(|text| resolve_text(text)).collect(),
                    );
                    world.bulletins[0].portrait_path = portrait.clone();
                    world.bulletins[0].continued_from = continued;
                    if !choices.is_empty() {
                        let gm = &mut world.town_mut(owner).story.gm;
                        gm.choices.remove(&node.id);
                        gm.pending.insert(id, node.id.clone());
                    }
                }
            }
            if new_offer { world.town_mut(owner).story.last_story_offer_day = today; }
            let gm = &mut world.town_mut(owner).story.gm;
            gm.waits.remove(&node.id);
            gm.last_fired.insert(node.id.clone(), day);
        }
    }

    //先记录所选分支，再求值后继节点。同一公告只能结算一次。
    pub(crate) fn choose(&mut self, bulletin: u32, index: u8) -> Option<String> {
        let node = self.pending.remove(&bulletin)?;
        self.choices.insert(node.clone(), index);
        self.checked = None;
        Some(node)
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
