use sh_assets::i18n as lang;
use super::{APPEARANCE_PRESETS, BulletinKind, CitizenGender, GameWorld, PlayerId, TRAVELER_NAMES, Traveler, VisitStage};
use crate::building::PlacedFurniture;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::CitizenTask;
use glam::IVec3;

//各镇独立保存接待上限、上次招徕时段和分批到达的进度。
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct VisitSchedule {
    total: u32,
    last_period: u32,
    groups: u8,
    remaining: u8,
    next_at: f32,
    announced: bool,
}

//只有实际建成且未进入收起、搬迁、拆除或预约状态的本镇景点才纳入行程。
pub(super) fn attraction(world: &GameWorld, f: &PlacedFurniture, owner: PlayerId) -> bool {
    f.owner == owner && f.built && !f.should_restock && f.reserved_by.is_none()
        && world.resources.find(&f.uri).is_some_and(|id| world.resources.get(id).meta.traveler_attraction)
        && !world.dismantling_fixture(f) && !world.fixture_relocating(f.id)
}

//排除居民专床、休养床和救援途中的预约。
fn guest_bed(f: &PlacedFurniture, owner: PlayerId) -> bool {
    f.built && !f.should_restock && f.owner == owner && f.for_travelers && f.is_bed
        && f.occupant_citizen.is_none() && f.owner_citizen.is_none() && f.reserved_by.is_none()
}

//排除被居民任务指向、所属建筑正在拆除或已下达搬迁蓝图的旅客床。
pub(super) fn usable_bed(world: &GameWorld, f: &PlacedFurniture, owner: PlayerId) -> bool {
    guest_bed(f, owner)
        && !world.dismantling_fixture(f)
        && !world.fixture_relocating(f.id)
        && !world.citizens.iter().any(|c| matches!(
            c.task,
            CitizenTask::SeekBed { bed_id, .. }
                | CitizenTask::Sleep { bed_id: Some(bed_id), .. }
                | CitizenTask::Rescue { bed_id: Some(bed_id), .. }
                if bed_id == f.id
        ))
}

//从当前位置寻找可实际走到或已站在旁边的空闲旅客床，可排除刚失效的床位。
pub(super) fn claim_bed(world: &GameWorld, owner: PlayerId, start: IVec3, exclude: u32) -> Option<(u32, Option<Vec<IVec3>>)> {
    for f in &world.furniture {
        if f.id == exclude || !usable_bed(world, f, owner) || world.traveler_has_bed(f.id) {
            continue;
        }
        let goals = world.installation_stands(f);
        if goals.contains(&start) {
            return Some((f.id, None));
        }
        if world.topology.any_connected(start, &goals)
            && let Some(path) = crate::pathfinder::find_path_to_any(&world.terrain, start, &goals)
        {
            return Some((f.id, Some(path)));
        }
    }
    None
}

impl GameWorld {
    //按实际成功预约的旅人计数，不重复统计读档和床位升级。
    pub fn traveler_total(&self, owner: PlayerId) -> u32 {
        self.town(owner).visits.total
    }

    //抵达时只抽一次帽饰，行程中固定外观。
    fn traveler_hat(&mut self) -> Option<u8> {
        let total: u32 = self.resources.encounters.traveler_hats.iter().map(|h| u32::from(h.weight.get())).sum();
        if total == 0 { return None; }
        let mut pick = self.next_rand_u32() % total;
        for (index, hat) in self.resources.encounters.traveler_hats.iter().enumerate() {
            let weight = u32::from(hat.weight.get());
            if pick < weight { return hat.models.as_ref().map(|_| index as u8); }
            pick -= weight;
        }
        unreachable!()
    }

    //返回日间与夜间接待上限，旅客数量需另行扣除。
    pub fn traveler_capacity(&self, owner: PlayerId) -> (usize, usize) {
        let beds = self.furniture.iter().filter(|f| usable_bed(self, f, owner)).count();
        let night = beds.min(1 + usize::from(self.town(owner).visits.groups)).min(30);
        if night == 0 { return (0, 0); }
        let attractions = self.furniture.iter().filter(|f| attraction(self, f, owner)).count();
        ((attractions * 4 / 5).min(night), night)
    }
}

//每批旅客间隔五至二十五个游戏分钟，跨存档继续按模拟时间计时。
fn next_arrival(world: &mut GameWorld) -> f32 {
    world.sim_time + (5.0 + world.next_rand_f32() * 20.0) * SIM_SECONDS_PER_HOUR / 60.0
}

//早八点和晚六点各招徕一次，每成功招徕一批，下一批的上限增加一人。
pub(super) fn step_arrivals(world: &mut GameWorld) {
    let hour = world.calendar.hour_f32();
    let evening = hour >= 18.0;
    let period = world.calendar.total_day() * 2 + u32::from(evening);
    let alarm = (8.0..9.0).contains(&hour) || (18.0..19.0).contains(&hour);
    for idx in 0..world.players.len() {
        let p = &world.players[idx];
        let owner = p.player_id;
        if !p.is_camp_placed || !p.online || world.city_tier(owner) < 1 { continue; }
        if alarm && world.town(owner).visits.last_period != period {
            world.town_mut(owner).visits.last_period = period;
            if world.town(owner).visits.remaining == 0 {
                let (day, night) = world.traveler_capacity(owner);
                let capacity = if evening { night } else { day };
                let active = world.travelers.iter()
                    .filter(|t| t.owner == owner && t.stage != VisitStage::Leaving && t.bed_id != 0)
                    .count();
                if capacity > active {
                    let n = 1 + world.next_rand_u32() as usize % (capacity - active);
                    let next = next_arrival(world);
                    let schedule = &mut world.town_mut(owner).visits;
                    //同一批只在首位旅客实际抵达时发一份通知。
                    schedule.announced = false;
                    schedule.remaining = n as u8;
                    schedule.groups = (schedule.groups + 1).min(29);
                    schedule.next_at = next;
                }
            }
        }
        let schedule = &world.town(owner).visits;
        if schedule.remaining == 0 || schedule.next_at > world.sim_time { continue; }
        let next = next_arrival(world);
        let schedule = &mut world.town_mut(owner).visits;
        schedule.remaining -= 1;
        schedule.next_at = next;
        let Some((exit, pos)) = world.town_arrival(owner) else { continue };
        let start = super::standing_cell(pos);
        let Some((bed_id, _)) = claim_bed(world, owner, start, 0) else { continue };
        let Some(path) = crate::pathfinder::find_path(&world.terrain, super::standing_cell(exit), start) else { continue };
        let hat = world.traveler_hat();
        let id = world.alloc_entity_id();
        let r = world.next_rand_u32() as usize;
        let name = lang::tr(TRAVELER_NAMES[r % TRAVELER_NAMES.len()]).to_string();
        let sleep_hour = 20.0 + world.next_rand_f32() * 3.0;
        let next_bed_check = 0.75 + world.next_rand_f32() * 0.5;
        let appearance_id = r % APPEARANCE_PRESETS.len();
        //晚间批次跨过零点抵达时直接进入夜宿，避免顺延到次日夜晚。
        let stay_hours_left = if hour < 8.0 { 0.0 } else { (sleep_hour - hour).max(0.0) };
        world.town_mut(owner).visits.total += 1;
        world.travelers.push(Traveler {
            id, owner, name: name.clone(), pos: exit, yaw: 0.0, bed_id, appearance_id, hat,
            gender: if APPEARANCE_PRESETS[appearance_id].is_female { CitizenGender::Female } else { CitizenGender::Male },
            stage: VisitStage::Sightseeing, exit: super::standing_cell(exit),
            itinerary: Default::default(), next_bed_check, stay_hours_left,
            preferences: crate::survival::ItemPreferences::generate(&world.resources, r as u32),
            last_sample: None, activity: Default::default(), stand: None,
            activity_timer: 0.0, anim_state: crate::entity::AnimState::Idle, anim_time: 0.0, path: path.into(),
        });
        if !world.town(owner).visits.announced {
            world.town_mut(owner).visits.announced = true;
            let notice = world.push_bulletin(BulletinKind::Info, lang::message("sim.traveler.travelers_visiting", &[format_args!("{name}")]),
                lang::message("sim.traveler.will_spend_night_passenger_beds", &[format_args!("{name}")]), None, Vec::new());
            if let Some(b) = world.bulletins.iter_mut().find(|b| b.id == notice) {
                b.recipient = Some(owner);
                b.focus_pos = Some(exit.to_array());
            }
        }
    }
}
