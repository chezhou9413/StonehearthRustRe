use sh_assets::i18n as lang;
use super::*;
use crate::{AnimState, CitizenTask, SimEvent, nav::FailureCooldowns, pathfinder::find_path_to_any,
    scheduler::interrupt_citizen_task, work_supplies::{self, Source}};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum Operation { Sow(usize), Clear, Tend(usize), Harvest(usize) }

//领种阶段持有货源预约，取货后只持有手中的实物。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PlanterWork {
    id: u32,
    operation: Operation,
    pickup: Option<(Source, ResourceId)>,
    remaining: f32,
}

impl Planter {
    //先遵从改种指令，再处理成熟和照料。未到等级的工人仍可清盆。
    fn task(&self, defs: &Planters, level: u8, now: u64) -> Option<Operation> {
        if self.selected != self.plant.as_ref().map(|p| p.crop) {
            return match self.selected {
                Some(n) => (level >= defs.crops[n].level).then_some(Operation::Sow(n)),
                None => Some(Operation::Clear),
            };
        }
        let plant = self.plant.as_ref()?;
        let crop = &defs.crops[plant.crop];
        if self.harvest && plant.stage + 1 == crop.stages.len() { return Some(Operation::Harvest(plant.crop)); }
        (self.tend && now >= plant.ready && level >= crop.level).then_some(Operation::Tend(plant.crop))
    }
}

//靠墙和悬挂的栽培盆复用安装时的站位。
fn route(w: &GameWorld, start: IVec3, idx: usize) -> Option<Vec<IVec3>> {
    let mut goals = w.installation_stands(&w.furniture[idx]);
    if goals.contains(&start) { return Some(Vec::new()); }
    goals.retain(|&g| w.topology.are_connected(start, g));
    if goals.is_empty() { return None; }
    find_path_to_any(&w.terrain, start, &goals)
}

impl GameWorld {
    //只为本职业搜索，已经占用、待拆除或短期内不可达的容器不参与竞选。
    pub(crate) fn dispatch_planter(&mut self, i: usize, budget: &mut usize) -> bool {
        let Some(defs) = &self.crops.planters else { return false };
        let c = &self.citizens[i];
        if *budget == 0 || c.job.alias(&self.resources) != defs.job || c.carrying.is_some()
            || c.carrying_reserve.is_some() { return false; }
        let (start, who, owner) = (c.cell_pos(), c.id, c.owner);
        let mut choices = Vec::new();
        for (idx, f) in self.furniture.iter().enumerate() {
            let Some(state) = &f.planter else { continue };
            if !f.built || f.owner != c.owner || f.should_restock || f.reserved_by.is_some()
                || self.dismantling_fixture(f) || self.fixture_relocating(f.id)
                || self.cooldowns.is_cooling(FailureCooldowns::pack_id(18, f.id), self.tick_count) { continue; }
            if let Some(op) = state.task(defs, c.job_level, self.tick_count) {
                let seed = if let Operation::Sow(n) = op {
                    let crop = &defs.crops[n];
                    if !self.can_select_planter_crop(c.owner, crop) { continue; }
                    crop.seed
                } else { None };
                choices.push(((start - f.cell).length_squared(), f.id, idx, op, seed));
            }
        }
        choices.sort_unstable_by_key(|r| (r.0, r.1));
        for (_, id, idx, operation, seed) in choices {
            if *budget == 0 { break; }
            *budget -= 1;
            let (pickup, path) = if let Some(kind) = seed {
                if !self.installation_stands(&self.furniture[idx]).into_iter().any(|g| self.topology.are_connected(start, g)) {
                    self.cooldowns.mark_failed(FailureCooldowns::pack_id(18, id), self.tick_count);
                    continue;
                }
                //种子品质参与整轮产物品质计算，同品质再优先取近处的一份。
                let Some((source, item, _, _, path)) = work_supplies::route_preferred(self, i, owner, None, false,
                    |id, quality| (id == kind).then_some(u16::MAX - quality as u16)) else {
                    self.cooldowns.mark_failed(FailureCooldowns::pack_id(18, id), self.tick_count);
                    continue;
                };
                (Some((source, item)), path)
            } else {
                let Some(path) = route(self, start, idx) else {
                    self.cooldowns.mark_failed(FailureCooldowns::pack_id(18, id), self.tick_count);
                    continue;
                };
                (None, path)
            };
            self.furniture[idx].reserved_by = Some(who);
            let c = &mut self.citizens[i];
            c.path = path.into();
            c.task = CitizenTask::Planter(PlanterWork { id, operation, pickup, remaining: c.fiddle_seconds(&self.resources) });
            return true;
        }
        false
    }
}

impl PlanterWork {
    //箱柜仍可把未预约的同类物资分给其他工人。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        if let Some((Source::Container(id, q), item)) = self.pickup { Some((id, item, q)) } else { None }
    }

    //居民详情随取货与实际操作切换。
    pub(crate) fn label(self) -> &'static str {
        if self.pickup.is_some() { return lang::tr("sim.planters.fetch_feeds"); }
        match self.operation {
            Operation::Sow(_) => lang::tr("sim.planters.plantation"), Operation::Clear => lang::tr("sim.planters.clean_up_flowerpot"),
            Operation::Tend(_) => lang::tr("sim.planters.look_after_plant"), Operation::Harvest(_) => lang::tr("sim.planters.plant_harvest"),
        }
    }

    //取消时只释放自己的预约，手中的实物由现有中断流程接管。
    pub(crate) fn release(self, w: &mut GameWorld, who: u32) {
        work_supplies::release_source(w, self.pickup, who);
        w.release_furniture(self.id, who);
    }

    //取种、抵达和动作结束都复核任务。改种或蜂群先一步授粉会取消旧操作。
    pub(crate) fn step(mut self, w: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
        let crops = w.crops.clone();
        let Some(defs) = &crops.planters else { return interrupt_citizen_task(w, i, false) };
        let c = &w.citizens[i];
        let (who, owner, feet) = (c.id, c.owner, c.cell_pos());
        let Some(idx) = w.furniture.iter().position(|f| f.id == self.id && f.reserved_by == Some(who)
            && f.built && !f.should_restock && f.owner == owner && !w.dismantling_fixture(f)
            && !w.fixture_relocating(f.id) && f.planter.as_ref().and_then(|s|
                s.task(defs, c.job_level, w.tick_count)) == Some(self.operation))
            else { return interrupt_citizen_task(w, i, false) };
        if let Some((source, kind)) = self.pickup {
            let Some(pos) = source.contact(w, owner, feet) else { return interrupt_citizen_task(w, i, false) };
            if c.anim_state != AnimState::CarryPickup {
                work_supplies::face(&mut w.citizens[i], pos);
                w.citizens[i].set_anim(AnimState::CarryPickup, true);
                return;
            }
            if c.anim_time < w.resources.animal_work.pickup_seconds || *budget == 0 { return; }
            *budget -= 1;
            if let Source::Container(id, grade) = source && !w.reserved_unit_in_box(c, id, kind, grade) {
                return interrupt_citizen_task(w, i, false);
            }
            let Some(path) = route(w, feet, idx) else { return interrupt_citizen_task(w, i, false) };
            let Some(seed) = work_supplies::take_unit(w, source, kind, who) else { return interrupt_citizen_task(w, i, false) };
            let c = &mut w.citizens[i];
            crate::hauling::hold(c, seed);
            self.pickup = None;
            c.task = CitizenTask::Planter(self);
            c.path = path.into();
            c.set_anim(AnimState::CarryIdle, true);
            w.events.push(SimEvent::ItemPickedUp { pos: c.pos });
            return;
        }
        if !w.installation_stands(&w.furniture[idx]).contains(&feet)
            || matches!(self.operation, Operation::Sow(n) if defs.crops[n].seed != c.carrying
                || !w.can_select_planter_crop(owner, &defs.crops[n])) {
            return interrupt_citizen_task(w, i, false);
        }
        let c = &mut w.citizens[i];
        work_supplies::face(c, w.furniture[idx].pos);
        c.set_anim(AnimState::Fiddle, c.anim_state != AnimState::Fiddle);
        self.remaining -= dt;
        if self.remaining > 0.0 { c.task = CitizenTask::Planter(self); return; }
        self.complete(w, i, idx, defs);
        w.furniture[idx].reserved_by = None;
        let c = &mut w.citizens[i];
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        w.rev_world_state = w.rev_world_state.wrapping_add(1);
    }

    //每次完工只消耗一枚种子，经验按植株等级的平方根调整。
    fn complete(self, w: &mut GameWorld, i: usize, idx: usize, defs: &Planters) {
        let f = &mut w.furniture[idx];
        let (owner, cell, pot) = (f.owner, f.cell, &defs.pots[&f.uri]);
        let mut s = f.planter.take().unwrap();
        let mut out = Vec::new();
        let (action, level) = match self.operation {
            Operation::Sow(n) => {
                let quality = w.citizens[i].take_hand_cargo().map_or(1.0, |v| v.quality as u8 as f32);
                let mut plant = Plant::new(w, owner, defs, n, quality);
                let crop = &defs.crops[n];
                plant.chances = w.category_quality_chances(&w.citizens[i], crop.level, crop.quality_scale.as_deref());
                s.plant = Some(plant);
                out.append(&mut s.stored);
                w.ledger.mark_dirty();
                ("plant_planter", defs.crops[n].level)
            }
            Operation::Clear => {
                let plant = s.plant.take().unwrap();
                out.append(&mut s.stored);
                ("clear_planter", defs.crops[plant.crop].level)
            }
            Operation::Tend(n) => {
                let plant = s.plant.as_mut().unwrap();
                let crop = &defs.crops[n];
                let amount = w.job_benefits(&w.citizens[i]).planter_tend;
                plant.tend(w.tick_count, defs, amount);
                if let Some(aura) = &defs.aura {
                    if plant.aura_until <= w.tick_count { plant.aura_next = w.tick_count + u64::from(aura.interval); }
                    plant.aura_until = w.tick_count + u64::from(aura.duration);
                }
                let c = &w.citizens[i];
                plant.chances = w.category_quality_chances(c, crop.level, crop.quality_scale.as_deref());
                let point = sh_assets::native::Point::PlanterTended;
                if !w.resources.native.hooks(point).is_empty() {
                    w.mod_state.notices.push(crate::mod_combat::Notice {
                        point, subject: crop.key.clone(), actor: c.id, owner, pos: w.furniture[idx].pos.to_array(),
                        input: plant.quality.into(),
                        args: [w.furniture[idx].id.into(), crop.level.into(), amount.into(), c.job_level.into()],
                    });
                }
                ("tend_planter", crop.level)
            }
            Operation::Harvest(n) => {
                let d = &defs.crops[n];
                let plant = s.plant.as_mut().unwrap();
                let item = if s.whole { d.plant.unwrap_or(d.item) } else { d.item };
                //一次采收共用品质，每份主产物分别抽取附加产物。
                let quality = plant.product_quality(w);
                for _ in 0..pot.yield_count {
                    out.push((item, quality));
                    if let Some(loot) = &d.extra { out.extend(w.draw_owned_loot(owner, cell, loot).0); }
                }
                out.append(&mut s.stored);
                plant.stage = d.regrow;
                plant.quality = (plant.quality + plant.seed_quality) * 0.5;
                plant.schedule(w, owner, d);
                ("harvest_planter", d.level)
            }
        };
        w.furniture[idx].planter = Some(s);
        if action == "tend_planter" { w.record_stat(i, "job_activities/herbalist_planters", 1); }
        if !out.is_empty() { w.drop_gathered_items(owner, cell, out); }
        if let Some(&xp) = w.job_definition(owner, w.citizens[i].job).and_then(|d| d.xp_rewards.get(action)) {
            w.award_experience(i, xp as f32 * (level as f32).sqrt(), true);
        }
    }
}
