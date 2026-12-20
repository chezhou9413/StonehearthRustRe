use sh_assets::i18n as lang;
use super::{AnimState, GameWorld, Traveler, VisitStage, admission};
use crate::survival::sample_appeal;
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

//行程表末尾记录当前景点，坐下时保留起身所需的站立位置。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Activity {
    #[default]
    Waiting,
    Approach,
    Admire,
    Seated,
    Browse,
    Purchase,
    Decline,
}

impl Traveler {
    //旅人面板显示实际行程和本人的环境感受。
    pub fn sightseeing_status(&self, world: &GameWorld) -> String {
        let verb = match self.activity {
            Activity::Waiting => lang::tr("sim.traveler.i_m_hanging_out"),
            Activity::Approach => lang::tr("sim.traveler.go_ahead"),
            Activity::Admire => lang::tr("sim.traveler.appreciate"),
            Activity::Seated => lang::tr("sim.traveler.sit_down"),
            Activity::Browse => lang::tr("sim.traveler.commodity_selection"),
            Activity::Purchase => lang::tr("sim.traveler.purchase_commodities"),
            Activity::Decline => lang::tr("sim.traveler.abandon_purchase"),
        };
        let name = self.itinerary.back().and_then(|id| world.furniture.iter().find(|f| f.id == *id))
            .and_then(|f| world.resources.find(&f.uri)).map_or("", |id| world.resources.get(id).display_name.as_str());
        let target = if self.activity == Activity::Waiting { "" } else { name };
        lang::trf("sim.traveler.s_beautiful_rest_hour", &[format_args!("{verb}"),
                    format_args!("{target}"),
                    format_args!("{:+.1}", self.preferences.effective_appeal),
                    format_args!("{:.1}", self.stay_hours_left)])
    }
}

//移动达到采样间距或第一次观光时重采环境，按停留的游戏时间更新个人感受。
pub(super) fn sample(world: &mut GameWorld, i: usize, hours: f32) {
    let rules = &world.resources.mood_rules().appeal;
    let guest = &mut world.travelers[i];
    if guest.stage == VisitStage::Leaving { return; }
    let pos = guest.pos;
    if guest.last_sample.is_none_or(|(at, _)| at.distance_squared(pos) >= rules.sample_distance.powi(2)) {
        let owner = guest.owner;
        let mut prefs = std::mem::take(&mut guest.preferences);
        let value = sample_appeal(world, owner, pos, Some(&mut prefs), None);
        let guest = &mut world.travelers[i];
        guest.preferences = prefs;
        guest.last_sample = Some((pos, value));
    }
    let guest = &mut world.travelers[i];
    if let Some((_, target)) = guest.last_sample {
        guest.preferences.update_appeal(rules, guest.id, target, hours);
    }
}

//换景、家具拆走或退房时释放座位，不能从椅子或床的碰撞体内开始寻路。
pub(super) fn stand_up(world: &mut GameWorld, i: usize) {
    let t = &mut world.travelers[i];
    if let Some(stand) = t.stand.take() {
        let cell = stand.floor().as_ivec3();
        if world.terrain.is_walkable(cell.x, cell.y, cell.z) {
            t.pos = stand;
        } else if let Some(next) = crate::scheduler::adjacent_preferred_cells(&world.terrain, cell).first() {
            t.pos = next.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        }
    }
    if t.activity == Activity::Seated {
        let guest = t.id;
        world.release_fixture(guest, None);
    }
    let t = &mut world.travelers[i];
    t.activity = Activity::Waiting;
    t.anim_state = AnimState::Idle;
    t.anim_time = 0.0;
}

//行程随机插入新景点，依次跳过不可达目标。
pub(super) fn visit(world: &mut GameWorld, i: usize) {
    stand_up(world, i);
    let start = world.travelers[i].pos.floor().as_ivec3();
    let owner = world.travelers[i].owner;
    let mut route = std::mem::take(&mut world.travelers[i].itinerary);
    route.retain(|id| world.furniture.iter().any(|f| f.id == *id && admission::attraction(world, f, owner)));
    let additions: Vec<_> = world.furniture.iter().filter(|f| admission::attraction(world, f, owner)
        && !route.contains(&f.id)).take(30usize.saturating_sub(route.len())).map(|f| f.id).collect();
    for id in additions {
        let k = world.next_rand_u32() as usize % (route.len() + 1);
        route.insert(k, id);
    }
    for _ in 0..route.len() {
        let id = route.pop_front().unwrap();
        route.push_back(id);
        let f = world.furniture.iter().find(|f| f.id == id).unwrap();
        let goals = crate::scheduler::adjacent_preferred_cells(&world.terrain, f.cell);
        if world.topology.any_connected(start, &goals)
            && let Some(path) = crate::pathfinder::find_path_to_any(&world.terrain, start, &goals)
        {
            world.travelers[i].path = path.into();
            world.travelers[i].activity = Activity::Approach;
            break;
        }
    }
    world.travelers[i].itinerary = route;
    world.travelers[i].activity_timer = (1.0 + world.next_rand_f32() / 3.0) * crate::calendar::SIM_SECONDS_PER_HOUR;
}

//抵达后先尝试货架和空座，普通景点按动作表观赏。
fn arrive(world: &mut GameWorld, i: usize, fi: usize, cell: IVec3) {
    let f = &world.furniture[fi];
    let Some(rid) = world.resources.find(&f.uri) else { return };
    let meta = &world.resources.get(rid).meta;
    let delta = f.pos - world.travelers[i].pos;
    if (cell - f.cell).abs().max_element() > 1 {
        world.travelers[i].activity_timer = 0.0;
        return;
    }
    let t = &mut world.travelers[i];
    t.yaw = delta.x.atan2(delta.z);
    t.anim_time = 0.0;
    if meta.player_market_stall && f.storage.as_ref().is_some_and(|s| !s.items.is_empty()) {
        t.activity = Activity::Browse;
        t.anim_state = AnimState::TalkConsider;
    } else if meta.furniture.as_ref().is_some_and(|spec| spec.is_chair) && f.occupant_citizen.is_none() {
        t.activity = Activity::Seated;
        t.stand = Some(t.pos);
        t.pos = f.pos + Vec3::Y * 0.12;
        t.yaw = f.yaw;
        t.anim_state = AnimState::SitChair;
        let guest = t.id;
        world.occupy_fixture(fi, guest);
    } else {
        let actions = [AnimState::Applaud, AnimState::ApplaudUp, AnimState::TalkConsider, AnimState::Proud, AnimState::WatchUp];
        let action = actions[world.next_rand_u32() as usize % actions.len()];
        world.travelers[i].activity = Activity::Admire;
        world.travelers[i].anim_state = action;
    }
}

//购物先考虑，再点头或摇头。确认购买时重新取货，售罄时播放失落动作。
pub(super) fn interact(world: &mut GameWorld, i: usize, cell: IVec3) {
    let t = &world.travelers[i];
    if t.activity_timer <= 0.0 { return visit(world, i); }
    if t.activity == Activity::Waiting { return; }
    let Some(fi) = t.itinerary.back().and_then(|id| world.furniture.iter().position(|f| {
        f.id == *id && admission::attraction(world, f, t.owner)
    })) else { return visit(world, i); };
    match t.activity {
        Activity::Approach => arrive(world, i, fi, cell),
        Activity::Browse if t.anim_time >= 1.6 => {
            let buy = world.next_rand_u32() % 2 == 0;
            let t = &mut world.travelers[i];
            t.activity = if buy { Activity::Purchase } else { Activity::Decline };
            t.anim_state = if buy { AnimState::YesThink } else { AnimState::NoThink };
            t.anim_time = 0.0;
        }
        Activity::Purchase if t.anim_time >= 1.5 => {
            let sold = world.sell_to_traveler(fi);
            let t = &mut world.travelers[i];
            t.activity = Activity::Admire;
            t.anim_state = if sold { AnimState::Idle } else { AnimState::Cry };
            t.anim_time = 0.0;
        }
        Activity::Admire | Activity::Decline if t.anim_time >= 3.0 => {
            world.travelers[i].anim_state = AnimState::Idle;
            world.travelers[i].activity = Activity::Waiting;
        }
        _ => {}
    }
}
