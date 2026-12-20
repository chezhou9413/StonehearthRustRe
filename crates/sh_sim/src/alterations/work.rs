use sh_assets::i18n as lang;
use super::{Alter, FailureCooldowns, GameWorld, IVec3, ResourceId, Site, interrupt_citizen_task};
use crate::{AnimState, CitizenTask, HeldTool, JobId, SimEvent, pathfinder::find_path_to_any,
    storage::ItemQuality, work_supplies::{self, Source}};
use serde::{Deserialize, Serialize};
use sh_assets::encounters::{alterations::Motion, devices::Device};

impl Site {
    //充满后只派施法者，拆解订单只接受玩家选中的那一种成品。
    fn inputs<'a>(self, w: &'a GameWorld, action: &'a Alter<ResourceId>) -> &'a [ResourceId] {
        if let Site::Fixture(idx) = self {
            let f = &w.furniture[idx];
            match &action.device {
                Some(Device::Weather { models, .. }) if f.charge as usize == models.len() => return &[],
                Some(Device::Recycler) => return f.recycling.as_slice(),
                _ => {}
            }
        }
        &action.inputs
    }
}

//材料领取前保留来源，开始施工后只保留剩余工时。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Work {
    pub(crate) id: u32,
    index: u16,
    pickup: Option<(Source, ResourceId)>,
    remaining: f32,
}

//未列出职业的普通动作由工人执行。
fn qualified(w: &GameWorld, i: usize, action: &Alter<ResourceId>) -> bool {
    let c = &w.citizens[i];
    if action.jobs.is_empty() { c.job == JobId::Worker }
    else { action.jobs.iter().any(|j| j == c.job.alias(&w.resources)) }
}

//导航只尝试与出发点连通的合法站位。
fn route(w: &GameWorld, start: IVec3, mut goals: Vec<IVec3>) -> Option<Vec<IVec3>> {
    if goals.contains(&start) { return Some(Vec::new()); }
    goals.retain(|&g| w.topology.are_connected(start, g));
    if goals.is_empty() { return None; }
    find_path_to_any(&w.terrain, start, &goals)
}

impl GameWorld {
    //只查本城显式发出的订单，未启用扩展时不扫描场景。
    pub(crate) fn dispatch_alteration(&mut self, i: usize, budget: &mut usize) -> bool {
        let c = &self.citizens[i];
        let pending = &self.town(c.owner).story.gm.alterations;
        if pending.is_empty() || *budget == 0 || c.carrying.is_some()
            || c.carrying_reserve.is_some() || c.working_for.is_some() { return false; }
        let (start, who) = (c.cell_pos(), c.id);
        let res = self.resources.clone();
        let mut choices = Vec::new();
        for (&id, &index) in pending {
            let action = &res.encounters.alterations.options[index as usize];
            if action.stop.as_ref().is_some_and(|s| *s != action.source)
                || !qualified(self, i, action) || self.cooldowns.is_cooling(FailureCooldowns::pack_id(24, id), self.tick_count) { continue; }
            let Some(site) = self.alteration_site(id, action.landscape) else { continue };
            if !site.available(self, c.owner, None, action) { continue; }
            choices.push(((start - site.position(self).floor().as_ivec3()).length_squared(), id, index, site));
        }
        choices.sort_unstable_by_key(|r| (r.0, r.1));
        for (_, id, index, site) in choices {
            if *budget == 0 { break; }
            *budget -= 1;
            let action = &res.encounters.alterations.options[index as usize];
            let goals = site.goals(self);
            let inputs = site.inputs(self, action);
            let plan = if inputs.is_empty() {
                route(self, start, goals).map(|p| (None, p))
            } else if goals.iter().any(|&g| self.topology.are_connected(start, g)) {
                if matches!(action.device, Some(Device::Recycler)) {
                    let selected = inputs[0];
                    work_supplies::route_public(self, i, selected)
                } else { work_supplies::route_to_source(self, i, |id| action.inputs.contains(&id)) }
                    .map(|(s, k, p)| (Some((s, k)), p))
            } else { None };
            let Some((pickup, path)) = plan else {
                self.cooldowns.mark_failed(FailureCooldowns::pack_id(24, id), self.tick_count);
                continue;
            };
            let count = if let Site::Fixture(idx) = site && self.furniture[idx].sculpture == Some(index)
                && let Some(s) = &action.sculpture { s.actions } else { action.actions };
            *site.worker(self) = Some(who);
            let c = &mut self.citizens[i];
            let seconds = match action.work {
                Motion::Mine => res.construction_rules().mine_duration,
                _ => c.fiddle_seconds(&res),
            };
            c.path = path.into();
            c.task = CitizenTask::Alter(Work { id, index, pickup, remaining: seconds * f32::from(count) });
            return true;
        }
        false
    }
}

impl Work {
    //箱柜内同批物品仍能分给其他工人。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        match self.pickup? { (Source::Container(id, q), k) => Some((id, k, q)), _ => None }
    }

    //施工信息使用物品自身的命令名称。
    pub(crate) fn label(self, res: &sh_assets::defs::ResourceCatalog) -> String {
        if self.pickup.is_some() { return lang::tr("sim.alterations.collection_materials").into(); }
        sh_assets::i18n::resolve_text(&res.encounters.alterations.options[self.index as usize].label)
    }

    //途中被打断时解开两端的预约，待处理的订单继续保留。
    pub(crate) fn release(self, w: &mut GameWorld, who: u32) {
        work_supplies::release_source(w, self.pickup, who);
        let action = &w.resources.encounters.alterations.options[self.index as usize];
        if let Some(site) = w.alteration_site(self.id, action.landscape) && *site.worker(w) == Some(who) {
            *site.worker(w) = None;
        }
    }

    //取货时再次确认容器中的布料尚未耗用，能到达工地后才实际扣除。
    fn collect(mut self, w: &mut GameWorld, i: usize, site: Site, budget: &mut usize) {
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
        let Some(path) = route(w, feet, site.goals(w)) else { return interrupt_citizen_task(w, i, false) };
        let Some(item) = work_supplies::take_unit(w, source, kind, who) else { return interrupt_citizen_task(w, i, false) };
        let c = &mut w.citizens[i];
        crate::hauling::hold(c, item);
        self.pickup = None;
        c.task = CitizenTask::Alter(self);
        c.path = path.into();
        c.set_anim(AnimState::CarryIdle, true);
        w.events.push(SimEvent::ItemPickedUp { pos: c.pos });
    }

    //动作结束时核对订单、材料、职业和站位。雕刻各轮结算独立。
    pub(crate) fn step(mut self, w: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
        let res = w.resources.clone();
        let action = &res.encounters.alterations.options[self.index as usize];
        let c = &w.citizens[i];
        let owner = c.owner;
        let Some(site) = w.alteration_site(self.id, action.landscape) else { return interrupt_citizen_task(w, i, false) };
        if w.alteration_order(owner, self.id) != Some(self.index) || !site.available(w, owner, Some(c.id), action)
            || !qualified(w, i, action) { return interrupt_citizen_task(w, i, false); }
        if self.pickup.is_some() { return self.collect(w, i, site, budget); }
        let inputs = site.inputs(w, action);
        let needs_item = !inputs.is_empty();
        let (anim, tool) = match action.work {
            Motion::Saw => (AnimState::Saw, Some(HeldTool::Saw)),
            Motion::Chisel => (AnimState::Chisel, Some(HeldTool::Chisel)),
            Motion::Mine => (AnimState::Work, Some(HeldTool::Pickaxe)),
            Motion::Strike => (AnimState::MeleeSwing, Some(HeldTool::Hammer)),
            Motion::LightFire => (AnimState::LightFire, None),
            Motion::Fiddle if !needs_item && matches!(action.device, Some(Device::Weather { .. })) => (AnimState::ClericCast, None),
            Motion::Fiddle | Motion::FiddleFrostfeast => (AnimState::Fiddle, None),
        };
        self.remaining -= dt * c.effective_work_speed(w);
        if (c.anim_state != anim || self.remaining <= 0.0) && !site.goals(w).contains(&c.cell_pos())
            || needs_item && c.carrying.is_none_or(|k| !inputs.contains(&k)) {
            return interrupt_citizen_task(w, i, false);
        }
        let pos = site.position(w);
        let c = &mut w.citizens[i];
        work_supplies::face(c, pos);
        c.set_anim(anim, false);
        c.held_tool = tool;
        if self.remaining > 0.0 { c.task = CitizenTask::Alter(self); return; }
        if needs_item { c.take_hand_cargo(); }
        c.held_tool = None;
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        *site.worker(w) = None;
        if let Some(effect) = action.effect_index { w.events.push(SimEvent::AlterEffect { pos, effect }); }
        if w.complete_alteration(owner, site, self.index, action) {
            w.town_mut(owner).story.gm.alterations.remove(&self.id);
        }
        w.rev_world_state = w.rev_world_state.wrapping_add(1);
    }
}
