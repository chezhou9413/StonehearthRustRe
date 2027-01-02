use glam::IVec3;
use sh_assets::vanilla::VanillaData;

use crate::embark::CitizenGender;
use crate::entity::{AnimState, Citizen, CitizenTask};
use crate::installation::Delivery;
use crate::pathfinder::{FastSet, find_path_to_any};
use crate::scheduler::try_push_stand_cell;
use crate::survival::sample_appeal;
use crate::world::GameWorld;
use crate::ResourceId;

use super::meal_thoughts;

impl GameWorld {
    //按布局变化登记已安装的床椅，牧场寝具与居民的床位分开使用。
    pub(crate) fn sync_rest_fixtures(&mut self) {
        let grid = &mut self.spatial;
        let revision = Some((grid.layout.furniture, self.furniture.len()));
        if grid.rest_revision == revision { return; }
        let moving: FastSet<_> = self.furniture.iter().filter_map(|f| match f.delivery {
            Delivery::Relocating(id) if !f.built => Some(id),
            _ => None,
        }).collect();
        grid.chairs.clear();
        grid.beds.clear();
        grid.pasture_beds.clear();
        grid.rest_fixtures.clear();
        for (idx, f) in self.furniture.iter().enumerate() {
            if !f.built || moving.contains(&f.id) { continue; }
            if f.is_bed { grid.beds.push(idx); }
            let spec = f.shape(&self.resources);
            if spec.is_some_and(|s| s.pasture_bed.is_some()) { grid.pasture_beds.push(idx); }
            if spec.is_some_and(|s| s.is_chair) { grid.chairs.push(idx); }
            else if !f.is_bed { continue; }
            grid.rest_fixtures.insert(f.id, idx);
        }
        grid.rest_revision = revision;
    }
}

//整件直接食用的食物必须仍在手中且未过期，避免食物离手后重复进食。
fn direct_meal_invalid(world: &GameWorld, i: usize, food: Option<ResourceId>) -> bool {
    let direct = food.and_then(|id| world.resources.get(id).meta.food.as_ref())
        .is_some_and(|spec| spec.serving_effect.is_none());
    if !direct { return false; }
    let c = &world.citizens[i];
    c.carrying != food || c.carrying_food.portions == 0 || c.carrying_food.expired(world.tick_count)
}

//前往餐椅的任务就是预约。换座、改派或中断后，其他居民即可选择原座位。
pub(crate) fn find_seat(world: &mut GameWorld, i: usize) -> Option<u32> {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::find_seat"));
    world.citizens[i].path.clear();
    world.sync_rest_fixtures();
    let c = &world.citizens[i];
    let start = c.cell_pos();
    if !world.spatial.chairs.is_empty() && c.food_energy > world.resources.meal_rules().chair_threshold {
        let approaching: FastSet<_> = world.citizens.iter().filter_map(|other| match other.task {
            CitizenTask::Eat { chair_id: Some(id), seat_approach: None, .. } if other.id != c.id => Some(id),
            _ => None,
        }).collect();
        let mut chairs = Vec::new();
        let radius = world.resources.meal_rules().behavior.chair_radius as f32;
        for &idx in &world.spatial.chairs {
            let f = &world.furniture[idx];
            let distance = f.pos.distance_squared(c.pos);
            if distance > radius * radius || approaching.contains(&f.id)
                || !f.free_chair(c.owner, &world.resources) || world.dismantling_fixture(f) {
                continue;
            }
            chairs.push((distance.to_bits(), f.id, idx));
        }
        chairs.sort_unstable();
        //首选餐椅的路径受阻后，剩余座位合并寻路，同一站位优先选择排序靠前的椅子。
        let seats = chairs.into_iter().map(|(_, id, idx)| (id, world.installation_stands(&world.furniture[idx])));
        if let Some((id, path)) = crate::survival_tasks::needs_path(world, c.owner, start, seats)
            && path.len() <= world.resources.meal_rules().behavior.chair_radius as usize * 2 {
            world.citizens[i].path = path.into();
            return Some(id);
        }
    }
    find_ground(world, i, start);
    None
}

//从漫步范围内选一处干燥空地，避开其他居民当前站位、用餐目的地、自然障碍与施工区。
fn find_ground(world: &mut GameWorld, i: usize, start: IVec3) {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::find_ground"));
    let cid = world.citizens[i].id;
    let [near, far] = world.resources.meal_rules().behavior.ground_radius;
    let mut occupied = FastSet::default();
    //只登记选餐范围内的落点，远处居民仍可能正向这片空地走来。
    let mut occupy = |p: IVec3| {
        let distance = (p.x - start.x).pow(2) + (p.z - start.z).pow(2);
        if (near * near..=far * far).contains(&distance) { occupied.insert(p); }
    };
    for c in &world.citizens {
        if c.id == cid { continue; }
        occupy(c.cell_pos());
        if let CitizenTask::Eat { .. } = c.task
            && let Some(&dest) = c.path.back()
        {
            occupy(dest);
        }
    }
    let terrain = &world.terrain;
    let mut goals = Vec::new();
    for dx in -far..=far {
        for dz in -far..=far {
            if (near * near..=far * far).contains(&(dx * dx + dz * dz)) {
                try_push_stand_cell(terrain, start.x + dx, start.z + dz, start.y, &mut goals);
            }
        }
    }
    goals.retain(|&p| !occupied.contains(&p) && !terrain.is_ladder(p.x, p.y, p.z)
        && !terrain.get(p.x, p.y, p.z).is_water() && world.topology.are_connected(start, p)
        && !world.is_plot_blocked_by_obstacle(p));
    if goals.is_empty() { return; }

    //先随机确定首选格，仅对该优选点检查施工占用与可达性。
    let pick = world.next_rand_u32() as usize % goals.len();
    let preferred = goals.swap_remove(pick);
    if !world.construction_at(preferred)
        && let Some(path) = find_path_to_any(&world.terrain, start, &[preferred])
    {
        world.citizens[i].path = path.into();
        return;
    }

    //首选格失效才检查其余候选地，一次多目标寻路找出仍可抵达的空地。
    goals.retain(|p| !world.construction_at(*p));
    if !goals.is_empty() && let Some(path) = find_path_to_any(&world.terrain, start, &goals) {
        world.citizens[i].path = path.into();
    }
}

//按照就餐姿势、动作时长和物品品质计算整份用餐时间。
fn meal_seconds(world: &GameWorld, c: &Citizen, seated: bool) -> f32 {
    let CitizenTask::Eat { food, item_quality, .. } = c.task else { unreachable!() };
    let meals = world.resources.meal_rules();
    let posture = usize::from(seated);
    let gender = usize::from(c.gender == CitizenGender::Female);
    let loops = food.and_then(|id| world.resources.get(id).meta.food.as_ref())
        .and_then(|s| s.effect_loops[posture]).unwrap_or(meals.behavior.default_effect_loops);
    meals.animation_seconds[posture][gender] * f32::from(loops.saturating_sub(item_quality as u8 - 1).max(1))
}

impl GameWorld {
    //取放、分餐和进食使用各自的交接时间。寻路期间只展示目的地。
    pub fn meal_progress(&self, c: &Citizen) -> Option<f32> {
        if !c.path.is_empty() { return None; }
        let progress = match c.task {
            CitizenTask::Eat { remaining, chair_id, .. } if remaining > 0.0 => {
                1.0 - remaining / meal_seconds(self, c, chair_id.is_some())
            }
            CitizenTask::SeekFood { .. } if c.anim_state == AnimState::Fiddle => {
                c.anim_time / self.resources.meal_rules().serving_seconds
            }
            CitizenTask::SeekFood { .. } if matches!(c.anim_state, AnimState::CarryPickup |
                AnimState::CarryPickupMid | AnimState::CarryPickupHigh | AnimState::CarryPutdown) => {
                c.anim_time / crate::work_supplies::TRANSFER_TIME
            }
            _ => return None,
        };
        Some(progress.clamp(0.0, 1.0))
    }
}

impl Citizen {
    //营养评分取就餐姿势对应的原始饱腹值，饮食偏好只影响实际补充的热量。
    fn meal_satisfaction(&self) -> Option<f32> {
        let CitizenTask::Eat { satisfaction, chair_satisfaction, chair_id, .. } = self.task else { return None };
        Some(if chair_id.is_some() { chair_satisfaction } else { satisfaction })
    }

    //选中栏预估和实际结算使用同一份餐食、座位与饮食偏好。
    pub fn meal_gain(&self, meals: &sh_assets::vanilla::meals::MealRules) -> Option<f32> {
        let CitizenTask::Eat { food_quality, .. } = self.task else { return None };
        let mut bonus = self.meal_satisfaction()?;
        if food_quality > 0 && (self.has_trait_uri("stonehearth:traits:carnivore")
            || self.has_trait_uri("stonehearth:traits:herbivore")) {
            bonus *= meals.preference_bonus;
        }
        Some(bonus)
    }
}

//座位失效或途中断路时端着当前餐食换位置，不重新取餐。
pub(crate) fn reseat(world: &mut GameWorld, i: usize) {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::reseat"));
    let CitizenTask::Eat { food, chair_id, seat_approach, remaining, .. } = world.citizens[i].task else { return };
    if direct_meal_invalid(world, i, food) {
        crate::survival_tasks::reroute_meal(world, i);
        return;
    }
    if seat_approach.is_some() && !world.leave_furniture(i) { return; }
    let cid = world.citizens[i].id;
    if chair_id.is_some() { world.release_fixture(cid, chair_id); }
    let target = find_seat(world, i);
    let c = &world.citizens[i];
    //从椅子改为席地用餐时保留已吃完的比例，路上暂停计时。
    let left = if remaining > 0.0 && chair_id.is_some() != target.is_some() {
        remaining * meal_seconds(world, c, target.is_some()) / meal_seconds(world, c, chair_id.is_some())
    } else { remaining };
    let c = &mut world.citizens[i];
    if let CitizenTask::Eat { chair_id, seat_approach, remaining, .. } = &mut c.task {
        *chair_id = target;
        *seat_approach = None;
        *remaining = left;
    }
    c.set_anim(AnimState::CarryIdle, true);
}

//到达椅旁后再次核对实际占地和使用者，只有成功入座才锁住这件家具。
fn sit(world: &mut GameWorld, i: usize, fi: usize) -> bool {
    let feet = world.citizens[i].cell_pos();
    let owner = world.citizens[i].owner;
    if !world.furniture[fi].free_chair(owner, &world.resources)
        || world.dismantling_fixture(&world.furniture[fi])
        || world.fixture_relocating(world.furniture[fi].id)
        || !world.installation_stands(&world.furniture[fi]).contains(&feet)
    {
        return false;
    }
    let mounted = world.furniture[fi].mounted_position(&world.resources);
    let c = &mut world.citizens[i];
    let CitizenTask::Eat { seat_approach, .. } = &mut c.task else { return false };
    *seat_approach = Some(feet);
    c.pos = mounted;
    c.yaw = world.furniture[fi].yaw;
    let id = c.id;
    world.occupy_fixture(fi, id);
    true
}

//落座后按动作时长和品质播放进食循环。
pub(super) fn step(world: &mut GameWorld, i: usize, dt: f32, data: &VanillaData) {
    let CitizenTask::Eat { food, mut remaining, food_quality, item_quality, chair_id, seat_approach, .. } = world.citizens[i].task else { return };
    if direct_meal_invalid(world, i, food) {
        crate::survival_tasks::reroute_meal(world, i);
        return;
    }
    let meals = &data.constants.meals;
    let chair = chair_id.and_then(|id| {
        world.sync_rest_fixtures();
        world.spatial.rest_fixtures.get(&id).copied()
    });
    if chair_id.is_some() {
        let c = &world.citizens[i];
        let available = chair.filter(|&fi| {
            let f = &world.furniture[fi];
            f.built && !f.should_restock && f.owner == c.owner && f.reserved_by.is_none()
                && f.occupant_citizen == seat_approach.map(|_| c.id)
        });
        let Some(fi) = available else {
            return reseat(world, i);
        };
        if !c.path.is_empty() { return; }
        if seat_approach.is_none() && !sit(world, i, fi) { return reseat(world, i); }
    } else if let Some(&goal) = world.citizens[i].path.back() {
        if !world.terrain.is_walkable(goal.x, goal.y, goal.z)
            || world.terrain.get(goal.x, goal.y, goal.z).is_water() || world.terrain.is_ladder(goal.x, goal.y, goal.z) {
            return reseat(world, i);
        }
        return;
    }
    let c = &world.citizens[i];
    if chair_id.is_none() && c.anim_state != AnimState::EatGround {
        let feet = c.cell_pos();
        if world.construction_at(feet) || world.is_plot_blocked_by_obstacle(feet)
            || world.citizens.iter().any(|other| other.id != c.id && other.cell_pos() == feet)
        {
            find_ground(world, i, feet);
            if !world.citizens[i].path.is_empty() { return; }
        }
    }
    if remaining <= 0.0 { remaining = meal_seconds(world, &world.citizens[i], chair_id.is_some()); }
    let c = &mut world.citizens[i];
    let animation = if chair_id.is_some() { AnimState::EatChair } else { AnimState::EatGround };
    if c.anim_state != animation { c.set_anim(animation, true); }
    remaining -= dt;
    if remaining > 0.0 {
        if let CitizenTask::Eat { remaining: timer, .. } = &mut c.task { *timer = remaining; }
        return;
    }

    let pos = c.pos;
    let satisfaction = c.meal_satisfaction().unwrap();
    let bonus = c.meal_gain(meals).unwrap();
    //肉干等整件食物在最后一次进食动作结束时扣减一份，多份直接食用物保留剩余份数。
    if let Some(kind) = c.carrying.filter(|&id| Some(id) == food) {
        let owner = c.owner;
        let intact = world.resources.get(kind).meta.food.as_ref()
            .is_some_and(|spec| c.carrying_food.portions == c.carrying_food.full_portions(spec));
        if c.carrying_food.portions > 1 {
            c.carrying_food.portions -= 1;
        } else {
            let _ = c.take_hand_cargo();
        }
        if intact { world.workshop_item_used(owner, kind); }
        world.ledger.mark_dirty();
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    world.journal_meal(i, food, satisfaction);
    world.grow_child(i, satisfaction);
    if let Some(kind) = food { world.finish_meal_statuses(i, kind, item_quality); }
    let cat = &data.traits_thoughts;
    let c = &mut world.citizens[i];
    if let Some(kind) = food {
        let opinion = if food_quality > 0 { 1 } else { -1 };
        c.preferences.remember(crate::survival::TalkSubject::Item(kind), opinion, world.sim_time);
        meal_thoughts::finish(c, data, kind, food_quality, item_quality);
    }
    c.food_energy = (c.food_energy + bonus).min(c.max_food_energy(meals));
    c.thoughts.retain(|t| t.category != "stonehearth:thoughts:hunger");
    let mut prefs = std::mem::take(&mut c.preferences);
    let appeal = sample_appeal(world, world.citizens[i].owner, pos, Some(&mut prefs), None);
    world.citizens[i].preferences = prefs;
    let key = &data.constants.mood.appeal.level(appeal).thought_dining;
    crate::survival::add_vanilla_thought(&mut world.citizens[i], cat, key, f32::MAX);
    crate::survival_tasks::finish_personal_activity(world, i);
}
