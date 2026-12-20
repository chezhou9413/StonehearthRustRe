use sh_assets::i18n as lang;
use std::collections::HashSet;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use super::{GameWorld, Meeting, Walker};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::{AnimState, CitizenRace};
use crate::firepit;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use crate::survival::{BubbleKind, ConversationCue, ConversationOutcome, TalkSubject};
use crate::world_gameplay::social::{available, social_period};

//暂住人沿用来客编号和本城的休闲派工，不进入人口、工作队列和装备分配。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Stay {
    key: String,
    group: String,
    pub(super) name: String,
    pub(super) notice: Option<u32>,
    until: Option<u64>,
    value: f32,
    maximum: u16,
    loss: f32,
    pulse: f32,
    check: f32,
    approaching: Option<u32>,
    seat: Option<(u32, IVec3)>,
    pub(super) action: Option<AnimState>,
}

impl Stay {
    //委托人按原定交货时限离城，剧情人物等到告别节点。
    pub(super) fn new(world: &mut GameWorld, actor: &Walker, key: &str, group: &str, hours: Option<u16>, name: String) -> Box<Self> {
        let social = world.resources.encounters.visitors[&actor.model].stay.unwrap();
        let period = social_period(world.world_seed, actor.id, world.resources.social_rules().loss_seconds);
        let now = u64::from(world.calendar.total_day()) * 24 + world.calendar.hour as u64;
        Box::new(Self {
            key: key.into(), group: group.into(), name, notice: None, until: hours.map(|h| now + u64::from(h)),
            value: world.loot_count(social.initial.map(u32::from)) as f32, maximum: social.initial[1],
            loss: f32::from(social.loss_millis) * 0.001, pulse: period * SIM_SECONDS_PER_HOUR,
            check: 0.0, approaching: None, seat: None, action: None,
        })
    }

    //玩家可以看见当前休闲活动，已读完的会面不再显示应答按钮。
    pub(super) fn activity(&self, moving: bool) -> &'static str {
        if self.approaching.is_some() { lang::tr("sim.campaigns_visitors.i_m_visiting_resident") }
        else if moving { lang::tr("sim.campaigns_visitors.we_re_walking_city") }
        else if self.action == Some(AnimState::TalkListen) { lang::tr("sim.campaigns_visitors.i_m_talking") }
        else if self.seat.is_some() { lang::tr("sim.campaigns_visitors.s_encircle") }
        else { lang::tr("sim.campaigns_visitors.he_s_visiting_city") }
    }

    //只在动作结束后选择可达的同伴或火塘，路上不重复搜路。
    pub(super) fn advance(&mut self, world: &mut GameWorld, owner: u8, actor: &mut Walker, dt: f32) {
        self.pulse -= dt;
        if self.pulse <= 0.0 {
            self.value = (self.value - self.loss).max(0.0);
            self.pulse += social_period(world.world_seed, actor.id, world.resources.social_rules().loss_seconds) * SIM_SECONDS_PER_HOUR;
        }
        if world.town(owner).town_alert {
            self.seat = None;
            self.action = None;
            self.approaching = None;
            actor.path.clear();
            return;
        }
        if !actor.path.is_empty() { return; }
        self.check -= dt;
        if self.check > 0.0 { return; }
        let social = *world.resources.social_rules();
        self.check = social.retry_hours * SIM_SECONDS_PER_HOUR;
        let pos = Vec3::from_array(actor.pos);
        let start = pos.floor().as_ivec3();
        let previous = self.action.take();
        if previous != Some(AnimState::SitDown) && self.value < social.talk && self.meet(world, owner, actor, pos) {
            self.seat = None;
            return;
        }
        if let Some((pit, seat)) = self.seat {
            if start == seat && firepit::fire_at(world, owner, pit, seat) == Some(actor.facing) {
                let rules = &world.resources.vanilla.as_ref().unwrap().firepit;
                let [idle, warm, sit] = rules.weights;
                let (breathing, warming, sitting_down, sitting) =
                    (rules.breathing, rules.warming, rules.sitting_down[0], rules.sitting[0]);
                let (action, duration) = if matches!(previous, Some(AnimState::SitDown | AnimState::SitGround)) {
                    (AnimState::SitGround, sitting)
                } else {
                    let roll = world.next_rand_u32() % (idle + warm + sit);
                    if roll < idle { (AnimState::Idle, breathing) }
                    else if roll < idle + warm { (AnimState::WarmHands, warming) }
                    else { (AnimState::SitDown, sitting_down) }
                };
                self.action = Some(action);
                self.check = duration;
                actor.time = 0.0;
                return;
            }
            self.seat = None;
        }
        let mut occupied: HashSet<_> = world.guest_seats().collect();
        for c in &world.citizens {
            occupied.insert(c.cell_pos());
            if let Some(&goal) = c.path.back() { occupied.insert(goal); }
        }
        let mut seats = firepit::seats(world, &occupied);
        if let Some((pit, goal)) = firepit::choose_for(world, owner, start, &mut seats) {
            let facing = firepit::fire_at(world, owner, pit, goal).unwrap();
            actor.walk_to(world, goal, facing);
            if goal == start || !actor.path.is_empty() {
                self.seat = Some((pit, goal));
                self.check = 0.0;
            }
        } else {
            let cells = world.landing_cells(owner, [4, 8]);
            let i = world.next_rand_u32() as usize % cells.len();
            let goal = cells[i];
            if !occupied.contains(&goal) { actor.walk_to(world, goal, world.player_camp(owner)); }
        }
    }

    //先走近再确认居民仍有空闲，不锁定居民，也不抢占对方的任务。
    fn meet(&mut self, world: &mut GameWorld, owner: u8, actor: &mut Walker, pos: Vec3) -> bool {
        let target = self.approaching.take();
        let rules = *world.resources.social_rules();
        let start = pos.floor().as_ivec3();
        let friend = world.citizens.iter().enumerate().filter(|(_, c)| {
            c.owner == owner && target.is_none_or(|id| id == c.id) && c.path.is_empty() && c.conversation.is_none()
                && c.bubble.is_none() && available(world, c) && c.pos.distance_squared(pos) <= rules.friend_distance.powi(2)
                && world.topology.are_connected(start, c.cell_pos())
        }).min_by(|(_, a), (_, b)| a.pos.distance_squared(pos).total_cmp(&b.pos.distance_squared(pos)));
        let Some((i, citizen)) = friend else { return false };
        let delta = citizen.pos - pos;
        if delta.length_squared() > rules.move_together.powi(2)
            || !world.terrain.has_line_of_sight(pos + Vec3::Y, citizen.pos + Vec3::Y) {
            if target.is_some() { return false; }
            let goals = adjacent_preferred_cells(&world.terrain, citizen.cell_pos());
            let Some(path) = find_path_to_any(&world.terrain, start, &goals) else { return false };
            let Some(&goal) = path.last() else { return false };
            actor.goal = goal;
            actor.facing = citizen.pos;
            actor.path = path.into();
            self.approaching = Some(citizen.id);
            self.check = 0.0;
            return true;
        }
        let subject = TalkSubject::Town;
        let opinion = world.subject_opinion(i, subject, None);
        let c = &mut world.citizens[i];
        c.preferences.remember(subject, opinion, world.sim_time);
        c.yaw = (-delta.x).atan2(-delta.z);
        c.bubble = Some((BubbleKind::Conversation(ConversationCue::Reaction(subject, opinion)), self.check));
        c.set_anim(AnimState::TalkConsider, true);
        let same = c.race == CitizenRace::Human;
        world.finish_talk(i, &self.name, same, false, false, ConversationOutcome::Indifferent);
        self.value = world.social_refill(self.value, self.maximum);
        self.action = Some(AnimState::TalkListen);
        actor.yaw = delta.x.atan2(delta.z);
        actor.time = 0.0;
        true
    }
}

impl GameWorld {
    //预约由来客自己持有，离场或中断即释放，无须把外来者写入家具的居民占用栏。
    pub(crate) fn guest_seats(&self) -> impl Iterator<Item = IVec3> + '_ {
        self.visits().flat_map(|v| &v.walkers).filter_map(|a| a.stay.as_ref()?.seat.map(|(_, cell)| cell))
    }

    //同一座城的委托即便提前交货，来客离城前仍占用该组名额。
    pub(crate) fn has_guest_group(&self, owner: u8, group: &str) -> bool {
        self.town(owner).story.visits.walkers.iter().any(|a| a.stay.as_ref().is_some_and(|s| s.group == group))
    }

    //剧情行家和委托人共用城外入场与营旗接待点。
    pub(crate) fn welcome_guest(&mut self, owner: u8, key: &str, group: &str, model: &str) {
        let goal = self.landing_cells(owner, [4, 8])[0];
        let start = self.guest_origin(owner, self.resources.encounters.visitors[model].stay.unwrap().spawn_range, goal);
        let mut actor = Walker::new(self, model, Meeting::Visiting, start);
        actor.stay = Some(Stay::new(self, &actor, key, group, None, String::new()));
        actor.lead = true;
        actor.walk_to(self, goal, self.player_camp(owner));
        self.town_mut(owner).story.visits.walkers.push(actor);
    }

    //连续对白始终指向同一个人。只在换页时更新公告编号。
    pub(crate) fn bind_guest_notice(&mut self, owner: u8, key: &str, id: u32) {
        let name = self.bulletins[0].speaker_name.clone().unwrap_or_default();
        let Some(actor) = self.town_mut(owner).story.visits.walkers.iter_mut()
            .find(|a| a.stay.as_ref().is_some_and(|s| s.key == key)) else { return };
        let stay = actor.stay.as_mut().unwrap();
        stay.name = name;
        stay.notice = Some(id);
        let pos = actor.pos;
        self.bulletins[0].focus_pos = Some(pos);
    }

    //按剧情告别或委托时限解除临时归属，出城路径与时限沿用访客定义。
    pub(crate) fn finish_guest_stays(&mut self, owner: u8, key: Option<&str>) {
        let now = u64::from(self.calendar.total_day()) * 24 + self.calendar.hour as u64;
        let mut actors = std::mem::take(&mut self.town_mut(owner).story.visits.walkers);
        for actor in &mut actors {
            let Some(stay) = &actor.stay else { continue };
            if key.map_or_else(|| stay.until.is_some_and(|due| now >= due), |k| k == stay.key) {
                actor.leave(self);
            }
        }
        self.town_mut(owner).story.visits.walkers = actors;
    }
}
