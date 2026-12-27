use sh_assets::i18n as lang;
use std::collections::VecDeque;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::encounters::{Guest, Quest};
use crate::{BulletinKind, GameWorld, calendar::SIM_SECONDS_PER_HOUR, pathfinder::find_path,
    traveler::departure, world_gameplay::step_along_voxel_path};
use super::VisitorPose;
mod stay;
use stay::Stay;

//公告、商店、野营和送客使用同一实体，交接时不重置其位置。
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) enum Meeting {
    Quest(u32),
    Shop(u32),
    Offer(u32),
    Outpost(String),
    Visiting,
    Lingering(f32),
    Leaving(f32),
}

//沿途位置和未走完的路径参与存档和联机，离场后不占用居民岗位。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Walker {
    id: u32,
    outfit: Option<ShopOutfit>,
    pub(super) model: String,
    pub(super) meeting: Meeting,
    pos: [f32; 3],
    yaw: f32,
    facing: Vec3,
    //只有房主推进短暂的转身，存档与客机只需实际朝向。
    #[serde(skip)]
    shop_turn: f32,
    speed: f32,
    population: String,
    climate: crate::weather_events::NpcClimate,
    scale: f32,
    goal: IVec3,
    path: VecDeque<IVec3>,
    time: f32,
    lead: bool,
    refusal: Option<[u16; 2]>,
    stay: Option<Box<Stay>>,
}

//入城前确定脸型、衣物、鞋帽和背包。离场时仍保留这一身装束。
#[derive(Clone, Debug, Hash, Eq, PartialEq, Serialize, Deserialize)]
pub struct ShopOutfit {
    pub appearance: usize,
    pub layers: Vec<String>,
    pub(crate) cold: u8,
    pub(crate) heatstroke: bool,
}

impl ShopOutfit {
    //同一名商人的所有服装层使用同款身体，不能交叉抽到其他性别。
    fn dress(world: &mut GameWorld, gear: &[String], female: Option<bool>) -> Option<Self> {
        if gear.is_empty() { return None; }
        let resources = world.resources.clone();
        let market = resources.encounters.market.as_ref().unwrap();
        let choices = crate::APPEARANCE_PRESETS.iter().enumerate().filter(|(_, a)| female.is_none_or(|v| v == a.is_female));
        let index = world.next_rand_u32() as usize % choices.clone().count();
        let appearance = choices.into_iter().nth(index).unwrap().0;
        let sex = usize::from(crate::APPEARANCE_PRESETS[appearance].is_female);
        let mut outfit = Self { appearance, layers: Vec::new(), cold: 0, heatstroke: false };
        for key in gear {
            let garment = &market.apparel[key];
            outfit.cold = outfit.cold.max(garment.cold);
            outfit.heatstroke |= garment.heatstroke;
            for options in &garment.variants[sex] {
                let path = &options[world.next_rand_u32() as usize % options.len()];
                if !path.is_empty() { outfit.layers.push(path.clone()); }
            }
        }
        Some(outfit)
    }
}

//脚底落在方格中心，骨架和朝向与居民共用同一坐标系。
pub(super) fn foot(cell: IVec3) -> Vec3 { cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5) }

impl Walker {
    //生成时确定速度和比例，移动时直接使用已编译参数。
    pub(super) fn new(world: &mut GameWorld, model: &str, meeting: Meeting, start: IVec3) -> Self {
        let id = world.alloc_entity_id();
        let def = &world.resources.encounters.visitors[model];
        let pos = foot(start);
        Self { id, model: model.into(), meeting, pos: pos.to_array(), yaw: 0.0, facing: pos, shop_turn: 0.0, outfit: None,
            population: def.population.clone(), climate: Default::default(),
            speed: f32::from(def.speed) * crate::animal_work::SPEED_UNIT, scale: f32::from(def.scale_millis) * 0.001,
            goal: start, path: VecDeque::new(), time: 0.0, lead: false, refusal: None, stay: None }
    }

    //只更新可行路线。途中遇到施工改道时保留当前姿势和动作时钟。
    fn plan_route(&mut self, world: &GameWorld, start: IVec3) {
        self.path = find_path(&world.terrain, start, self.goal).unwrap_or_default().into();
    }

    //行走时看向下一格，抵达后再转向接待点。
    pub(super) fn walk_to(&mut self, world: &GameWorld, goal: IVec3, facing: Vec3) {
        self.goal = goal;
        self.facing = facing;
        self.time = 0.0;
        let start = Vec3::from_array(self.pos);
        self.plan_route(world, start.floor().as_ivec3());
        let look = self.path.front().copied().map_or(facing, foot) - start;
        self.yaw = look.x.atan2(look.z);
    }

    //送客只在剧情结束时规划一次，封闭地区到时离场。
    fn leave(&mut self, world: &mut GameWorld) {
        let body = &world.resources.encounters.visitors[&self.model];
        let minutes = if self.stay.take().is_some() { body.stay.unwrap().depart_minutes.get() } else { body.depart_minutes };
        let start = Vec3::from_array(self.pos).floor().as_ivec3();
        let (exit, route) = departure::route(world, start);
        self.goal = exit;
        self.path = route.into();
        self.time = 0.0;
        self.meeting = Meeting::Leaving(f32::from(minutes) * SIM_SECONDS_PER_HOUR / 60.0);
    }

    //招呼与待机动作分别计时，小角度变化不用转动整个身体。
    fn attend_shop(&mut self, world: &mut GameWorld, owner: u8, previous: f32, dt: f32) {
        const INTERVAL: f32 = 10.0;
        if let Meeting::Shop(id) = self.meeting
            && (previous / INTERVAL) as u32 != (self.time / INTERVAL) as u32
            && let Some(yaw) = world.merchant_facing(owner, id, Vec3::from_array(self.pos), self.facing) {
            let delta = crate::walk::yaw_delta(self.yaw, yaw);
            if delta.abs() >= 12.0_f32.to_radians() { self.shop_turn = delta; }
        }
        if self.shop_turn == 0.0 { return; }
        //每秒最多转九十度，接近目标时减速停稳。
        let limit = (self.shop_turn.abs() * 5.0).clamp(0.2, std::f32::consts::FRAC_PI_2) * dt;
        let step = self.shop_turn.clamp(-limit, limit);
        self.yaw += step;
        self.shop_turn -= step;
    }

    //步行、问候和逗留共用模拟时钟，暂停时保持原姿势。
    pub(super) fn pose(&self) -> (u32, VisitorPose<'_>) {
        let moving = !self.path.is_empty();
        (self.id, VisitorPose {
            qb: &self.model, position: self.pos, scale: self.scale, yaw: Some(self.yaw), outfit: self.outfit.as_ref(),
            moving, gesturing: !moving && self.time < 1.5 && !matches!(self.meeting, Meeting::Leaving(_)),
            action: self.stay.as_ref().filter(|_| !moving).and_then(|s| s.action),
            celebration: None, time: self.time,
        })
    }

    //人物行进时把定位目标跟随到本人；同组只由领队负责定位。
    fn focus(&self, world: &mut GameWorld) {
        if !self.lead { return; }
        let bulletin = match self.meeting {
            Meeting::Quest(id) => {
                let Some(q) = world.campaigns.active_quests.iter_mut().find(|q| q.id == id) else { return };
                q.focus_pos = Some(self.pos);
                world.bulletins.iter_mut().find(|b| b.quest_id == Some(id))
            }
            Meeting::Shop(id) => world.bulletins.iter_mut().find(|b| b.kind == BulletinKind::Shop && b.ref_id == Some(id)),
            Meeting::Offer(id) => world.bulletins.iter_mut().find(|b| b.id == id),
            Meeting::Visiting => self.stay.as_ref().and_then(|s| s.notice)
                .and_then(|id| world.bulletins.iter_mut().find(|b| b.id == id)),
            _ => return,
        };
        if let Some(b) = bulletin { b.focus_pos = Some(self.pos); }
    }

    //原路被施工截断时只重算这次失效的路径，避免在不可达处反复寻路。
    fn advance(&mut self, world: &mut GameWorld, owner: u8, dt: f32) -> bool {
        let previous = self.time;
        self.time += dt;
        let speed = self.speed * self.climate.update(world, &self.population, self.pos, self.outfit.as_ref());
        if let Some(mut stay) = self.stay.take() {
            stay.advance(world, owner, self, dt);
            self.stay = Some(stay);
        }
        match &mut self.meeting {
            Meeting::Lingering(left) => {
                *left -= dt;
                if *left <= 0.0 { self.leave(world); }
            }
            Meeting::Leaving(left) => {
                *left -= dt;
                if *left <= 0.0 { return false; }
            }
            _ => {}
        }
        if self.path.is_empty() {
            let p = Vec3::from_array(self.pos).floor().as_ivec3();
            if matches!(self.meeting, Meeting::Shop(_) | Meeting::Offer(_)) {
                self.attend_shop(world, owner, previous, dt);
            }
            let y = world.terrain.landing_y(p);
            if y > 0 && y < p.y {
                self.pos[1] = y as f32;
                self.focus(world);
            }
            return true;
        }
        let mut heading = self.yaw;
        step_along_voxel_path(&world.terrain, &mut self.pos, &mut heading, &mut self.path, speed, dt);
        //来客过弯和离场时沿短弧转身，转速高于站定招呼客人时的转速。
        let limit = std::f32::consts::TAU * dt;
        self.yaw += crate::walk::yaw_delta(self.yaw, heading).clamp(-limit, limit);
        self.focus(world);
        if self.path.is_empty() {
            let p = Vec3::from_array(self.pos);
            let start = p.floor().as_ivec3();
            if matches!(self.meeting, Meeting::Leaving(_)) {
                if start == self.goal { return false; }
                let (exit, path) = departure::reroute(world, start, self.goal);
                self.goal = exit;
                self.path = path.into();
            } else if start != self.goal {
                self.plan_route(world, start);
            } else {
                self.time = 0.0;
                let look = self.facing - p;
                let yaw = look.x.atan2(look.z);
                if matches!(self.meeting, Meeting::Shop(_) | Meeting::Offer(_)) {
                    self.shop_turn = crate::walk::yaw_delta(self.yaw, yaw);
                    if let Meeting::Shop(id) = self.meeting { world.open_stall(id); }
                } else {
                    self.yaw = yaw;
                }
            }
        }
        true
    }
}

//选中来客时只提供本次会面的信息，交付或交易仍由公告发起。
pub struct VisitorInfo<'a> {
    pub owner: u8,
    pub model: &'a str,
    pub outfit: Option<&'a ShopOutfit>,
    pub name: &'a str,
    pub activity: &'static str,
    pub notice: Option<&'a crate::BulletinItem>,
}

impl GameWorld {
    //显示和点击共用来客位置，离场后不再保留选中目标。
    pub fn walking_visitors(&self) -> impl Iterator<Item = (u32, VisitorPose<'_>)> {
        self.visits().flat_map(|v| v.walkers.iter().map(Walker::pose))
    }

    //只允许接待方从世界中直接打开自己的委托或商店。
    pub fn visitor_info(&self, id: u32) -> Option<VisitorInfo<'_>> {
        if let Some(info) = self.find_info(id) { return Some(info); }
        let (owner, actor) = self.players.iter().find_map(|p|
            self.town(p.player_id).story.visits.walkers.iter().find(|a| a.id == id).map(|a| (p.player_id, a)))?;
        let moving = !actor.path.is_empty();
        let (name, activity, notice) = match actor.meeting {
            Meeting::Quest(qid) => {
                let q = self.campaigns.active_quests.iter().find(|q| q.id == qid)?;
                let name = if q.speaker_name.is_empty() { q.title.as_str() } else { q.speaker_name.as_str() };
                (name, if moving { lang::tr("sim.campaigns_visitors.we_re_heading_town") } else { lang::tr("sim.campaigns_visitors.waiting_talk") },
                    self.bulletins.iter().find(|b| b.quest_id == Some(qid)))
            }
            Meeting::Shop(tid) => {
                let t = self.traders.iter().find(|t| t.id == tid)?;
                (t.shop_name.as_str(), if moving { lang::tr("sim.campaigns_visitors.going_place_trade") } else { lang::tr("sim.campaigns_visitors.s_open") },
                    self.bulletins.iter().find(|b| b.kind == BulletinKind::Shop && b.ref_id == Some(tid)))
            }
            Meeting::Outpost(_) => (lang::tr("sim.campaigns_visitors.visitor_wild"), if moving { lang::tr("sim.campaigns_visitors.return_camp") } else { lang::tr("sim.campaigns_visitors.resting_camp") }, None),
            Meeting::Offer(id) => (lang::tr("sim.campaigns_visitors.go_back_businessmen"), if moving { lang::tr("sim.campaigns_visitors.bring_cargo_city") } else { lang::tr("sim.campaigns_visitors.awaiting_reply") },
                self.bulletins.iter().find(|b| b.id == id)),
            Meeting::Leaving(_) => (lang::tr("sim.campaigns_visitors.visitor"), lang::tr("sim.campaigns_visitors.leaving_town"), None),
            Meeting::Visiting => {
                let stay = actor.stay.as_ref()?;
                (stay.name.as_str(), stay.activity(moving), stay.notice.and_then(|n| self.bulletins.iter().find(|b| b.id == n)))
            }
            Meeting::Lingering(_) => (lang::tr("sim.campaigns_visitors.visitor"), lang::tr("sim.campaigns_visitors.staying_city"), None),
        };
        let notice = notice.filter(|b| owner == self.viewer && b.visible_for(owner));
        Some(VisitorInfo { owner, model: &actor.model, outfit: actor.outfit.as_ref(), name, activity, notice })
    }

    //只在入场时搜索同一连通区域。封闭小地图允许在接待点会面。
    fn visitor_origin(&mut self, owner: u8, model: &str, goal: IVec3) -> IVec3 {
        let range = self.resources.encounters.visitors[model].spawn_range;
        self.guest_origin(owner, range, goal)
    }

    //同一模型在摆摊与暂住时按各自的接待距离选点。
    fn guest_origin(&mut self, owner: u8, range: [u16; 2], goal: IVec3) -> IVec3 {
        let [near, far] = range.map(i32::from);
        let region = self.topology.region_of(goal);
        let home = self.player_camp(owner).floor().as_ivec3();
        self.placement_cells(home, near, far).find_map(|p| {
            let (pos, r) = self.encounter_ground(p.x, p.z)?;
            let cell = Vec3::from_array(pos).floor().as_ivec3();
            (cell != goal && r == region && !self.is_plot_blocked_by_obstacle(cell)).then_some(cell)
        }).unwrap_or(goal)
    }

    //同一组来客分开站位，已有营地的队员从原来所在的位置动身。
    pub(crate) fn arrive_quest_visitors(&mut self, owner: u8, id: u32, key: &str, def: &Quest,
        guest: Option<&Guest>) -> Option<[f32; 3]> {
        if def.actors.is_empty() && guest.is_none() { return None; }
        let goals = self.landing_cells(owner, [4, 8]);
        let mut focus = foot(goals[0]).to_array();
        let meeting = Meeting::Outpost(key.into());
        let home = self.player_camp(owner);
        for (i, model) in def.actors.iter().chain(guest.map(|g| &g.model)).enumerate() {
            if !self.resources.encounters.visitors.contains_key(model) { continue; }
            let goal = goals[i % goals.len()];
            let walkers = &mut self.town_mut(owner).story.visits.walkers;
            let mut actor = if let Some(j) = walkers.iter().position(|a| a.meeting == meeting && a.model == *model) {
                walkers.remove(j)
            } else {
                let start = if def.arrival.as_ref().is_some_and(|a| a.group.is_some()) {
                    self.guest_origin(owner, self.resources.encounters.visitors[model].stay.unwrap().spawn_range, goal)
                } else { self.visitor_origin(owner, model, goal) };
                Walker::new(self, model, Meeting::Quest(id), start)
            };
            actor.meeting = Meeting::Quest(id);
            if let Some(group) = def.arrival.as_ref().and_then(|a| a.group.as_deref()) {
                actor.stay = Some(Stay::new(self, &actor, key, group, Some(def.deadline_hours.unwrap()),
                    sh_assets::i18n::resolve_text(&def.speaker)));
            }
            actor.lead = i == 0;
            if actor.lead { focus = actor.pos; }
            actor.refusal = guest.filter(|g| g.model == *model).and_then(|g| g.refusal_minutes);
            actor.walk_to(self, goal, home);
            self.town_mut(owner).story.visits.walkers.push(actor);
        }
        Some(focus)
    }

    //指定摊位时寻找同层空位，否则沿用营地接待范围。
    pub(crate) fn arrive_shopkeeper(&mut self, owner: u8, id: u32, merchant: &sh_assets::encounters::Merchant, stall: Option<u32>) {
        let Some(mut model) = merchant.model.as_deref() else { return };
        if !merchant.alternates.is_empty() {
            let index = self.next_rand_u32() as usize % (merchant.alternates.len() + 1);
            if let Some(choice) = merchant.alternates.get(index) { model = choice; }
        }
        let outfit = ShopOutfit::dress(self, &merchant.equipment, merchant.female);
        self.walk_to_market(owner, Meeting::Shop(id), model, stall, outfit);
    }

    //回访交易仅在报价和交货时派人，等待备货时没有在途商人。
    pub(crate) fn arrive_return_trader(&mut self, owner: u8, bulletin: u32, model: &str) {
        self.walk_to_market(owner, Meeting::Offer(bulletin), model, None, None);
    }

    //商人和回访使者共用本城的接待区域。
    fn walk_to_market(&mut self, owner: u8, meeting: Meeting, model: &str, stall: Option<u32>, outfit: Option<ShopOutfit>) {
        let reception = self.landing_cells(owner, [4, 8])[0];
        let mut goal = reception;
        let mut facing = self.player_camp(owner);
        if let Some(f) = stall.and_then(|i| self.furniture.iter().find(|f| f.id == i)) {
            let p = f.cell;
            let region = self.topology.region_of(reception);
            for distance in 1..=3 {
                if let Some(pos) = self.placement_cells(p, distance, distance).find_map(|q| {
                    self.camp_ground(q.x, q.z, q.y, |r| r == region).map(|(pos, _)| pos)
                }) {
                    goal = Vec3::from_array(pos).floor().as_ivec3();
                    //摊位在身后，开张和无人驻足时都朝过道。
                    facing = foot(goal) + (goal - p).as_vec3();
                    break;
                }
            }
        }
        let start = self.visitor_origin(owner, model, goal);
        let mut actor = Walker::new(self, model, meeting, start);
        actor.outfit = outfit;
        actor.lead = true;
        actor.walk_to(self, goal, facing);
        if actor.path.is_empty() && let Meeting::Shop(id) = actor.meeting { self.open_stall(id); }
        actor.focus(self);
        self.town_mut(owner).story.visits.walkers.push(actor);
    }

    //委托和商店统一按实例编号离场，同一角色的下次来访不会继承上一场的逗留时间。
    pub(crate) fn depart_visitors(&mut self, owner: u8, id: u32, refused: bool) {
        let mut walkers = std::mem::take(&mut self.town_mut(owner).story.visits.walkers);
        for actor in &mut walkers {
            if !matches!(actor.meeting, Meeting::Quest(n) | Meeting::Shop(n) | Meeting::Offer(n) if n == id) { continue; }
            if actor.stay.is_some() {
                actor.meeting = Meeting::Visiting;
            } else if refused && let Some([lo, hi]) = actor.refusal {
                let minutes = self.loot_count([u32::from(lo), u32::from(hi)]);
                actor.meeting = Meeting::Lingering(minutes as f32 * SIM_SECONDS_PER_HOUR / 60.0);
                actor.path.clear();
                actor.time = 0.0;
            } else {
                actor.leave(self);
            }
        }
        self.town_mut(owner).story.visits.walkers = walkers;
    }

    //逐城推进正在地图上的来客，离开后释放路径和显示实例。
    pub(crate) fn step_walking_visitors(&mut self, dt: f32) {
        self.step_stall_displays(dt);
        for index in 0..self.players.len() {
            let owner = self.players[index].player_id;
            if self.town(owner).story.visits.walkers.is_empty() { continue; }
            let mut walkers = std::mem::take(&mut self.town_mut(owner).story.visits.walkers);
            walkers.retain_mut(|a| a.advance(self, owner, dt));
            self.town_mut(owner).story.visits.walkers = walkers;
        }
    }
}
