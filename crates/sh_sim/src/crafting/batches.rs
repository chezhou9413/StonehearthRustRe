use sh_assets::i18n::ExpectText as _;
use super::{CraftOrder, CraftOrderMode, ResolvedRecipe, WorkshopQueue};
use crate::{GameWorld, JobId};

impl CraftOrder {
    //主单和并行批次分别持有材料、工位和未交付成品。
    pub(super) fn new(owner: u8, id: u32, recipe_id: String, mode: CraftOrderMode, parent_id: Option<u32>) -> Self {
        Self {
            owner, id, recipe_id, mode, paused: false, parent_id, completed: 0, progress: 0.0,
            batch_seconds: None, sealed: false, assigned_to: None, ingredient_wait: None, bench_id: None,
            claims: Vec::new(), supplies: Vec::new(), laid: 0, products: Vec::new(), reserve_supplies: Vec::new(), supply_cell: None,
        }
    }

    //已生成的成品计入库存，不再占用待生产的批次数。
    pub(crate) fn producing(&self) -> bool {
        self.products.is_empty() && (self.assigned_to.is_some() || self.on_bench())
    }

    //已放上工作台的原料不再随身携带，尚未领取的预约不算负重。
    pub(crate) fn carrying_inputs(&self) -> bool {
        self.laid < self.supplies.len() || (self.batch_seconds.is_none() && !self.reserve_supplies.is_empty())
    }

    //每次领料、放料或更换工位后按当前批次重新记录负重。
    pub(crate) fn craft_task(&self, job: JobId, workbench_pos: glam::Vec3) -> crate::CitizenTask {
        crate::CitizenTask::CraftWork {
            job, order_id: self.id, workbench_pos, carrying_inputs: self.carrying_inputs(),
            elapsed: 0.0, duration: 0.0,
        }
    }

    //同一叠成品可能包含多件物品。
    pub fn product_units(&self) -> u32 {
        self.products.iter().map(|item| u32::from(item.stacks_left)).sum()
    }
}

impl WorkshopQueue {
    //界面、队列容量和补单计划只统计玩家下的订单。
    pub fn visible_orders(&self, owner: u8) -> impl Iterator<Item = &CraftOrder> {
        self.orders.iter().filter(move |o| o.owner == owner && o.parent_id.is_none())
    }

    //工单编号全局唯一，同一工单的人员、原料和台面由主单和各并行批次共同持有。
    pub fn family(&self, root: u32) -> impl Iterator<Item = &CraftOrder> {
        self.orders.iter().filter(move |o| o.id == root || o.parent_id == Some(root))
    }

    //单张工单和整个工坊都能暂停，工坊暂停仅影响本城镇。
    pub fn order_paused(&self, root: &CraftOrder) -> bool {
        root.paused || self.paused(root.owner)
    }

    //未暂停的定量单承诺剩余批次。停工和维持单只保留已领料或已经上台的批次。
    pub fn scheduled_batches(&self, root: &CraftOrder) -> u32 {
        match root.mode {
            CraftOrderMode::Make(n) if !self.order_paused(root) => n.saturating_sub(root.completed),
            _ => self.family(root.id).filter(|o| o.producing()).count() as u32,
        }
    }

    //展示单批用料时优先选已开工的批次，避免把不同工位的材料合成一批。
    pub fn supply_batch(&self, root: u32) -> Option<&CraftOrder> {
        self.family(root).filter(|o| o.products.is_empty())
            .max_by_key(|o| (o.on_bench(), o.assigned_to.is_some(), o.supplies.len() + o.reserve_supplies.len()))
    }

    //在工位生成成品时登记产量，领取和交付阶段不再计次。
    pub(crate) fn record_completed(&mut self, index: usize) {
        let batch = &mut self.orders[index];
        batch.completed = batch.completed.saturating_add(1);
        if let Some(root) = batch.parent_id {
            let parent = self.orders.iter_mut().find(|o| o.id == root).expect_text("sim.crafting.missing_master_list_parallel_batch");
            parent.completed = parent.completed.saturating_add(1);
        }
    }

    //清空的并行批次归还名额，最后一件成品离开所有台面后才移除定量主单。
    pub(crate) fn retire(&mut self, id: u32) {
        let Some(row) = self.orders.iter().find(|o| o.id == id) else { return };
        if row.assigned_to.is_some() || row.on_bench() { return; }
        let root = if let Some(parent) = row.parent_id {
            self.remove(id);
            parent
        } else { id };
        if self.orders.iter().any(|o| o.parent_id == Some(root)) { return; }
        if self.orders.iter().any(|o| o.id == root && o.fulfilled() && o.assigned_to.is_none() && !o.on_bench()) {
            self.remove(root);
        }
    }
}

impl GameWorld {
    //只有验过原料和工位后才给新批次编号，批次与手动下单共用编号序列。
    pub(crate) fn start_parallel_batch(&mut self, job: JobId, root: u32) -> u32 {
        let q = &mut self.workshops[job.index()];
        let parent = q.orders.iter().find(|o| o.id == root).expect_text("sim.crafting.assignment_time_list_must_remain");
        let id = self.next_order_id;
        self.next_order_id += 1;
        q.orders.push(CraftOrder::new(parent.owner, id, parent.recipe_id.clone(), CraftOrderMode::Make(1), Some(root)));
        id
    }

    //定量单按本单批次派工，维持单按本城实际产物和已开工批次判断缺口。
    pub(crate) fn can_start_batch(&self, order: &CraftOrder, recipe: &ResolvedRecipe,
                                  production: &mut std::collections::HashMap<u8, super::Production>) -> bool {
        let q = &self.workshops[recipe.job.index()];
        if q.order_paused(order) { return false; }
        let pending = match order.mode {
            CraftOrderMode::Make(total) => {
                let left = total.saturating_sub(order.completed);
                if left == 0 { return false; }
                let running = q.family(order.id).filter(|o| o.producing()).count() as u32;
                left > running
            }
            CraftOrderMode::Maintain(target) => {
                let town = production.entry(order.owner).or_insert_with(|| super::Production::collect(self, order.owner));
                town.output(self, recipe).additional_batches(recipe, target) > 0
            }
        };
        if !pending { return false; }
        //一张工单无需派出超过可用设备总数的工匠。手工配方没有固定工位限制。
        if let Some(uri) = recipe.workshop_uri.as_deref() {
            let occupied = q.family(order.id).filter(|o| o.assigned_to.is_some() || o.on_bench()).count();
            if occupied > 0 && self.workshop_count(order.owner, uri) <= occupied { return false; }
        }
        true
    }
}
