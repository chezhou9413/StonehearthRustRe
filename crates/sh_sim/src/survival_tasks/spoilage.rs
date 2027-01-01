use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet};

use crate::scheduler::{fresh_food, interrupt_citizen_task, place_owned_resource};
use crate::storage::{CarriedItem, FoodState, ItemQuality};
use crate::{CitizenTask, GameWorld, JobId, ResourceId};

impl GameWorld {
    //只在整点补偿过去一小时的储存环境，离开容器后保留剩余期限。
    pub(crate) fn age_stored_food(&mut self) {
        use crate::calendar::TICKS_PER_HOUR;
        use sh_assets::vanilla::items::StorageSpec;
        let age = |kind: ResourceId, food: &mut FoodState, storage: Option<&StorageSpec>| {
            if food.expires_at == 0 { return; }
            let Some(decay) = &self.resources.get(kind).meta.decay else { return };
            let factor = match storage {
                Some(spec) => spec.decay_tags.iter().find_map(|tag| decay.storage_factor(tag))
                    .unwrap_or(decay.any_storage_modifier) * spec.decay_rate,
                None => decay.any_storage_modifier,
            };
            if factor != 1.0 {
                let delta = ((1.0 - factor) * TICKS_PER_HOUR as f32).round() as i64;
                food.expires_at = food.expires_at.saturating_add_signed(delta).max(1);
            }
        };
        for f in &mut self.furniture {
            let Some(st) = &mut f.storage else { continue };
            if st.items.is_empty() { continue; }
            let Some(spec) = self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.storage.as_ref()) else { continue };
            for item in &mut st.items {
                age(item.resource_id(), &mut item.food, Some(spec));
            }
        }
        //堆料区和工匠已领用的整批原料按普通储存结算，散落物照常腐坏。
        for item in &mut self.dropped_items {
            if item.stored_slot.is_some() { age(item.kind, &mut item.food, None); }
        }
        for workshop in &mut self.workshops {
            for order in &mut workshop.orders {
                for (_, item) in &mut order.supplies {
                    age(item.resource_id(), &mut item.food, None);
                }
            }
        }
    }

    //每小时腐败量由全局常量与当前群系倍率共同决定。
    pub fn decay_per_hour(&self) -> f32 {
        let data = self.resources.vanilla.as_ref().expect_text("sim.survival_tasks.rules_corruption_have_loaded_yet");
        data.constants.meals.decay_per_hour * data.ecology.biome(self.biome).decay_multiplier
    }

    //地面和手持食物使用同一档变质模型与说明。
    pub fn decay_stage(&self, kind: ResourceId, food: crate::storage::FoodState) -> Option<&sh_assets::vanilla::decay::DecaySpec> {
        if food.expires_at == 0 { return None; }
        let spec = self.resources.get(kind).meta.decay.as_deref()?;
        let trigger = spec.trigger?;
        food.decaying(self.tick_count, self.decay_per_hour(), trigger).then_some(spec)
    }

    //仓柜内的腐坏物不在场景中，只有落地的腐坏实体发出声音和粒子。
    pub fn rotten_items(&self) -> impl Iterator<Item = &crate::resources::DroppedItem> + Clone {
        self.dropped_items.iter().filter(|item| item.food.portions == 0 && item.food.expires_at != 0
            && self.resources.get(item.kind).meta.decay.as_ref().is_some_and(|spec| spec.flies))
    }

    //腐坏物使用独立模型、价值和下一段寿命，不继承原食材的品质与制作者。
    fn spoiled_item(&mut self, kind: ResourceId, count: u16) -> Option<CarriedItem> {
        let rotten = self.resources.get(kind).meta.decay.as_ref()?.rotten?;
        let food = fresh_food(self, rotten, ItemQuality::Normal);
        Some(CarriedItem { food, ..CarriedItem::new(rotten, ItemQuality::Normal, count) })
    }
}

//地面与堆场保留原来的位置和归属。完全分解后才释放占用的堆场格。
fn ground(world: &mut GameWorld, interrupted: &mut Vec<u32>) -> bool {
    let mut changed = false;
    let mut lost = HashMap::new();
    for i in (0..world.dropped_items.len()).rev() {
        let item = &world.dropped_items[i];
        if !item.food.expired(world.tick_count) { continue; }
        if let Some(cid) = item.reserved_by { lost.insert(item.id, cid); }
        let kind = item.kind;
        if let Some(owner) = world.drop_owner(item) { world.workshop_item_used(owner, kind); }
        if let Some(rotten) = world.spoiled_item(kind, 1) {
            //变质产生的是另一件物品，不能再通过旧编号读到新鲜食物的组件。
            let component_id = if world.resources.get(rotten.resource_id()).tracked_object {
                std::num::NonZeroU32::new(world.alloc_entity_id())
            } else { None };
            let item = &mut world.dropped_items[i];
            if item.stored_slot.is_some() { world.spatial.cargo.take(); }
            item.kind = rotten.resource_id();
            item.quality = rotten.quality;
            item.maker = None;
            item.component_id = component_id;
            item.food = rotten.food;
            //变质时退回工人预约，保留玩家对同一地面位置下达的清除指令。
            item.reserved_by = item.clear_requested_by.map(|_| item.id);
            item.haul_retry_at = 0.0;
        } else {
            world.remove_ground_item(i);
        }
        changed = true;
    }
    if !lost.is_empty() {
        //工坊只重配尚未领取的物资，其余任务仍按原来的中断规则处理。
        crate::work_supplies::reconcile_ground_pickups(world, &mut lost);
        interrupted.extend(lost.into_values());
    }
    if changed { world.spatial.layout.items += 1; }
    changed
}

//柜内和交易暂存区直接替换原物，不让同一批食物中的其他件延长保质期。
fn stored(world: &mut GameWorld, owner: u8, items: &mut Vec<CarriedItem>) -> bool {
    let mut changed = false;
    items.retain_mut(|item| {
        if !item.food.expired(world.tick_count) { return true; }
        changed = true;
        world.workshop_item_used(owner, item.resource_id());
        if let Some(rotten) = world.spoiled_item(item.resource_id(), item.stacks_left) {
            *item = rotten;
            true
        } else { false }
    });
    changed
}

//独立放置绑定特定实物。先撤下失效的预约，原物回到箱柜或地面后再统一变质。
fn release_expired_placements(world: &mut GameWorld) {
    use crate::installation::Delivery;
    let now = world.tick_count;
    let mut ids = Vec::new();
    for drop in &world.dropped_items {
        if drop.food.expired(now) && let Some(id) = drop.reserved_by { ids.push(id); }
    }
    for storage in world.furniture.iter().filter_map(|f| f.storage.as_ref()) {
        for (id, item) in &storage.installation_claims {
            if item.food.expired(now) { ids.push(*id); }
        }
    }
    for c in &world.citizens {
        if c.carrying_food.expired(now) && let CitizenTask::BuildWork {
            kind: crate::BuildWorkKind::BuildStandaloneFurniture { furn_id }, ..
        } = c.task {
            ids.push(furn_id);
        }
    }
    for id in ids {
        if let Some(index) = world.furniture.iter().position(|f| f.id == id && !f.built
            && matches!(f.delivery, Delivery::Waiting(_) | Delivery::Carrying(_))) {
            world.cancel_invalid_placement(index, lang::tr("sim.survival_tasks.item_appointment_modified_please_select"));
        }
    }
}

//生产、搬运中的食材离开原任务，在工位或携带者脚下留下腐坏物。
fn in_transit(world: &mut GameWorld, interrupted: &mut Vec<u32>, clear_benches: &mut Vec<(JobId, u32)>) -> bool {
    let now = world.tick_count;
    let mut expired = Vec::new();
    for job in JobId::crafters(&world.resources) {
        for order in &mut world.workshops[job.index()].orders {
            if !order.has_expired_items(now) { continue; }
            let mut discard = |item: &CarriedItem, on_bench: bool| {
                if !item.food.expired(now) { return false; }
                let cell = if on_bench { order.supply_cell } else { None };
                expired.push((cell, order.assigned_to, order.owner, *item));
                true
            };
            order.products.retain(|item| !discard(item, true));
            //尚未摆上台的食材跟随工匠，移除过期物品时仍按原先的分界清点。
            let mut index = 0;
            let mut laid = 0;
            order.supplies.retain(|(_, item)| {
                let on_bench = index < order.laid;
                index += 1;
                let keep = !discard(item, on_bench);
                if keep && on_bench { laid += 1; }
                keep
            });
            order.laid = laid;
            if order.products.is_empty() {
                order.batch_seconds = None;
                clear_benches.push((job, order.id));
            }
            if let Some(id) = order.assigned_to { interrupted.push(id); }
        }
    }
    //工地图纸只要求品种和品质，失效后保留安装位置供下一件实物补上。
    for &index in &world.spatial.buildings.open {
        let site = &mut world.buildings[index];
        for fixture in &mut site.fixtures {
            if let Some(item) = fixture.delivered.filter(|item| item.food.expired(now)) {
                fixture.delivered = None;
                expired.push((Some(fixture.cell), None, site.owner, item));
                if let Some(id) = fixture.reserved_by { interrupted.push(id); }
            }
        }
    }
    let mut reroute = Vec::new();
    let mut spoiled_pickups = Vec::new();
    for (i, c) in world.citizens.iter_mut().enumerate() {
        let cell = c.cell_pos();
        let owner = c.work_player();
        //模组工位上的食材照常变质。缺料后中断工作，其余材料按原品质退还。
        if let CitizenTask::ModWork { activity, .. } = c.task
            && let Some(items) = world.mod_state.work_inputs.get_mut(&c.id) {
            let before = items.len();
            items.retain(|item| {
                if !item.food.expired(now) { return true; }
                expired.push((Some(activity.anchor), Some(c.id), c.owner, *item));
                false
            });
            if items.len() != before { interrupted.push(c.id); }
        }
        let mut keep = |item: &CarriedItem| {
            if !item.food.expired(now) { return true; }
            expired.push((Some(cell), None, owner, *item));
            false
        };
        let before = c.backpack.len();
        c.backpack.retain(&mut keep);
        if c.backpack.len() != before && !c.haul_stops.is_empty() { interrupted.push(c.id); }
        //工匠包只有正在交付的首件占用仓位，包内食品变质不打断其他活动。
        let first_expired = c.craft_pack.first().is_some_and(|item| item.food.expired(now));
        c.craft_pack.retain(keep);
        if first_expired && let CitizenTask::CraftDelivery(dest) = c.task {
            if c.craft_pack.is_empty() { interrupted.push(c.id); }
            else { reroute.push((i, dest)); }
        }
        if c.carrying_food.expired(now) && let Some(item) = c.take_hand_cargo() {
            expired.push((Some(cell), None, c.hand_owner(), item));
            match c.task {
                //手中的货已经离开原柜，不得再按同一预约取走备用的一件。
                CitizenTask::PickingUp { source, slot_idx, .. } => spoiled_pickups.push((i, source, slot_idx)),
                CitizenTask::HaulLoose { .. } if !c.backpack.is_empty() => {
                    let next = c.backpack.remove(0);
                    crate::hauling::hold(c, next);
                }
                CitizenTask::AwaitExit { .. } => {}
                _ => interrupted.push(c.id),
            }
        }
    }
    if expired.is_empty() { return false; }
    for (i, dest) in reroute { dest.reroute(world, i); }
    for (i, source, slot) in spoiled_pickups { crate::hauling::skip_pickup(world, i, source, slot); }
    for (target, worker, owner, item) in expired {
        world.workshop_item_used(owner, item.resource_id());
        let Some(rotten) = world.resources.get(item.resource_id()).meta.decay.as_ref().and_then(|rule| rule.rotten)
            else { continue };
        let cell = target.or_else(|| worker.and_then(|id| world.citizens.by_id(id)).map(|c| c.cell_pos()))
            .unwrap_or_else(|| crate::scheduler::town_safety_center(world, owner).floor().as_ivec3());
        for _ in 0..item.stacks_left {
            place_owned_resource(world, rotten, cell, ItemQuality::Normal, Some(owner));
        }
    }
    true
}

//同柜同品质的货物可以互换。只撤销超出存量的预约，让剩余路程短的居民先取。
fn reconcile_meals(world: &mut GameWorld, affected: &HashSet<u32>) {
    if affected.is_empty() { return; }
    let mut waiting: Vec<_> = world.citizens.iter().enumerate().filter_map(|(i, c)| {
        let CitizenTask::SeekFood { container: Some((id, grade)), resource: Some(kind), .. } = c.task else {
            return None;
        };
        affected.contains(&id).then_some((i, c.path.len(), c.id, c.owner, id, kind, grade))
    }).collect();
    waiting.sort_unstable_by_key(|&(_, distance, cid, ..)| (distance, cid));
    //每次撤销后其他人的预约随即生效，同一批次一旦够用便无需再查。
    let mut covered = HashSet::new();
    for (i, _, cid, owner, id, kind, grade) in waiting.into_iter().rev() {
        let key = (owner, id, kind, grade);
        if covered.contains(&key) { continue; }
        if world.meal_slot(owner, id, kind, grade, Some(cid)).is_some() {
            covered.insert(key);
        } else {
            super::reroute_meal(world, i);
        }
    }
}

//先结算变质，再释放搬运和制作预约，避免任务中断将过期物资重新放回库存。
pub(crate) fn spoil_food(world: &mut GameWorld) {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::spoil_food"));
    release_expired_placements(world);
    let mut interrupted = Vec::new();
    let mut changed = ground(world, &mut interrupted);
    let mut affected = HashSet::new();
    for fi in 0..world.furniture.len() {
        let owner = world.furniture[fi].owner;
        let Some(st) = &mut world.furniture[fi].storage else { continue };
        if st.items.is_empty() { continue; }
        let mut items = std::mem::take(&mut st.items);
        if stored(world, owner, &mut items) {
            affected.insert(world.furniture[fi].id);
            changed = true;
        }
        world.furniture[fi].storage.as_mut().unwrap().items = items;
    }
    for index in 0..world.traders.len() {
        let owner = world.traders[index].owner;
        let mut items = std::mem::take(&mut world.traders[index].escrow);
        changed |= stored(world, owner, &mut items);
        world.traders[index].escrow = items;
    }
    let mut clear_benches = Vec::new();
    changed |= in_transit(world, &mut interrupted, &mut clear_benches);
    if !changed { return; }
    interrupted.sort_unstable();
    interrupted.dedup();
    for cid in interrupted {
        if let Some(i) = world.citizens.index_of(cid) {
            match world.citizens[i].task {
                CitizenTask::SeekFood { .. } | CitizenTask::Eat { .. } => super::reroute_meal(world, i),
                CitizenTask::HealPatient { .. } => super::reroute_medic(world, i),
                CitizenTask::HaulPickup { slot_idx, .. } | CitizenTask::PickingUp { slot_idx, .. }
                | CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. } =>
                    crate::hauling::recheck(world, i, slot_idx),
                _ => interrupt_citizen_task(world, i, false),
            }
        }
    }
    if !affected.is_empty() {
        crate::hauling::reconcile_haul_stock(world, &affected);
        crate::work_supplies::reconcile_pickups(world, |id| affected.contains(&id));
    }
    super::medicine::reconcile_medicine(world, &affected);
    reconcile_meals(world, &affected);
    //工匠先归还随身原料，再退回台面余料并释放工位。已做完的定量单按正常流程移出队列。
    for (job, id) in clear_benches {
        crate::work_supplies::return_supplies(world, job, id);
    }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
