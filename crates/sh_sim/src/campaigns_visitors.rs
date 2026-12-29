use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use serde::{Deserialize, Serialize};

mod cats;
use cats::Cat;
mod dragon;
pub use dragon::DragonGuard;
mod hestia;
use hestia::HestiaVisit;
mod walking;
pub use walking::{ShopOutfit, VisitorInfo};
mod outpost;
use crate::campaigns_step::EVT_DRAGONBORN;
use crate::ecology::{BulletinKind, CritterKind, WildCritter};
use crate::embark::GameModeKind;
use crate::entity::CitizenRace;
use crate::resources::SimEvent;
use crate::world::GameWorld;

//各来访事件独立抽取，来客、截止时间和本次守卫的敌群编号一起存档。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Visits {
    walkers: Vec<walking::Walker>,
    outposts: Vec<outpost::Outpost>,
    next_cat: f32,
    cat_seen: [bool; 2],
    cats: [Option<Cat>; 2],
    pub(crate) koda_chats: usize,
    next_hestia: f32,
    hestia: Option<HestiaVisit>,
    next_dragon: f32,
    pub dragon_guard: Option<DragonGuard>,
}

//持续时间使用游戏日历，暂停和加速均跟随世界。
fn visit_hour(world: &GameWorld) -> f32 {
    world.calendar.total_day() as f32 * 24.0 + world.calendar.hour
}

impl Visits {
    //来访生成器和等待节点按本城在线时间计时，破壳动画独立使用地图时钟。
    pub(crate) fn resume(&mut self, elapsed: f32) {
        let hours = elapsed / crate::calendar::SIM_SECONDS_PER_HOUR;
        self.next_cat += hours;
        self.next_dragon += hours;
        self.next_hestia += hours;
        if let Some(visit) = &mut self.hestia { visit.started += hours; }
        if let Some(guard) = &mut self.dragon_guard && guard.fighting() { guard.until += hours; }
    }

    //同一场来访的下一句通过当前公告编号衔接，其他任务不会接管对话窗口。
    pub fn dialog_bulletin(&self, event: u32) -> Option<u32> {
        match event {
            crate::campaigns_step::EVT_HESTIA => self.hestia.as_ref().map(|v| v.bulletin).filter(|id| *id != 0),
            EVT_DRAGONBORN => self.dragon_guard.map(|g| g.bulletin).filter(|id| *id != 0),
            _ => None,
        }
    }

    //营地猫只在拜访期间出现在概况中。
    pub fn cats_active(&self) -> bool {
        self.cats.iter().any(Option::is_some)
    }

    //破门或撤离后，显示、声音和寻路同时移除闸门。
    pub fn dragon_gate(&self) -> Option<DragonGuard> {
        self.dragon_guard.filter(|g| g.visible() && g.gate_hp.is_some())
    }

    //城门属于剧情实体，联机只收到剧情变化时也要更新门洞通行状态。
    pub fn sync_dragon_gate(&self, previous: &Visits, terrain: &mut crate::voxel_world::VoxelWorld) {
        let old = previous.dragon_gate();
        let new = self.dragon_gate();
        if old.map(|g| g.gate_id) == new.map(|g| g.gate_id) { return; }
        if let Some(g) = old { g.set_gate(terrain, false); }
        if let Some(g) = new { g.set_gate(terrain, true); }
    }

}

//剧情来客不占用本城岗位，客户端根据当前姿态选取骨骼动作。
pub struct VisitorPose<'a> {
    pub outfit: Option<&'a ShopOutfit>,
    pub qb: &'a str,
    pub position: [f32; 3],
    pub scale: f32,
    pub yaw: Option<f32>,
    pub moving: bool,
    pub gesturing: bool,
    pub action: Option<crate::AnimState>,
    pub celebration: Option<&'a sh_assets::vanilla::town_trials::GuestAction>,
    pub time: f32,
}

impl<'a> VisitorPose<'a> {
    //固定物和站立的来客默认朝向营地。
    pub(crate) fn standing(qb: &'a str, position: [f32; 3], scale: f32) -> Self {
        Self { qb, position, scale, yaw: None, moving: false, gesturing: false, outfit: None, action: None, celebration: None, time: 0.0 }
    }
}

impl GameWorld {
    //访客始终随所属城镇记录，地图和战斗系统可同时看到各城来客。
    pub fn visits(&self) -> impl Iterator<Item = &Visits> + '_ {
        self.players.iter().map(|p| &self.towns[p.player_id as usize].story.visits)
    }

    //走访城镇的客人可以触发门扇感应，固定在石台上的剧情实体除外。
    pub fn visiting_guests(&self) -> impl Iterator<Item = (u32, VisitorPose<'_>)> {
        self.visits().filter_map(|v| v.hestia.as_ref()).flat_map(|visit| {
            visit.actors(&self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.travelers_need_visit_definition").hestia)
        }).chain(self.celebration_actors().map(|(id, _, actor)| (id, actor)))
            .chain(self.walking_visitors())
    }

    //来客的移动、发言和注视方向与剧情时钟同步。
    pub fn visitor_poses(&self) -> impl Iterator<Item = (Option<u32>, VisitorPose<'_>)> {
        let fixed = self.visits().filter_map(|v| v.dragon_guard.filter(DragonGuard::visible))
            .flat_map(DragonGuard::actors).map(|actor| (None, actor));
        let visitors = self.campaigns.active_quests.iter().filter_map(|quest| {
            let pos = quest.focus_pos?;
            let def = self.resources.encounters.quests.get(&quest.tag)?;
            let guest = def.guests.iter().find(|g| g.portrait == quest.portrait_path);
            Some((pos, def.actors.iter().chain(guest.map(|g| &g.model))))
        }).flat_map(move |(pos, actors)| actors.enumerate().filter_map(move |(i, qb)| {
            if self.resources.encounters.visitors.contains_key(qb) { return None; }
            let mut p = glam::Vec3::from_array(pos);
            p.x += i as f32;
            p.y = self.terrain.landing_y(p.floor().as_ivec3()) as f32;
            (p.y > 0.0).then(|| (None, VisitorPose::standing(qb, p.to_array(), 0.1)))
        }));
        let markers = self.towns.iter().flat_map(|town| &town.story.gm.defences).flat_map(move |(key, state)| {
            let model = &self.resources.encounters.quests[key].defence.as_ref().unwrap().marker;
            state.markers.iter().map(move |&p| (None, VisitorPose::standing(model, p, 0.1)))
        });
        let camps = self.towns.iter().filter_map(|t| t.story.gm.outpost.as_ref()).flat_map(|camp| {
            let props = camp.pieces.iter().map(|(qb, pos, yaw)| {
                let mut piece = VisitorPose::standing(qb, *pos, 0.1);
                piece.yaw = Some(*yaw);
                piece
            });
            let people = camp.residents.iter().filter(|_| camp.friendly).flat_map(|(actor, pos)| {
                std::iter::once(&actor.model).chain(&actor.outfit).map(move |qb| VisitorPose::standing(qb, *pos, 0.1))
            });
            props.chain(people).map(|p| (None, p))
        });
        self.visiting_guests().map(|(id, actor)| (Some(id), actor)).chain(fixed).chain(visitors).chain(markers).chain(camps)
            .chain(self.outpost_poses()).chain(self.shower_poses()).chain(self.stall_poses()).chain(self.festival_poses())
    }



    //生成器在激活时抽取一次，固定间隔不额外消耗随机数。
    fn draw_visit(&mut self, now: f32, generator: &sh_assets::vanilla::visits::Generator) -> (f32, Option<usize>) {
        let [base, extra] = generator.delay;
        let delay = if extra > 0.0 { base + self.next_rand_f32() * extra } else { base };
        (now + delay, generator.choose(self.next_rand_u32()))
    }

    //猫、赫斯提亚和龙王按各自的等待区间与权重生成。
    pub(crate) fn step_story_visits(&mut self, owner: u8, dt: f32) {
        if !self.town(owner).story.gm.showers.is_empty() { self.step_showers(owner); }
        let now = visit_hour(self);
        if self.town(owner).story.visits.cats_active() { self.step_visiting_cats(owner, now, dt); }
        if let Some(guard) = self.town(owner).story.visits.dragon_guard { self.check_dragon_guard(owner, guard); }
        if self.town(owner).story.visits.hestia.is_some() { self.step_hestia(owner, dt, self.story_hour(owner)); }
        let story = &self.town(owner).story;
        if story.suspended_at.is_some() { return; }
        let data = self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.visit_requires_definition_battle");
        let tier = self.city_tier(owner);
        let visits = &story.visits;
        let cats = now >= visits.next_cat && visits.cat_seen != [true; 2];
        let hestia = now >= visits.next_hestia && tier >= data.hestia.tier;
        let dragon = self.game_mode != GameModeKind::Peaceful && now >= visits.next_dragon && tier >= data.visits.dragon_tier;
        if !cats && !hestia && !dragon { return; }
        let data = std::sync::Arc::clone(data);
        if cats {
            let (next, cat) = self.draw_visit(now, &data.visits.cat_generator);
            self.town_mut(owner).story.visits.next_cat = next;
            if let Some(i) = cat && !self.town(owner).story.visits.cat_seen[i] { self.visit_cat(owner, i, now); }
        }
        if hestia {
            let (next, arrival) = self.draw_visit(now, &data.hestia.generator);
            self.town_mut(owner).story.visits.next_hestia = next;
            if arrival.is_some() { self.start_hestia(owner, now); }
        }
        if dragon {
            let (next, arrival) = self.draw_visit(now, &data.visits.dragon_generator);
            self.town_mut(owner).story.visits.next_dragon = next;
            if arrival.is_some() && self.start_dragonborn_visit(owner, now) {
                self.town_mut(owner).story.visits.next_dragon = f32::MAX;
            }
        }
    }

    //守护猫与科达是独立来客，只有破壳后的幼龙会认领最近的居民。
    fn spawn_story_pet(&mut self, owner: u8, kind: CritterKind, pos: [f32; 3]) -> u32 {
        let nest = Vec3::from_array(pos);
        let companion = if kind == CritterKind::CopperWhelp {
            self.citizens.iter().filter(|c| c.owner == owner)
                .min_by(|a, b| a.pos.distance_squared(nest).total_cmp(&b.pos.distance_squared(nest))).map(|c| c.id)
        } else { None };
        let id = self.alloc_entity_id();
        let identity = companion.map(|who| self.name_pet(kind, who));
        self.wild_critters.push(WildCritter {
            pasture_visit: None,
            growth_left: 0.0, wool_left: 0.0,
            id, kind, pos, yaw: 0.0, wander_target: pos, pet_combat: None, pet_of: companion, summoned_by: None, identity, handler: None, lure: None, poultry: None, hunt: None, summon: None, escaping: false,
            pet: Some(crate::PetState::new(&self.resources, id, false)),
            idle_timer: 0.0, anim_time: 0.0, moving: false, path: Default::default(),
        });
        self.events.push(SimEvent::StoryArrival { pos: nest });
        id
    }
}

//访客离线超过整个来访期限，期间地图照常推进，重连后应保留守城、问候和远征邀请。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn campaign_visits() {
    use crate::gameplay_tests::campaigns::{towns, check_letter};
    let mut w = towns();
    let now = visit_hour(&w);
    assert!(w.start_hestia(1, now));
    let greeting = w.bulletins[0].id;
    check_letter(&w, greeting);
    assert!(w.start_dragonborn_visit(1, now));
    let plea = w.bulletins[0].id;
    check_letter(&w, plea);
    let guard = |w: &GameWorld| w.town(1).story.visits.dragon_guard.unwrap();
    let remaining = guard(&w).hours_left(&w);
    w.town_mut(1).town_progression.reembark_hour = Some(now + 12.0);
    w.players[1].online = false;
    w.step_campaigns(0.0);
    let elapsed = 72.0 * crate::calendar::SIM_SECONDS_PER_HOUR;
    w.sim_time += elapsed;
    w.calendar.advance_with_biome(elapsed, w.season_starts());
    w.step_campaigns(0.0);
    assert_eq!(guard(&w).hours_left(&w), remaining);
    assert!(w.reembark_notice(1).is_none());
    w.players[1].online = true;
    w.step_campaigns(0.0);
    assert_eq!(guard(&w).hours_left(&w), remaining);
    assert_eq!(w.reembark_wait(1), Some(12.0));
    check_letter(&w, greeting);
    w.resolve_bulletin(1, plea, 0);
    assert_eq!(w.bulletins[0].continued_from, Some(plea));
    w.players[1].online = false;
    let wave = guard(&w).wave;
    w.hostiles.retain(|h| h.wave_id != wave);
    w.step_campaigns(0.0);
    assert!(!guard(&w).fighting());
    w.players[1].online = true;
    w.step_campaigns(0.0);
    check_letter(&w, guard(&w).bulletin);
    w.spawn_single_citizen(1, "旅伴".into(), "工人".into()).unwrap();
    w.topology.ensure_fresh(&mut w.terrain);
    w.visit_cat(1, 0, visit_hour(&w));
    assert!(w.town(1).story.visits.cats_active());
    check_letter(&w, w.bulletins[0].id);
}
