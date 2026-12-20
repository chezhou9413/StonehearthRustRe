use sh_assets::i18n::ExpectText as _;
use crate::{CitizenTask, GameWorld, scheduler::interrupt_citizen_task, work_supplies::visit_sources};
use sh_assets::native::{Point, abi};

mod activity;
mod dispatch;
pub(crate) use dispatch::Dispatch;
pub use activity::ModActivity;

//状态码由 Rust 和 C SDK 共用，界面可以按具体原因显示禁用提示。
#[derive(Clone, Copy)]
#[repr(i64)]
pub enum WorkIssue {
    Unavailable = abi::WORK_UNAVAILABLE,
    Role = abi::WORK_ROLE,
    NoStation = abi::WORK_NO_STATION,
    Busy = abi::WORK_BUSY,
    Blocked = abi::WORK_BLOCKED,
    MissingInput = abi::WORK_MISSING_INPUT,
    Manual = abi::WORK_MANUAL,
    Disabled = abi::WORK_DISABLED,
    OffShift = abi::WORK_OFF_SHIFT,
    Cooldown = abi::WORK_COOLDOWN,
    Limit = abi::WORK_LIMIT,
    Satisfied = abi::WORK_SATISFIED,
    Condition = abi::WORK_CONDITION,
    MissingFuel = abi::WORK_MISSING_FUEL,
}

impl GameWorld {
    //预览只做连通区和库存检查。实际寻路由调度器按每步预算执行。
    pub fn plan_mod_work(&self, owner: u8, id: u32, slot: usize, pending: &[u32], target: Option<u32>) -> Result<Option<u32>, WorkIssue> {
        let i = self.citizens.iter().position(|c| c.owner == owner && c.id == id).ok_or(WorkIssue::Unavailable)?;
        self.plan_work_for(i, slot, pending, target)
    }

    //调度器已持有居民下标，与手动命令共用准入、工位和物资校验。
    fn plan_work_for(&self, i: usize, slot: usize, pending: &[u32], target: Option<u32>) -> Result<Option<u32>, WorkIssue> {
        let c = &self.citizens[i];
        let (owner, id) = (c.owner, c.id);
        let hook = self.resources.native.hooks(Point::Work).get(slot).ok_or(WorkIssue::Unavailable)?;
        let def = &hook.def;
        if (!def.subject.is_empty() && c.job.alias(&self.resources) != def.subject)
            || c.job_level < def.work.as_ref().unwrap().min_level { return Err(WorkIssue::Role); }
        if !matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
            || c.is_incapacitated() || !c.work_orders.job || c.working_for.is_some() || c.promotion_order.is_some()
            || c.conversation.is_some() || c.carrying.is_some() || c.carrying_reserve.is_some()
            || !c.backpack.is_empty() || !c.craft_pack.is_empty() || self.town(owner).town_alert
            || !self.town(owner).work_enabled.job || self.campaigns.titan.snared(id) || self.on_expedition(c) { return Err(WorkIssue::Unavailable); }
        let plan = &self.resources.mod_work[slot];
        let start = self.departure_cell(i).ok_or(WorkIssue::Blocked)?;
        if target.is_some() && plan.station.is_none() { return Err(WorkIssue::NoStation); }
        let station = plan.station.map(|_| self.mod_station(owner, slot, start, pending, target)).transpose()?;
        if !plan.inputs.is_empty() {
            //一次遍历货源，区分库存不足和材料全部在不可达区域。
            let mut wanted = plan.inputs.clone();
            let mut reachable = wanted.clone();
            visit_sources(self, owner, false, |_, _| true, |offer| {
                let Some(row) = wanted.iter().position(|(item, _)| *item == offer.kind) else { return false; };
                wanted[row].1 = wanted[row].1.saturating_sub(offer.units);
                if reachable[row].1 > 0 && self.topology.any_connected(start, &offer.stands(self)) {
                    reachable[row].1 = reachable[row].1.saturating_sub(offer.units);
                    return reachable.iter().all(|(_, n)| *n == 0);
                }
                false
            });
            if wanted.iter().any(|(_, n)| *n > 0) { return Err(WorkIssue::MissingInput); }
            if reachable.iter().any(|(_, n)| *n > 0) { return Err(WorkIssue::Blocked); }
        }
        Ok(station)
    }

    //仅允许操作本人、同一工作且尚未进入完工结算的任务。
    pub fn can_cancel_mod_work(&self, owner: u8, id: u32, slot: usize) -> bool {
        self.citizens.iter().any(|c| c.owner == owner && c.id == id
            && matches!(c.task, CitizenTask::ModWork { slot: s, remaining, .. } if s == slot && remaining > 0))
    }

    //命令提交时锁定预览选中的同一台设备。起身后记录徒手工作的返回点。
    pub fn set_mod_work(&mut self, owner: u8, id: u32, slot: usize, cancel: bool, station: Option<u32>) {
        let Some(i) = self.citizens.iter().position(|c| c.id == id && c.owner == owner) else { return };
        if cancel { interrupt_citizen_task(self, i, false); }
        else { self.start_mod_work(i, slot, station, false); }
    }

    //锁定本轮挑中的设备，自动与手动工作共用后续的交付与结算流程。
    fn start_mod_work(&mut self, i: usize, slot: usize, station: Option<u32>, automatic: bool) {
        let id = self.citizens[i].id;
        interrupt_citizen_task(self, i, false);
        let mut anchor = self.citizens[i].cell_pos();
        if let Some(bench) = station {
            let f = self.furniture.iter_mut().find(|f| f.id == bench).unwrap();
            f.reserved_by = Some(id);
            anchor = f.cell;
        }
        let work = self.resources.native.hooks(Point::Work)[slot].def.work.as_ref().unwrap();
        let mut activity = ModActivity::new(station, anchor, automatic);
        let remaining = activity.ticks(work);
        if station.is_none() && self.resources.mod_work[slot].inputs.is_empty() {
            activity.begin(&mut self.citizens[i], activity.animation(work));
        }
        self.citizens[i].task = CitizenTask::ModWork { slot, remaining, activity };
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //延迟派发的完工消息只能结算仍在等待的原任务。
    pub fn pending_mod_work(&self, owner: u8, id: u32, slot: usize) -> Option<ModActivity> {
        let c = self.citizens.iter().find(|c| c.id == id && c.owner == owner)?;
        match c.task {
            CitizenTask::ModWork { slot: s, remaining: 0, activity } if s == slot => Some(activity),
            _ => None,
        }
    }

    //分支只改变等待中的同一份任务。每一步至少持续一个固定步。
    pub fn continue_mod_work(&mut self, owner: u8, id: u32, slot: usize, next: usize, point: Option<glam::IVec3>) {
        let Some(mut activity) = self.pending_mod_work(owner, id, slot) else { return };
        let work = self.resources.native.hooks(Point::Work)[slot].def.work.as_ref().unwrap();
        let c = self.citizens.iter_mut().find(|c| c.id == id && c.owner == owner).unwrap();
        activity.switch(c, work, next, point);
        c.task = CitizenTask::ModWork { slot, remaining: activity.ticks(work), activity };
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //行走目标来自模组输入，先检查地图边界和连通性，寻路仍由正式调度器执行。
    pub fn mod_work_destination(&self, id: u32, cell: glam::IVec3) -> bool {
        self.terrain.in_bounds(cell.x, cell.y, cell.z) && self.terrain.is_walkable(cell.x, cell.y, cell.z)
            && self.citizens.iter().find(|c| c.id == id).is_some_and(|c| self.topology.are_connected(c.cell_pos(), cell))
    }

    //原料仍留在工作台时统一生成本批成品。空产出的纯行为工作不触发制作事件。
    pub fn make_mod_products(&mut self, owner: u8, actor: u32, extra: &[(crate::ResourceId, u32)]) {
        let Some(i) = self.citizens.iter().position(|c| c.owner == owner && c.id == actor) else { return };
        let c = &self.citizens[i];
        let CitizenTask::ModWork { slot, activity, remaining: 0 } = c.task else { return };
        let resources = self.resources.clone();
        let outputs = &resources.mod_work[slot].outputs;
        if outputs.is_empty() && extra.is_empty() { return; }
        let level = c.job_level;
        let job = c.job;
        let at = activity.station.and_then(|id| self.furniture.iter().find(|f| f.id == id))
            .map_or(c.pos + glam::Vec3::Y, |f| f.work_surface(&resources));
        let min = resources.native.hooks(Point::Work)[slot].def.work.as_ref().unwrap().min_level;
        let items = self.make_craft_items(i, min, None, outputs.iter().chain(extra).copied());
        let cells = crate::scheduler::drop_cells(self, activity.anchor, items.len(), None);
        let feet = self.citizens[i].cell_pos();
        for (index, item) in items.into_iter().enumerate() {
            let cell = cells.get(index).copied().unwrap_or(feet);
            let kind = item.resource_id();
            let j = crate::scheduler::place_owned_resource(self, kind, cell, None, Some(owner));
            let drop = &mut self.dropped_items[j];
            drop.quality = item.quality;
            drop.maker = item.maker;
            drop.component_id = item.component_id.or(drop.component_id);
            drop.food = item.food;
            if resources.get(kind).meta.equipment.is_some() { self.equipment_dirty = true; }
            let product = Some((drop.component_id.map_or(drop.id, |id| id.get()), kind));
            self.events.push(crate::SimEvent::ItemCrafted { pos: at, job, owner, citizen_id: actor, level, product });
        }
    }

    //成功才消耗工作点暂存的材料。失败时沿用中断流程原样退料。
    pub fn finish_mod_work(&mut self, owner: u8, id: u32, slot: usize, success: bool) {
        let Some(activity) = self.pending_mod_work(owner, id, slot) else { return };
        let i = self.citizens.iter().position(|c| c.id == id && c.owner == owner).unwrap();
        let plan = &self.resources.mod_work[slot];
        if success && let Some(kind) = plan.load_gizmo {
            let station = activity.station.expect_text("sim.mod_work.loading_must_made_reservation");
            let Some(f) = self.furniture.iter_mut().find(|f| f.id == station && f.owner == owner
                && f.built && f.reserved_by == Some(id) && self.resources.find(&f.uri) == plan.station)
            else {
                interrupt_citizen_task(self, i, false);
                return;
            };
            f.change_gizmo(self.resources.get(kind));
        }
        if success { self.burn_station_fuel(activity.station); }
        if success && let Some(items) = self.mod_state.work_inputs.remove(&id) {
            for item in items { self.workshop_item_used(owner, item.resource_id()); }
        }
        interrupt_citizen_task(self, i, false);
    }
}
