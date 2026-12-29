use std::collections::HashSet;

use glam::{IVec2, IVec3};

use crate::nav::FailureCooldowns;
use crate::scheduler::{adjacent_or_self_cells, interrupt_citizen_task};
use crate::{AnimState, CitizenTask, GameWorld};

impl GameWorld {
    //预览和房主执行指令时都按楼层、归属和当前预约筛选。
    fn clear_candidates(&self, owner: u8, a: IVec2, b: IVec2, floor_y: i32) -> (Vec<usize>, Vec<usize>) {
        let (min, max) = (a.min(b), a.max(b));
        let inside = |cell: IVec3| cell.y == floor_y && (min.x..=max.x).contains(&cell.x)
            && (min.y..=max.y).contains(&cell.z);
        let nodes = self.harvest_nodes.iter().enumerate().filter_map(|(i, node)| {
            (inside(node.cell) && !node.uproot && !node.clear_permanently && node.can_clear(owner)).then_some(i)
        }).collect();
        let items = self.dropped_items.iter().enumerate().filter_map(|(i, item)| {
            if !inside(item.cell) || item.reserved_by.is_some() || self.drop_owner(item) != Some(owner)
                || item.loot_requested_by.is_some_and(|player| player != owner) { return None; }
            if let Some(index) = item.stored_slot {
                let slot = &self.stockpile_slots[index];
                if slot.occupied_by != Some(item.id) || slot.reserved_by.is_some() { return None; }
            }
            Some(i)
        }).collect();
        (nodes, items)
    }

    //确认框保留实物编号，等待确认时搬来的其他物品不参与本次清除。
    pub fn clear_targets(&self, owner: u8, a: IVec2, b: IVec2, floor_y: i32) -> Vec<u32> {
        let (nodes, items) = self.clear_candidates(owner, a, b, floor_y);
        nodes.into_iter().map(|i| self.harvest_nodes[i].id)
            .chain(items.into_iter().map(|i| self.dropped_items[i].id)).collect()
    }

    //植物沿用采集任务，堆场实物保留原货位直到工人完工。
    pub(crate) fn clear_items_rect(&mut self, owner: u8, a: IVec2, b: IVec2, floor_y: i32, targets: Vec<u32>) {
        let selected: HashSet<_> = targets.into_iter().collect();
        let (nodes, items) = self.clear_candidates(owner, a, b, floor_y);
        for i in nodes {
            if selected.contains(&self.harvest_nodes[i].id) { self.mark_for_clearing(i, owner); }
        }
        let mut marked = 0;
        for i in items {
            let item = &mut self.dropped_items[i];
            if !selected.contains(&item.id) { continue; }
            item.clear_requested_by = Some(owner);
            item.reserved_by = Some(item.id);
            if let Some(cargo) = self.spatial.cargo.get_mut() { cargo.clearing.insert(item.id, i); }
            marked += 1;
        }
        if marked > 0 {
            self.labor_requests[owner as usize].clear += marked;
            self.spatial.layout.items += 1;
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //先撤销实物上的清除指令，再让正在赶路或工作的居民停手。
    pub(crate) fn cancel_item_clearing(&mut self, owner: Option<u8>, inside: impl Fn(IVec3) -> bool) -> usize {
        let cancelled: Vec<_> = self.ground_cargo().clearing.values().copied().filter(|&i| {
            let item = &self.dropped_items[i];
            (owner.is_none() || item.clear_requested_by == owner) && inside(item.cell)
        }).collect();
        if cancelled.is_empty() { return 0; }
        let mut workers = HashSet::new();
        for &i in &cancelled {
            let item = &mut self.dropped_items[i];
            item.clear_requested_by = None;
            if let Some(id) = item.reserved_by.take() && id != item.id { workers.insert(id); }
            self.spatial.cargo.get_mut().unwrap().clearing.remove(&item.id);
            if item.stored_slot.is_none() && let Some(owner) = self.haul_owner(&self.dropped_items[i]) { self.request_hauling(owner); }
        }
        for i in 0..self.citizens.len() {
            if workers.contains(&self.citizens[i].id) && matches!(self.citizens[i].task, CitizenTask::ClearItem { .. }) {
                interrupt_citizen_task(self, i, false);
            }
        }
        self.spatial.layout.items += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        cancelled.len()
    }
}

//清除时站在物品相邻的可达格，不能站在物品中心或隔层操作。
fn stands(world: &GameWorld, cell: IVec3) -> Vec<IVec3> {
    let mut cells = adjacent_or_self_cells(&world.terrain, cell);
    cells.retain(|&p| p != cell);
    cells
}

//只访问已标记的实物，先找到可达站位再预约目标。
pub(crate) fn pick(world: &GameWorld, owner: u8, start: IVec3) -> Option<(usize, Vec<IVec3>)> {
    let mut best = None;
    let mut nearest = i32::MAX;
    for &i in world.ground_cargo().clearing.values() {
        let item = &world.dropped_items[i];
        if item.clear_requested_by != Some(owner) || item.reserved_by != Some(item.id) { continue; }
        let distance = (start - item.cell).length_squared();
        if distance >= nearest || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, item.id), world.tick_count) { continue; }
        let goals = stands(world, item.cell);
        if world.topology.any_connected(start, &goals) {
            nearest = distance;
            best = Some((i, goals));
        }
    }
    best
}

//临时中断只退回工人的预约，物品仍等待清除。
pub(crate) fn release(world: &mut GameWorld, id: u32, worker: u32, failed: bool) {
    let Some(&i) = world.ground_cargo().clearing.get(&id) else { return };
    let item = &mut world.dropped_items[i];
    if item.reserved_by != Some(worker) { return; }
    item.reserved_by = Some(id);
    if failed { world.cooldowns.mark_failed(FailureCooldowns::pack_id(2, id), world.tick_count); }
}

//到达和完工时复核站位，工作动作结束才释放货位并通知工坊。
pub(crate) fn advance(world: &mut GameWorld, i: usize, item_id: u32, elapsed: f32, dt: f32) {
    let worker = &world.citizens[i];
    let Some(&index) = world.ground_cargo().clearing.get(&item_id) else {
        return interrupt_citizen_task(world, i, false);
    };
    let item = &world.dropped_items[index];
    let rules = world.resources.construction_rules();
    let now = elapsed + dt * worker.effective_work_speed(world);
    let done = now >= rules.duration;
    if item.reserved_by != Some(worker.id) || item.clear_requested_by != Some(worker.work_player())
        || (elapsed == 0.0 || done) && !stands(world, item.cell).contains(&worker.cell_pos()) {
        return interrupt_citizen_task(world, i, false);
    }
    let worker = &mut world.citizens[i];
    let dir = item.pos - worker.pos;
    worker.yaw = dir.x.atan2(dir.z);
    worker.held_tool = Some(crate::HeldTool::Hammer);
    worker.set_anim(AnimState::Work, false);
    worker.anim_time = now * rules.speed;
    if !done {
        worker.task = CitizenTask::ClearItem { item_id, elapsed: now };
        return;
    }
    world.withdraw_lot(crate::shop::StoredLot::Ground(index), 1);
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    interrupt_citizen_task(world, i, false);
}
