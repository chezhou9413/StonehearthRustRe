use super::*;
use crate::{ResourceId, SimEvent, storage::ItemQuality, work_supplies::Source};
use sh_assets::activities::Refit;

impl PlacedFurniture {
    //同一设施只保留一个改装请求，暂停时不重新创建自动任务。
    pub fn refit(&self) -> Option<usize> {
        match self.activity.as_deref()? { Activity::Refit(n) => *n, _ => None }
    }
}

impl GameWorld {
    //预约后的实物无论品质如何都只能用于一个工单。
    pub(super) fn request_refit(&mut self, idx: usize, choice: Option<usize>) {
        let f = &self.furniture[idx];
        let res = self.resources.clone();
        let Some(options) = res.activities.refits.get(&f.uri) else { return };
        if let Some(closed) = choice.and_then(|n| options.get(n)).and_then(|o| o.door)
            && f.gate_closed != Some(!closed) { return; }
        if choice.is_some_and(|n| n >= options.len()) || f.refit() == choice && f.activity.is_some()
            || matches!(f.activity.as_deref(), Some(Activity::Variant(_))) { return; }
        let (id, owner) = (f.id, f.owner);
        self.furniture[idx].activity = Some(Box::new(Activity::Refit(choice)));
        self.cooldowns.forget(FailureCooldowns::pack_id(23, id));
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let Some(recipe) = choice.map(|n| &options[n]).filter(|d| d.craft) else { return };
        let kind = *recipe.materials.first().unwrap();
        let mut stock = self.physical_stock(owner);
        self.add_pending_products(owner, None, &mut stock);
        let needed = self.furniture.iter().filter(|f| f.owner == owner && f.refit().is_some_and(|n|
            res.activities.refits[&f.uri][n].materials.first() == Some(&kind))).count();
        if (stock[kind.0 as usize] as usize) < needed
            && let Some(r) = self.blueprint_recipe(owner, kind, None) {
            let (job, key) = (r.job, r.id.clone());
            self.enqueue_building_batches(owner, job, &key, 1);
        }
    }

    //同一轮只启动一次默认操作。再生中的设施保留方向、归属及品质。
    pub(crate) fn step_refits(&mut self) {
        if self.resources.activities.refits.is_empty() || !self.tick_count.is_multiple_of(TICKS_PER_HOUR / 6) { return; }
        for idx in 0..self.furniture.len() {
            let f = &self.furniture[idx];
            if !f.built || f.should_restock || f.reserved_by.is_some() { continue; }
            if let Some(Activity::Recover { ready, target }) = f.activity.as_deref() {
                if *ready <= self.tick_count {
                    let target = target.clone();
                    self.replace_fixture(idx, target);
                }
            } else if f.activity.is_none() && let Some(options) = self.resources.activities.refits.get(&f.uri)
                && let Some(n) = options.iter().position(|o| o.auto) {
                self.request_refit(idx, Some(n));
            }
        }
    }

    //保留建筑引用、床主、制作人及品质，重新登记新实体的实体占地。
    pub(crate) fn replace_fixture(&mut self, idx: usize, uri: String) {
        let f = &mut self.furniture[idx];
        let spec = self.resources.get(self.resources.find(&uri).unwrap()).meta.furniture.as_ref().unwrap();
        f.sync_occupancy(&mut self.terrain, &self.resources, false);
        let mut next = PlacedFurniture::new(f.id, uri, f.cell, f.yaw, true, spec.blocks_walk, f.building_id);
        next.owner = f.owner;
        next.owner_citizen = f.owner_citizen;
        next.for_travelers = f.for_travelers;
        next.quality = f.quality;
        next.maker = f.maker;
        next.component_id = f.component_id;
        next.init_storage(&self.resources);
        next.sync_occupancy(&mut self.terrain, &self.resources, true);
        *f = next;
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //工人在现场才扣除原料。锅具和大份餐点保留在原位供居民分餐。
    pub(super) fn finish_refit(&mut self, i: usize, idx: usize, n: usize, opt: &Refit) {
        let f = &self.furniture[idx];
        let (owner, cell) = (f.owner, f.cell);
        let input = self.citizens[i].take_hand_cargo();
        let quality = input.filter(|_| opt.quality || opt.return_old).map_or(f.quality, |it| it.quality);
        let mut drops: Vec<_> = opt.drops.iter().map(|&k| (k, ItemQuality::Normal)).collect();
        if opt.return_old { drops.push((self.resources.find(&f.uri).unwrap(), f.quality)); }
        if let Some(closed) = opt.door {
            let gate = &mut self.furniture[idx];
            gate.gate_closed = Some(closed);
            gate.activity = None;
            gate.sync_door(&mut self.terrain, &self.resources, true);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        } else if opt.variant.is_some() {
            self.furniture[idx].activity = Some(Box::new(Activity::Variant(n)));
        } else {
            self.replace_fixture(idx, opt.to.clone());
            self.furniture[idx].quality = quality;
            if let Some(r) = &opt.after {
                let hours = f32::from(r.hours[0]) + self.next_rand_f32() * f32::from(r.hours[1]);
                let ready = self.tick_count + (hours * TICKS_PER_HOUR as f32).ceil() as u64;
                self.furniture[idx].activity = Some(Box::new(Activity::Recover { ready, target: r.target.clone() }));
            }
        }
        if !drops.is_empty() { self.drop_gathered_items(owner, cell, drops); }
        self.ledger.mark_dirty();
    }
}

impl Work {
    //箱内预约参与其他工单的可用量计算。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        match self.pickup? { (Source::Container(id, q), kind) => Some((id, kind, q)), _ => None }
    }

    //从散货或货箱领一件，再去原地改装。失去通路时让出工单和原料。
    pub(super) fn pickup(mut self, w: &mut GameWorld, i: usize, idx: usize, budget: &mut usize) {
        let (source, kind) = self.pickup.unwrap();
        let c = &w.citizens[i];
        let (who, feet) = (c.id, c.cell_pos());
        let Some(pos) = source.contact(w, c.owner, feet) else { return interrupt_citizen_task(w, i, false) };
        if c.anim_state != AnimState::CarryPickup {
            work_supplies::face(&mut w.citizens[i], pos);
            w.citizens[i].set_anim(AnimState::CarryPickup, true);
            return;
        }
        if c.anim_time < w.resources.animal_work.pickup_seconds || *budget == 0 { return; }
        *budget -= 1;
        if let Source::Container(id, q) = source && !w.reserved_unit_in_box(c, id, kind, q) {
            return interrupt_citizen_task(w, i, false);
        }
        let mut goals = w.installation_stands(&w.furniture[idx]);
        goals.retain(|&g| w.topology.are_connected(feet, g));
        let path = if goals.contains(&feet) { Vec::new() }
            else if !goals.is_empty() && let Some(p) = find_path_to_any(&w.terrain, feet, &goals) { p }
            else { return interrupt_citizen_task(w, i, false) };
        let Some(item) = work_supplies::take_unit(w, source, kind, who) else { return interrupt_citizen_task(w, i, false) };
        let c = &mut w.citizens[i];
        crate::hauling::hold(c, item);
        self.pickup = None;
        c.task = CitizenTask::Activity(self);
        c.path = path.into();
        c.set_anim(AnimState::CarryIdle, true);
        w.events.push(SimEvent::ItemPickedUp { pos: c.pos });
    }
}
