use sh_assets::i18n as lang;
use std::collections::VecDeque;

use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

use crate::ecology::BulletinKind;
use crate::embark::CitizenGender;
use crate::entity::{APPEARANCE_PRESETS, AnimState};
use crate::multiplayer::PlayerId;
use crate::survival::ItemPreferences;
use crate::world::GameWorld;
mod admission;
mod attractions;
pub(crate) mod departure;
mod shelf;
pub(crate) use admission::VisitSchedule;

impl GameWorld {
    //旅人提前离场时释放座位，移除旅人本身也会结束床位预约。
    pub(crate) fn remove_traveler(&mut self, i: usize) -> Traveler {
        attractions::stand_up(self, i);
        self.travelers.remove(i)
    }

    //住宿预约自旅客抵达起持续到睡醒，离场与送别不占床。
    pub fn traveler_has_bed(&self, bed_id: u32) -> bool {
        bed_id != 0 && self.travelers.iter().any(|t| t.stage != VisitStage::Leaving && t.bed_id == bed_id)
    }
}

//脚底坐标按水平取整、竖直就近取层，避免跨台阶时落进实心方块。
fn traveler_cell(pos: Vec3) -> IVec3 {
    IVec3::new(pos.x.floor() as i32, pos.y.round() as i32, pos.z.floor() as i32)
}

//房客从实际入睡起休息七小时，醒来后离开城镇。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum VisitStage { Sightseeing, ToBed, Sleeping, Leaving }

//旅客的行程、床铺、离场地点与动作计时。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Traveler {
    pub id: u32,
    pub owner: PlayerId,
    pub name: String,
    pub gender: CitizenGender,
    pub appearance_id: usize,
    pub hat: Option<u8>,
    pub pos: Vec3,
    pub yaw: f32,
    pub bed_id: u32,
    pub stage: VisitStage,
    pub(crate) exit: IVec3,
    pub(crate) itinerary: VecDeque<u32>,
    preferences: ItemPreferences,
    last_sample: Option<(Vec3, f32)>,
    activity: attractions::Activity,
    stand: Option<Vec3>,
    pub(crate) next_bed_check: f32,
    pub stay_hours_left: f32,
    pub activity_timer: f32,
    #[serde(default = "default_traveler_anim")]
    pub anim_state: crate::entity::AnimState,
    #[serde(default)]
    pub anim_time: f32,
    pub path: VecDeque<IVec3>,
}

//未开始行程时使用站立动作。
fn default_traveler_anim() -> crate::entity::AnimState {
    crate::entity::AnimState::Idle
}

const TRAVELER_NAMES: [&str; 12] = [
    "sim.traveler.hotels_baron", "sim.traveler.chorus_poet_leila", "sim.traveler.travelers_thorin", "sim.traveler.script_painter_mira",
    "sim.traveler.adventurer_kevin", "sim.traveler.treasure_hunter_vera", "sim.traveler.faraway_craftsmen_dolan", "sim.traveler.knights_apprenticeship_ada",
    "sim.traveler.windmaker_otto", "sim.traveler.sausage_dealer_nadia", "sim.traveler.snowfield_wizard_flynn", "sim.traveler.pharmacist_c_line",
];

//留礼时只选本城等级和本次满意度允许的物品，没有合适礼物才留下金币。
fn leave_gift(world: &mut GameWorld, i: usize, cell: IVec3) -> Option<String> {
    if world.next_rand_f32() >= 0.4 { return None; }
    let guest = &world.travelers[i];
    let owner = guest.owner;
    let bed = world.furniture.iter().find(|f| f.id == guest.bed_id && admission::usable_bed(world, f, guest.owner))?;
    let shelter = world.resources.find(&bed.uri).and_then(|rid| world.resources.get(rid).meta.furniture.as_ref())
        .map_or(0.0, |f| f.bed_score);
    let satisfaction = shelter + guest.preferences.effective_appeal;
    let budget = (5.0 * (1.0 + satisfaction).max(0.0).sqrt()).floor() as u32;
    if budget == 0 { return None; }
    let tier = world.city_tier(owner);
    let mut best = 0;
    let mut gifts = Vec::new();
    for rid in world.resources.ids() {
        let m = &world.resources.get(rid).meta;
        if !m.traveler_gift || m.net_worth_gold > budget || m.shopkeeper_level > tier || m.shopkeeper_level < best { continue; }
        if m.shopkeeper_level > best {
            gifts.clear();
            best = m.shopkeeper_level;
        }
        gifts.push(rid);
    }
    if !gifts.is_empty() {
        let rid = gifts[world.next_rand_u32() as usize % gifts.len()];
        if crate::scheduler::spawn_local_drops(world, cell, rid, 1, Some(owner)) == 1 {
            return Some(world.resources.get(rid).display_name.clone());
        }
    }
    let gold = world.player_gold(owner);
    world.set_player_gold(owner, gold.saturating_add(budget));
    Some(lang::trf("sim.traveler.gold_coin", &[format_args!("{budget}")]))
}

//原地升级床铺时沿用房客预约，按新床的挂点调整姿势，保留剩余睡眠时长。
fn refresh_sleeping_bed(world: &mut GameWorld, i: usize) -> bool {
    let t = &world.travelers[i];
    let Some(bed) = world.furniture.iter().find(|f| f.id == t.bed_id && admission::usable_bed(world, f, t.owner)) else {
        return false;
    };
    world.travelers[i].pos = bed.mounted_position(&world.resources);
    world.travelers[i].yaw = bed.yaw;
    true
}

//起身落脚格被堵时，优先改站在床铺外围或邻近可行走格，避免滞留在碰撞体内。
fn ensure_standing_walkable(world: &mut GameWorld, i: usize, bed_id: u32) {
    let cell = traveler_cell(world.travelers[i].pos);
    if world.terrain.is_walkable(cell.x, cell.y, cell.z) { return; }
    let fallback = (bed_id != 0)
        .then(|| world.furniture.iter().find(|f| f.id == bed_id))
        .flatten()
        .and_then(|bed| {
            world.installation_stands(bed)
                .into_iter()
                .min_by_key(|p| (*p - cell).length_squared())
        })
        .or_else(|| crate::scheduler::adjacent_or_self_cells(&world.terrain, cell).into_iter().next());
    if let Some(next) = fallback {
        world.travelers[i].pos = next.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
    }
}

//旅客抵达床边后正式入睡，从实际躺下起计算七小时夜宿。
fn mount_bed(world: &mut GameWorld, i: usize, bed_id: u32) {
    let Some(bed) = world.furniture.iter().find(|f| f.id == bed_id) else { return; };
    let mount_pos = bed.mounted_position(&world.resources);
    let yaw = bed.yaw;
    let t = &mut world.travelers[i];
    t.bed_id = bed_id;
    t.path.clear();
    t.stand = Some(t.pos);
    t.pos = mount_pos;
    t.yaw = yaw;
    t.stage = VisitStage::Sleeping;
    t.stay_hours_left = 7.0;
    t.anim_state = AnimState::Sleep;
    t.anim_time = 0.0;
}

//结算完成后立即让出床位，离场路线和一小时限时随存档保存。
fn start_departure(world: &mut GameWorld, i: usize, paid_stay: bool) {
    if world.travelers[i].stage == VisitStage::Leaving { return; }
    if paid_stay
        && let Some(bed) = world.furniture.iter().find(|f| f.id == world.travelers[i].bed_id)
    {
        let cell = bed.cell;
        let pos = bed.pos;
        if let Some(gift) = leave_gift(world, i, cell) {
            let owner = world.travelers[i].owner;
            let name = &world.travelers[i].name;
            let id = world.push_bulletin(BulletinKind::Info, lang::message("sim.traveler.travelers_leaving", &[format_args!("{name}")]),
                lang::message("sim.traveler.i_left_before_i_left", &[format_args!("{name}"), format_args!("{gift}")]), None, Vec::new());
            if let Some(b) = world.bulletins.iter_mut().find(|b| b.id == id) {
                b.recipient = Some(owner);
                b.focus_pos = Some(pos.to_array());
            }
        }
    }
    let bed_id = world.travelers[i].bed_id;
    attractions::stand_up(world, i);
    ensure_standing_walkable(world, i, bed_id);
    let start = traveler_cell(world.travelers[i].pos);
    let (exit, path) = departure::route(world, start);
    let t = &mut world.travelers[i];
    t.stage = VisitStage::Leaving;
    t.bed_id = 0;
    t.itinerary.clear();
    t.stay_hours_left = 1.0;
    t.anim_state = AnimState::Idle;
    t.anim_time = 0.0;
    t.exit = exit;
    t.path = path.into();
}

//每四十五到七十五分钟检查床位，睡前床位消失可改住其它可达空床。
fn check_bed(world: &mut GameWorld, i: usize, start: IVec3) {
    world.travelers[i].next_bed_check = 0.75 + world.next_rand_f32() * 0.5;
    let (bed_id, owner, stage) = {
        let t = &world.travelers[i];
        (t.bed_id, t.owner, t.stage)
    };
    if world.furniture.iter().any(|f| f.id == bed_id && admission::usable_bed(world, f, owner)) {
        return;
    }
    if let Some((bed, _)) = admission::claim_bed(world, owner, start, bed_id) {
        let t = &mut world.travelers[i];
        t.bed_id = bed;
        if stage == VisitStage::ToBed { t.path.clear(); }
    } else {
        start_departure(world, i, false);
    }
}

//寻路失败时更换可达空床，找不到任何可达床位则立即释放名额并离场。
fn go_to_bed(world: &mut GameWorld, i: usize, start: IVec3) {
    let (bed_id, owner) = (world.travelers[i].bed_id, world.travelers[i].owner);
    if let Some(bed) = world.furniture.iter().find(|f| f.id == bed_id && admission::usable_bed(world, f, owner)) {
        let goals = world.installation_stands(bed);
        if goals.contains(&start) {
            mount_bed(world, i, bed_id);
            return;
        }
        if world.topology.any_connected(start, &goals)
            && let Some(path) = crate::pathfinder::find_path_to_any(&world.terrain, start, &goals)
        {
            world.travelers[i].path = path.into();
            return;
        }
    }
    match admission::claim_bed(world, owner, start, bed_id) {
        Some((bed, Some(path))) => {
            let t = &mut world.travelers[i];
            t.bed_id = bed;
            t.path = path.into();
        }
        Some((bed, None)) => mount_bed(world, i, bed),
        None => start_departure(world, i, false),
    }
}

//推进观光与过夜，离场者到达城外或超时后才移除。
pub(crate) fn step_travelers(world: &mut GameWorld, dt: f32, sim_hours: f32) {
    if !world.is_camp_placed { return; }
    if world.tick_count % 5 == 0 { admission::step_arrivals(world); }
    if !world.travelers.is_empty() {
        world.topology.ensure_fresh(&mut world.terrain);
    }
    for i in (0..world.travelers.len()).rev() {
        attractions::sample(world, i, sim_hours);
        let (stage, start) = {
            let t = &mut world.travelers[i];
            t.stay_hours_left -= sim_hours;
            t.anim_time += dt;
            t.next_bed_check -= sim_hours;
            (t.stage, traveler_cell(t.pos))
        };
        match stage {
            VisitStage::Leaving => {
                if world.travelers[i].stay_hours_left <= 0.0 || start == world.travelers[i].exit {
                    let pos = world.remove_traveler(i).pos;
                    world.events.push(crate::resources::SimEvent::TravelerDeparted { pos });
                    continue;
                }
            }
            VisitStage::Sleeping => {
                let finished = world.travelers[i].stay_hours_left <= 0.0;
                if finished || world.travelers[i].next_bed_check <= 0.0 {
                    let valid = refresh_sleeping_bed(world, i);
                    if finished || !valid {
                        start_departure(world, i, finished && valid);
                    } else {
                        world.travelers[i].next_bed_check = 0.75 + world.next_rand_f32() * 0.5;
                    }
                }
                continue;
            }
            VisitStage::ToBed => {
                if world.travelers[i].next_bed_check <= 0.0 {
                    check_bed(world, i, start);
                    if world.travelers[i].stage == VisitStage::Leaving { continue; }
                }
            }
            VisitStage::Sightseeing => {
                if world.travelers[i].bed_id != 0 && world.travelers[i].next_bed_check <= 0.0 {
                    let origin = traveler_cell(world.travelers[i].stand.unwrap_or(world.travelers[i].pos));
                    check_bed(world, i, origin);
                    if world.travelers[i].stage == VisitStage::Leaving { continue; }
                }
                if world.travelers[i].stay_hours_left <= 0.0 {
                    world.travelers[i].stage = VisitStage::ToBed;
                    world.travelers[i].path.clear();
                    attractions::stand_up(world, i);
                    ensure_standing_walkable(world, i, 0);
                }
            }
        }
        let t = &mut world.travelers[i];
        if t.stage == VisitStage::Sightseeing { t.activity_timer -= dt; }
        if !t.path.is_empty() {
            t.anim_state = AnimState::Walk;
            let mut pos = t.pos.to_array();
            crate::world_gameplay::step_along_voxel_path(
                &world.terrain, &mut pos, &mut t.yaw, &mut t.path, 2.8, dt);
            t.pos = Vec3::from_array(pos);
            if !t.path.is_empty() { continue; }
        }
        let start = traveler_cell(world.travelers[i].pos);
        match world.travelers[i].stage {
            VisitStage::ToBed => go_to_bed(world, i, start),
            VisitStage::Sightseeing => attractions::interact(world, i, start),
            VisitStage::Leaving => {
                if start == world.travelers[i].exit { continue; }
                let exit = world.travelers[i].exit;
                let (next_exit, path) = departure::reroute(world, start, exit);
                let t = &mut world.travelers[i];
                t.exit = next_exit;
                t.path = path.into();
                if t.path.is_empty() {
                    t.anim_state = AnimState::Idle;
                }
            }
            VisitStage::Sleeping => {}
        }
    }
}
