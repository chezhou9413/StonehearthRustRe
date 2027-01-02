use sh_assets::i18n as lang;
use crate::{AnimState, CitizenTask, GameWorld, ResourceCatalog, ResourceId, ai::TaskUtilityBand,
    nav::FailureCooldowns, scheduler::interrupt_citizen_task, storage::ItemQuality,
    work_supplies::{self, Source}};
use serde::{Deserialize, Serialize};

//到达货源才开始动作，最后一步才消耗。中断只需撤销预约。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ConsumeNeed {
    slot: usize,
    supply: usize,
    item: ResourceId,
    source: Source,
    elapsed: u32,
}

impl GameWorld {
    //紧急和常规需求分别与进食、睡眠比较，缺货的紧急需求不阻塞常规需求。
    pub(crate) fn need_scores(&self, i: usize) -> [Option<f32>; 2] {
        let mut scores = [None; 2];
        let c = &self.citizens[i];
        for (slot, def) in self.resources.needs.iter().enumerate() {
            if def.supplies.is_empty() { continue; }
            let level = self.mod_need_level(c.id, slot);
            if level > def.threshold { continue; }
            let urgent = level <= def.critical;
            if self.cooldowns.is_cooling(FailureCooldowns::pack_id(15 + u8::from(urgent), c.id), self.tick_count) { continue; }
            scores[usize::from(urgent)] = Some(if urgent { TaskUtilityBand::EXHAUSTED_SLEEP } else { TaskUtilityBand::HUNGRY_MEAL });
        }
        scores
    }

    //按饮用偏好、保质期和距离选择可达货源。完整瓶装品按杯的效果参与比较。
    pub(crate) fn begin_mod_need(&mut self, i: usize, urgent: bool) -> bool {
        let c = &self.citizens[i];
        let (owner, who) = (c.owner, c.id);
        let Some(start) = self.departure_cell(i) else { return false; };
        let mut wanted = Vec::new();
        for (slot, def) in self.resources.needs.iter().enumerate() {
            let level = self.mod_need_level(who, slot);
            if level <= def.threshold && (level <= def.critical) == urgent {
                wanted.extend(def.supplies.iter().enumerate().map(|(index, &(kind, _))|
                    (kind, slot, (std::cmp::Reverse(self.meal_preference(c, kind)), index))));
            }
        }
        let mut best = None;
        let pours = &self.recipe_book.pours[self.player_kingdom(owner) as usize];
        let wanted_supply = |kind| {
            let serving = pours.get(&kind).map_or(kind, |p| p.0);
            wanted.iter().find(|row| row.0 == serving)
        };
        let mut consider = |offer: work_supplies::Offer| {
            let &(_, slot, supply) = wanted_supply(offer.kind).unwrap();
            let score = (slot, supply, offer.expiry_order, (offer.cell - start).length_squared(), offer.id());
            if best.as_ref().is_some_and(|(old, _, _, _)| *old <= score)
                || self.cooldowns.is_cooling(FailureCooldowns::pack_id(8, offer.id()), self.tick_count) { return false; }
            let mut goals = offer.stands(self);
            goals.retain(|p| self.topology.are_connected(start, *p));
            if !goals.is_empty() { best = Some((score, offer.source, offer.kind, goals)); }
            false
        };
        work_supplies::visit_sources(self, owner, false, |kind, _| wanted_supply(kind).is_some(), &mut consider);
        if !pours.is_empty() {
            self.open_drinks(owner, |kind| pours.contains_key(&kind) && wanted_supply(kind).is_some(), consider);
        }
        for (idx, item, food) in self.table_servings(owner, true) {
            let Some(&(_, slot, supply)) = wanted.iter().find(|row| row.0 == item) else { continue };
            let f = &self.furniture[idx];
            let score = (slot, supply, food.expiry_order(), (f.cell - start).length_squared(), f.id);
            if best.as_ref().is_some_and(|(old, _, _, _)| *old <= score)
                || self.cooldowns.is_cooling(FailureCooldowns::pack_id(8, f.id), self.tick_count) { continue; }
            let mut goals = self.installation_stands(f);
            goals.retain(|p| self.topology.are_connected(start, *p));
            if !goals.is_empty() { best = Some((score, Source::Container(f.id, f.quality), item, goals)); }
        }
        let Some(((slot, (_, supply), _, _, target), source, item, goals)) = best else {
            self.cooldowns.mark_failed(FailureCooldowns::pack_id(15 + u8::from(urgent), who), self.tick_count);
            return false;
        };
        let Some(path) = self.site_path(owner, start, &goals) else {
            self.cooldowns.mark_failed(FailureCooldowns::pack_id(8, target), self.tick_count);
            return false;
        };
        interrupt_citizen_task(self, i, false);
        crate::survival_tasks::drop_held_item_now(self, i);
        if let Source::Ground(id) = source {
            let Some(d) = self.dropped_items.by_id_mut(id).filter(|d| d.reserved_by.is_none()) else { return false; };
            d.reserved_by = Some(who);
        }
        self.citizens[i].path = path.into();
        self.citizens[i].task = CitizenTask::ConsumeNeed(ConsumeNeed {
            slot, supply, item, source, elapsed: 0,
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }
}

impl ConsumeNeed {
    //取用箱内货物与制作、搬运和其他居民共用逐件预约。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        self.source.box_pickup(self.item)
    }

    //任务名随实际选择的消耗品变化。
    pub(crate) fn label(self, resources: &ResourceCatalog) -> String {
        let verb = if self.elapsed == 0 { lang::tr("sim.mod_needs.go_fetch") } else { lang::tr("sim.mod_needs.use") };
        format!("{verb}{}", resources.get(self.item).display_name)
    }

    //地面物品直接持有锁，箱内预约在任务结束后自动失效。
    pub(crate) fn release(self, world: &mut GameWorld, id: u32) {
        work_supplies::release_source(world, Some((self.source, self.item)), id);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }

    //仅在接触和结算时复查取用位置。撤销、救援和失去货源都不会提前消耗。
    pub(crate) fn advance(self, world: &mut GameWorld, i: usize) {
        let c = &world.citizens[i];
        let (id, owner) = (c.id, c.owner);
        let def = &world.resources.needs[self.slot];
        let finished = self.elapsed + 1 >= def.consume_ticks;
        if world.town(owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
            || world.mod_need_level(id, self.slot) > def.threshold {
            interrupt_citizen_task(world, i, false);
            return;
        }
        if self.elapsed == 0 || finished {
            let Some(pos) = self.source.contact(world, owner, c.cell_pos()) else {
                interrupt_citizen_task(world, i, false);
                return;
            };
            if self.elapsed == 0 {
                work_supplies::face(&mut world.citizens[i], pos);
                world.citizens[i].set_anim(AnimState::EatGround, true);
            }
        }
        if !finished {
            world.citizens[i].task = CitizenTask::ConsumeNeed(Self { elapsed: self.elapsed + 1, ..self });
            return;
        }
        let (serving, restore) = def.supplies[self.supply];
        let pouring = world.recipe_book.pours[world.player_kingdom(owner) as usize].get(&self.item).copied();
        let pickup = self.box_pickup();
        let poured = pickup.and_then(|(v, kind, grade)| world.serve_one(owner, v, kind, grade).map(|_| grade));
        let quality = poured.or_else(|| {
            if let Some((_, count)) = pouring {
                return world.pour_drink(i, self.source, self.item, count);
            }
            if let Some((box_id, kind, grade)) = pickup
                && !world.reserved_unit_in_box(&world.citizens[i], box_id, kind, grade) { return None; }
            let item = work_supplies::take_unit(world, self.source, self.item, id)?;
            world.workshop_item_used(owner, self.item);
            Some(item.quality)
        });
        if let Some(quality) = quality {
            world.update_need(i, self.slot, restore.into(), Some(serving));
            world.finish_taste(i, serving, quality);
        }
        interrupt_citizen_task(world, i, false);
    }
}
