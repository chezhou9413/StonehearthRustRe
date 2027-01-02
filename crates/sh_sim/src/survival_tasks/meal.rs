use crate::pathfinder::FastMap;

use glam::IVec3;
use sh_assets::defs::ResourceId;
use sh_assets::vanilla::MaterialMask;

use crate::entity::{Citizen, CitizenTask};
use crate::scheduler::{adjacent_or_self_cells, interrupt_citizen_task};
use crate::storage::{FoodState, ItemQuality};
use crate::survival::BubbleKind;
use crate::world::GameWorld;
use crate::work_supplies::Source;

//肉食者和素食者在没有合适餐食时也能吃饱，但会产生负面想法。
fn unpalatable(c: &Citizen, diet: MaterialMask) -> bool {
    (c.has_trait_uri("stonehearth:traits:carnivore") && diet.0 & MaterialMask::MEAT == 0)
        || (c.has_trait_uri("stonehearth:traits:herbivore") && diet.0 & MaterialMask::VEGETARIAN == 0)
}

//挑选时看整件货物的饮食标签，吃到嘴里时再按单份食物结算喜好。
pub(crate) fn food_rating(c: &Citizen, tags: MaterialMask, quality: u8) -> u8 {
    if unpalatable(c, tags) { 0 } else { quality }
}

impl GameWorld {
    //选中栏只显示当前站位的取餐结果，走动或通路变化后不沿用旧的断路提示。
    pub fn meal_wait_reason(&self, c: &Citizen) -> Option<&'static str> {
        if !matches!(c.task, CitizenTask::Idle) || !c.path.is_empty() || c.carrying.is_some()
            || c.conversation.is_some() || c.is_incapacitated() || c.anim_state == crate::AnimState::CarriedPanic
            || c.race == crate::CitizenRace::Construct || c.buffs.has(crate::buffs::BuffKind::Lightning)
            || c.food_energy > self.resources.meal_rules().hungry { return None; }
        let feet = c.cell_pos();
        let key = if self.town(c.owner).town_alert {
            "sim.entity.meal_on_alert"
        } else if !self.terrain.is_walkable(feet.x, feet.y, feet.z) {
            "sim.entity.meal_stand_blocked"
        } else if let Some(&(from, nav, _)) = self.spatial.blocked_meals.get(&c.id) {
            if from != feet || nav != self.terrain.nav_revision { return None; }
            "sim.entity.meal_unreachable"
        } else if self.spatial.meal_search_started.contains_key(&c.id) {
            "sim.entity.meal_unavailable"
        } else {
            return None;
        };
        Some(sh_assets::i18n::tr(key))
    }
}

//按口味、开封状态、保质期与距离择餐，首选受阻后合并搜索其他取餐点。
pub(crate) fn try_begin_eat(world: &mut GameWorld, i: usize) -> bool {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::try_begin_eat"));
    let c = &world.citizens[i];
    let Some(start) = world.departure_cell(i) else { return false };
    let (owner, cid) = (c.owner, c.id);
    //空闲时手中的食物可直接吃或就地分餐，工作中的交付物和受雇搬运的物资仍归委托方。
    if matches!(c.task, CitizenTask::Idle) && c.working_for.is_none() && c.carrying_reserve.is_none()
        && let Some(kind) = c.carrying && c.carrying_food.portions > 0 && !c.carrying_food.expired(world.tick_count)
        && let Some(spec) = world.resources.get(kind).meta.food.as_ref().filter(|s| s.satisfaction > 0.0)
    {
        let quality = c.carrying_quality;
        let direct = spec.serving_effect.is_none();
        interrupt_citizen_task(world, i, false);
        if direct {
            begin_dining(world, i, kind, quality);
        } else if super::serving::serve_held_food(world, i, kind).is_none() {
            super::drop_held_item_now(world, i);
            return false;
        }
        world.spatial.blocked_meals.remove(&cid);
        world.spatial.meal_search_started.remove(&cid);
        return true;
    }
    //需要出发取餐时先走出被占用的格子，避免从无效起点扫描全城食物并记作断路。
    if !world.terrain.is_walkable(start.x, start.y, start.z) { return false; }
    //普通饥饿沿用断路冷却，严重饥饿时按个人需求周期检查新送到的食物。
    if let Some(&(from, nav, until)) = world.spatial.blocked_meals.get(&cid)
        && from == start && nav == world.terrain.nav_revision && world.tick_count < until
        && c.food_energy > world.resources.meal_rules().famished {
        return false;
    }
    world.spatial.blocked_meals.remove(&cid);
    let revision = (world.spatial.layout.items, world.dropped_items.len());
    if world.spatial.meal_revision != Some(revision) {
        world.spatial.meal_items.clear();
        world.spatial.meal_items.extend(world.dropped_items.iter().enumerate().filter_map(|(idx, item)|
            world.resources.get(item.kind).meta.food.is_some().then_some(idx)));
        world.spatial.meal_revision = Some(revision);
    }
    let mut sources = FastMap::default();
    let mut sequence = 0usize;
    let mut consider = |cell: IVec3, kind: ResourceId, food: FoodState, ground, container: Option<(usize, ItemQuality)>| {
        if food.portions == 0 || food.expired(world.tick_count) { return; }
        let meta = &world.resources.get(kind).meta;
        let Some(spec) = &meta.food else { return };
        if spec.satisfaction <= 0.0 { return; }
        let quality = food_rating(c, meta.material_mask, spec.quality_tier);
        //同一柜或地块只有一组取餐格，只让其中最合口味的餐食参与后续排序。
        let preference = if quality == 0 { -1 } else { world.meal_preference(c, kind) };
        let rank = (std::cmp::Reverse((preference, quality)), food.meal_order(spec), (cell - start).length_squared(), sequence);
        sequence += 1;
        let key = (cell, container.map(|(idx, _)| idx));
        let candidate = (rank, cell, ground, container, kind);
        let best = sources.entry(key).or_insert(candidate);
        if rank < best.0 { *best = candidate; }
    };
    for &idx in &world.spatial.meal_items {
        let it = &world.dropped_items[idx];
        if it.build_voxels == 0 && it.food.portions > 0 && it.reserved_by.is_none() && world.drop_owner(it) == Some(owner) {
            consider(it.cell, it.kind, it.food, Some(it.id), None);
        }
    }
    for lot in world.free_box_meals(owner) {
        let f = &world.furniture[lot.furniture];
        consider(f.cell, lot.kind, lot.meal_food(world), None, Some((lot.furniture, lot.quality)));
    }
    for (idx, kind, food) in world.table_servings(owner, false) {
        let f = &world.furniture[idx];
        consider(f.cell, kind, food, None, Some((idx, f.quality)));
    }
    //评分相同时用原始顺序决定先后，结果与散列表遍历顺序无关。
    let mut candidates: Vec<_> = sources.into_values().collect();
    let mut has_food = !candidates.is_empty();
    candidates.sort_unstable_by_key(|cand| cand.0);
    let meals = candidates.into_iter().map(|(_, cell, ground, container, kind)| {
        let goals = match container {
            Some((idx, _)) => world.installation_stands(&world.furniture[idx]),
            None => adjacent_or_self_cells(&world.terrain, cell),
        };
        let source = container.map(|(idx, q)| (world.furniture[idx].id, q));
        ((cell, ground, source, kind), goals)
    });
    let mut chosen = super::needs_path(world, owner, start, meals)
        .map(|((cell, ground, source, kind), path)| (cell, ground, source, Some(kind), path));
    if chosen.is_none() {
        //营地口粮按实际余量扣除已在途的取餐人数，避免多人争抢最后一份。
        let camp_stock: u64 = world.resources.meal_rules().camp_food.iter()
            .filter(|(_, id)| world.resources.get(*id).meta.food.as_ref().is_some_and(|s| s.satisfaction > 0.0))
            .map(|(k, _)| u64::from(world.reserve_count(owner, k)))
            .sum();
        let camp_reserved = world.citizens.iter().filter(|other| {
            other.id != cid && other.owner == owner && other.carrying.is_none()
                && matches!(other.task, CitizenTask::SeekFood { food_item_id: None, container: None, resource: None, .. })
        }).count() as u64;
        if camp_stock > camp_reserved {
            has_food = true;
            let camp = world.meal_camp_cell(owner);
            let goals = adjacent_or_self_cells(&world.terrain, camp);
            if world.topology.any_connected(start, &goals)
                && let Some(path) = world.site_path(owner, start, &goals)
            {
                chosen = Some((camp, None, None, None, path));
            }
        }
    }
    let Some((food_cell, food_item_id, container, resource, path)) = chosen else {
        //地面与容器都取不到食物，持续到下次寻路冷却结束才提醒一次。
        let notify = !world.ace_enabled() || world.town(owner).preferences.show_food_unfindable_notification;
        let started = world.spatial.meal_search_started.entry(cid).or_insert(world.tick_count);
        if notify && world.tick_count.saturating_sub(*started) >= crate::nav::FAILED_TARGET_COOLDOWN_TICKS {
            *started = u64::MAX;
            world.push_bulletin_for(owner, crate::BulletinKind::Alert, "i18n(ace_no_food)".into(),
                world.citizens[i].name.clone(), None, Vec::new());
            world.bulletins[0].zoom_to_citizen = Some(cid);
        }
        if has_food {
            world.spatial.blocked_meals.insert(cid, (start, world.terrain.nav_revision,
                world.tick_count + crate::nav::FAILED_TARGET_COOLDOWN_TICKS));
        }
        return false;
    };
    world.spatial.meal_search_started.remove(&cid);
    interrupt_citizen_task(world, i, false);
    crate::survival_tasks::drop_held_item_now(world, i);
    let now = world.tick_count;
    if let Some(id) = food_item_id {
        let Some(it) = world.dropped_items.by_id_mut(id).filter(|it| it.reserved_by.is_none() && it.food.portions > 0 && !it.food.expired(now)) else {
            return false;
        };
        it.reserved_by = Some(cid);
    }
    world.citizens[i].path = path.into();
    world.citizens[i].task = CitizenTask::SeekFood { food_cell, food_item_id, container, resource };
    world.citizens[i].bubble = Some((BubbleKind::Hungry, 2.5));
    true
}

//从营地整件领取口粮，后续沿用仓柜食物的取放与分餐流程。
pub(super) fn camp_item(world: &mut GameWorld, i: usize) -> Option<crate::storage::CarriedItem> {
    let c = &world.citizens[i];
    let owner = c.owner;
    let (key, kind) = world.resources.meal_rules().camp_food.iter()
        .filter(|(k, id)| {
            world.reserve_count(owner, k) > 0
                && world.resources.get(*id).meta.food.as_ref().is_some_and(|s| s.satisfaction > 0.0)
        })
        .max_by_key(|(_, id)| {
            let meta = &world.resources.get(*id).meta;
            food_rating(c, meta.material_mask, meta.food.as_ref().unwrap().quality_tier)
        })?.clone();
    world.consume_reserve(owner, &key, 1);
    Some(crate::storage::CarriedItem::fresh(world, kind, ItemQuality::Normal))
}

//宠物和居民都按份取食，宠物不得取用已有居民预约的食物。
pub(crate) fn take_physical_portion(
    world: &mut GameWorld, owner: u8, reservation: Option<u32>, source: Source, kind: ResourceId, food_cell: IVec3,
) -> Option<(FoodState, ItemQuality)> {
    let spec = world.resources.get(kind).meta.food.as_ref()?;
    let now = world.tick_count;
    let mut empty_ground = None;
    let mut freed_slot = None;
    let food = if let Source::Ground(id) = source {
        let at = world.ground_index_if(id, |it| it.reserved_by == reservation
            && it.cell == food_cell && it.kind == kind && world.drop_owner(it) == Some(owner)
            && it.food.portions > 0 && !it.food.expired(now))?;
        let it = &mut world.dropped_items[at];
        let food = (it.food, it.quality);
        it.food.portions -= 1;
        it.reserved_by = None;
        if it.food.portions == 0 { empty_ground = Some(at); }
        food
    } else {
        let Source::Container(id, quality) = source else { return None };
        let lot = world.meal_slot(owner, id, kind, quality, reservation)?;
        let (fi, at) = (lot.furniture, lot.slot);
        let f = &world.furniture[fi];
        if !f.built || f.cell != food_cell || f.should_restock { return None; }
        let st = world.furniture[fi].storage.as_mut()?;
        let food = (st.items[at].food, st.items[at].quality);
        st.items[at].food.portions -= 1;
        if st.items[at].food.portions == 0 {
            st.items[at].stacks_left -= 1;
            if st.items[at].stacks_left == 0 {
                st.items.swap_remove(at);
                freed_slot = Some(fi);
            } else {
                st.items[at].food.portions = st.items[at].food.full_portions(spec);
            }
        }
        food
    };
    let intact = food.0.portions == food.0.full_portions(spec);
    if let Some(index) = empty_ground { world.remove_ground_item(index); }
    if let Some(index) = freed_slot { world.cabinet_opened(index); }
    if intact { world.workshop_item_used(owner, kind); }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    Some(food)
}

//分出单份或拿到直接食用的物品后，按实际就餐姿势选择动作和热量。
pub(super) fn begin_dining(world: &mut GameWorld, i: usize, kind: ResourceId, item_quality: ItemQuality) {
    let spec = world.resources.get(kind).meta.food.as_ref().unwrap();
    let food_quality = if world.meal_preference(&world.citizens[i], kind) < 0 { 0 }
        else { food_rating(&world.citizens[i], spec.diet, spec.quality_tier) };
    let satiety_mult = world.resources.modifiers.for_item(kind).food_satiety[item_quality as usize - 1];
    let (satisfaction, chair_satisfaction) = (spec.satisfaction * satiety_mult, spec.chair_satisfaction * satiety_mult);
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    let chair_id = crate::world_gameplay::dining::find_seat(world, i);
    let c = &mut world.citizens[i];
    c.task = CitizenTask::Eat {
        remaining: 0.0, seat_approach: None, food: Some(kind), food_quality, item_quality, satisfaction, chair_satisfaction, chair_id,
    };
    c.set_anim(crate::AnimState::CarryIdle, true);
}
