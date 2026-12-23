use sh_assets::i18n as lang;
use serde::{Deserialize, Serialize};
use sh_assets::settlement_events::{Battle, Campaign};
use sh_assets::vanilla::orc_war::{Role, Tier};

use crate::campaigns_orcs::orc_kind;
use crate::campaigns_tribute::scouts::prop;
use crate::embark::GameModeKind;
use crate::{BulletinKind, CampKind, GameWorld};

//首领战只跟踪指定实体，遭遇战则要求清除该波所有敌人。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Fight {
    center: [f32; 3],
    camp: Option<u32>,
    boss: Option<u32>,
    leader_model: Option<String>,
    first_raid: Option<bool>,
    wave: u32,
    raids: Vec<u32>,
    next_raid: Option<u64>,
    deadlines: Vec<(u32, u64)>,
}

impl super::GmGraphRunner {
    //独立剧情使用兽人营地时，宝箱由该场战斗的结束条件解锁。
    pub(crate) fn guarding_camp(&self, id: u32) -> bool {
        self.fights.values().any(|f| f.camp == Some(id))
    }

    //只在本城有首领战时查找角色模型。
    pub(crate) fn leader_model(&self, id: u32) -> Option<&str> {
        if let Some(model) = self.wave_members.get(&id).and_then(|v| v.model.as_deref()) { return Some(model); }
        self.fights.values().find(|f| f.boss == Some(id))?.leader_model.as_deref()
    }
}

impl GameWorld {
    //分支汇合只需一个入口成功。等待从首次满足条件开始，读档时沿用原定日期。
    pub(super) fn campaign_ready(&mut self, owner: u8, id: &str, c: &Campaign, now: u64) -> bool {
        let town = self.town(owner);
        if self.kingdom_id(owner) != Some(c.kingdom.as_str())
            || c.peaceful.is_some_and(|p| p != (self.game_mode == GameModeKind::Peaceful))
            || c.first_raid.as_ref().is_some_and(|(key, won)| town.story.gm.fights.get(key).and_then(|f| f.first_raid) != Some(*won))
            || c.shrine.is_some_and(|p| town.town_progression.tier3_shrine != Some(p))
            || (!c.any_after.is_empty() && !c.any_after.iter().any(|key| town.story.gm.finished(key))) {
            return false;
        }
        if let Some(&due) = town.story.gm.waits.get(id) {
            if now < due { return false; }
        } else {
            if c.placed.as_ref().is_some_and(|uri| self.trial_monument(owner, uri).is_none())
                || (!c.jobs.is_empty() && !(c.peaceful_bypasses_jobs && self.game_mode == GameModeKind::Peaceful)
                    && !self.citizens.iter().any(|worker| worker.owner == owner
                    && c.jobs.get(worker.job.alias(&self.resources)).is_some_and(|&min| worker.job_level >= min)))
                || c.delivery.as_ref().is_some_and(|(key, success)| {
                    self.campaigns.active_quests.iter().any(|q| q.owner == owner && &q.tag == key)
                        || self.delivery_completed(owner, key) != *success
                }) {
                return false;
            }
            if let Some(range) = c.delay {
                let due = now + u64::from(self.loot_count(range));
                self.town_mut(owner).story.gm.waits.insert(id.to_owned(), due);
                if now < due { return false; }
            }
        }
        c.hour.is_none_or(|h| self.calendar.hour as u8 == h)
            && c.unless_placed.as_ref().is_none_or(|uri| self.trial_monument(owner, uri).is_none())
            && c.active_delivery.as_ref().is_none_or(|key| self.campaigns.active_quests.iter().any(|q| q.owner == owner && &q.tag == key))
    }

    //复用营地和出兵系统，按模组提供的队列替换兵种和调校。
    pub(super) fn start_story_battle(&mut self, owner: u8, id: &str, b: &Battle, now: u64) -> bool {
        let data = self.resources.vanilla.clone().unwrap();
        let rules = &data.orc_war;
        let mut offsets = vec![[0, 0]];
        let mut radius = 5;
        if let Some(tier) = b.camp {
            let spec = &rules.camps[&tier];
            offsets.extend(spec.props.iter().map(|p| p.offset));
            offsets.extend(spec.stores.iter().map(|s| s.offset));
            radius = spec.radius;
        }
        let site = if b.cycle.is_some() {
            self.town(owner).story.gm.outpost.as_ref().map(|c| c.center)
        } else { self.campaign_camp_site(owner, b.distance, radius, &offsets) };
        let Some(center) = site else {
            self.town_mut(owner).story.gm.waits.insert(id.to_owned(), now + 60);
            return false;
        };
        let start = self.hostiles.len();
        let camp = if let Some(tier) = b.camp {
            let spec = &rules.camps[&tier];
            let guards = b.guards.iter().map(|&role| (orc_kind(role), None)).collect();
            let camp = self.place_enemy_camp(owner, CampKind::Khan(tier), &b.title, center, guards);
            self.enemy_camps.last_mut().unwrap().props = spec.props.iter().map(prop).collect();
            self.tune_story_squad(owner, start, tier, &b.guards);
            self.scout_camp(camp);
            Some(camp)
        } else {
            let roles = if b.guards.is_empty() { &b.attackers } else { &b.guards };
            self.send_story_squad(owner, center, roles, None);
            if b.cycle.is_some() {
                self.defend_outpost(owner, start);
            } else if !b.guards.is_empty() {
                for h in self.hostiles.iter_mut().skip(start) {
                    h.raiding = false;
                    h.guard = Some(crate::combat::Guard { leash: 43.0, leave: None });
                }
            }
            None
        };
        let mut fight = Fight {
            center, camp, wave: self.wave_counter, raids: Vec::new(),
            leader_model: b.leader_model.clone(), first_raid: None,
            boss: (!b.guards.is_empty()).then(|| self.hostiles[start].id),
            next_raid: (!b.guards.is_empty() && !b.attackers.is_empty()).then(||
                now + u64::from(b.cycle.as_ref().map_or(b.attack_delay, |c| self.loot_count(c.interval)))),
            deadlines: Vec::new(),
        };
        self.hostiles[start].custom_name = b.leader.clone();
        self.push_bulletin_for(owner, BulletinKind::Alert, b.title.clone(), b.description.clone(), None, Vec::new());
        self.bulletins[0].focus_pos = Some(center);
        self.advance_story_raid(owner, &mut fight, b, now);
        self.town_mut(owner).story.gm.fights.insert(id.to_owned(), fight);
        true
    }

    //保留寻路选出的落点和波次，只调整战斗参数及装束。
    fn tune_story_squad(&mut self, owner: u8, start: usize, tier: Tier, roles: &[Role]) {
        let data = self.resources.vanilla.clone().unwrap();
        let members = self.hostiles.iter().skip(start).zip(roles).map(|(h, &role)| (role, h.pos)).collect();
        self.place_khan_units(owner, tier, self.wave_counter, members, &data.orc_war);
    }

    //出击队列从本节点的营地前往对应玩家的城镇。
    fn send_story_squad(&mut self, owner: u8, center: [f32; 3], roles: &[Role], tier: Option<Tier>) -> u32 {
        let start = self.hostiles.len();
        let squad: Vec<_> = roles.iter().copied().map(orc_kind).collect();
        let wave = self.spawn_town_squad(Some(owner), center, &squad, squad.len());
        if let Some(tier) = tier { self.tune_story_squad(owner, start, tier, roles); }
        wave
    }

    //一次出兵和周期袭击共用游戏时间，停战时仅撤回这一支队伍。
    fn advance_story_raid(&mut self, owner: u8, f: &mut Fight, b: &Battle, now: u64) {
        f.deadlines.retain(|&(wave, at)| {
            if at > now { return true; }
            let mut waiting = false;
            for i in (0..self.hostiles.len()).rev() {
                if self.hostiles[i].wave_id != wave { continue; }
                if self.awaiting_departure(i, owner) { waiting = true; continue; }
                let h = self.hostiles.swap_remove(i);
                self.enemy_memory.remove(&h.id);
                self.towns[owner as usize].story.gm.wave_members.remove(&h.id);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
            waiting
        });
        if !f.next_raid.is_some_and(|due| due <= now) { return; }
        let Some(cycle) = &b.cycle else {
            f.raids.push(self.send_story_squad(owner, f.center, &b.attackers, b.camp));
            f.next_raid = None;
            return;
        };
        f.next_raid = Some(now + u64::from(self.loot_count(cycle.interval)));
        if self.immigration_capacity(owner).0 < usize::from(cycle.min_population) { return; }
        let soldiers = self.citizens.iter().filter(|c| c.owner == owner && c.job.is_combat()).count();
        let count = (f.raids.len() + 1).min(soldiers.max(1)).min(usize::from(cycle.cap));
        let start = self.hostiles.len();
        let roles = vec![b.attackers[0]; count];
        let wave = self.send_story_squad(owner, f.center, &roles, None);
        f.raids.push(wave);
        for h in self.hostiles.iter_mut().skip(start) {
            let look = super::outpost::actor_stats(&cycle.soldier, h);
            self.towns[owner as usize].story.gm.wave_members.insert(h.id, look);
        }
        f.deadlines.push((wave, now + u64::from(self.loot_count(cycle.timeout))));
        self.push_bulletin_for(owner, BulletinKind::Alert, lang::message("sim.gm.incoming", &[format_args!("{}", cycle.soldier.name)]),
            lang::message("sim.gm.yes_troops_headed_camp_town", &[format_args!("{count}")]), None, Vec::new());
        self.bulletins[0].focus_pos = Some(f.center);
    }

    //战斗结算后撤销堆场并解锁宝箱，下一节点可以在同一轮接续。
    pub(super) fn step_story_battle(&mut self, owner: u8, id: &str, b: &Battle, now: u64) {
        let f = &self.town(owner).story.gm.fights[id];
        let alive = self.hostiles.iter().any(|h| h.hp > 0.0 && f.boss.map_or(h.wave_id == f.wave, |boss| h.id == boss));
        //首支出击队的死亡和超时独立于下一次出兵。
        let expired = f.deadlines.iter().any(|&(_, at)| now >= at);
        let due = expired || f.next_raid.is_some_and(|deadline| now >= deadline);
        let first = if alive && f.first_raid.is_none() && b.cycle.is_some() && let Some(&wave) = f.raids.first() {
            let won = !self.hostiles.iter().any(|h| h.wave_id == wave && h.hp > 0.0);
            (won || f.deadlines.iter().any(|&(id, at)| id == wave && now >= at)).then_some(won)
        } else { None };
        if alive && !due && first.is_none() { return; }
        let (key, mut fight) = self.town_mut(owner).story.gm.fights.remove_entry(id).unwrap();
        if alive {
            if first.is_some() { fight.first_raid = first; }
            self.advance_story_raid(owner, &mut fight, b, now);
            self.town_mut(owner).story.gm.fights.insert(key, fight);
        } else if let Some(camp) = fight.camp {
            self.release_raid_stores(camp);
            self.reveal_camp_treasure(camp);
        } else if fight.boss.is_some() {
            if b.cycle.is_some() && let Some(camp) = &mut self.town_mut(owner).story.gm.outpost {
                camp.friendly = true;
            }
            self.hostiles.retain(|h| h.wave_id != fight.wave && !fight.raids.contains(&h.wave_id));
        }
    }
}
