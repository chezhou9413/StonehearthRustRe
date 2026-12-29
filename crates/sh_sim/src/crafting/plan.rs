use sh_assets::i18n as lang;
use std::collections::HashMap;
use serde::{Deserialize, Serialize};
use crate::blueprint_restock::MAX_BATCHES;
use crate::{CraftOrder, CraftOrderMode, GameWorld, JobId, ResolvedRecipe, ResourceId};

mod construction;
mod feed;
mod limits;
mod materials;
mod promises;
mod supplier;

//新单连同原料一起排队，旧工单只补足剩余批次所需的原料。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum CraftRequest {
    Queue { job: JobId, recipe_id: String, mode: CraftOrderMode },
    Supply { job: JobId, order_id: u32 },
    Build { site_id: u32, town: bool },
    Feed { pasture_id: u32 },
}

//玩家确认的单张工单只保留职业、稳定配方编号和制作目标。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlannedCraft {
    pub job: JobId,
    pub recipe_id: String,
    pub mode: CraftOrderMode,
    //同工坊为旧单补料时，材料排在该单之前。
    pub before: Option<u32>,
}

//保留可替代的原料编号，前往采集时按品种匹配，不依靠显示名猜测。
pub struct SupplyGap {
    pub name: String,
    pub count: u32,
    pub choices: Vec<ResourceId>,
    pub paused: Option<JobId>,
}

//预览按依赖顺序排列工单，同时列出仍需手动准备的原料和没有空位的工坊。
#[derive(Default)]
pub struct CraftPlan {
    pub orders: Vec<PlannedCraft>,
    pub missing: Vec<SupplyGap>,
    pub full: Vec<JobId>,
    pub linked: usize,
    pub sites: usize,
    pub feed_bags: u32,
    pub feed_missing: u32,
}

impl CraftPlan {
    //同名但要求不同材料的缺口分开显示，指定品质物品不开放普通采集入口。
    fn gap(&mut self, name: &str, count: u32, choices: &[ResourceId], paused: Option<JobId>) {
        if let Some(row) = self.missing.iter_mut().find(|r| r.name == name && r.choices == choices && r.paused == paused) {
            row.count = row.count.saturating_add(count);
        } else {
            self.missing.push(SupplyGap { name: name.to_owned(), count, choices: choices.to_vec(), paused });
        }
    }
}

//只在查看或提交计划时创建库存副本，不预订实物或干扰正在进行的制作。
struct Planner<'a> {
    world: &'a GameWorld,
    owner: u8,
    stock: Vec<u32>,
    reserves: crate::work_supplies::PlanInputs,
    ancestors: Vec<&'a ResolvedRecipe>,
    queues: limits::QueueBudget,
    promises: promises::Promises,
    waiting: HashMap<u32, (&'a ResolvedRecipe, Vec<u32>)>,
    supplying: Option<(JobId, u32)>,
    plan: CraftPlan,
}

impl<'a> Planner<'a> {
    //传入的库存已包含可用成品，只给未完成批次登记来源。
    fn new(world: &'a GameWorld, owner: u8, source: Option<u32>, mut stock: Vec<u32>) -> Self {
        let mut promises = promises::Promises::default();
        world.visit_planned_outputs(owner, source, false, |id, count, maker| {
            promises.add(&mut stock, id, maker, count);
        });
        Self {
            world, owner, stock, reserves: crate::work_supplies::PlanInputs::for_town(world, owner, source),
            ancestors: Vec::new(), promises,
            waiting: HashMap::new(), supplying: None, queues: limits::QueueBudget::new(world, owner),
            plan: CraftPlan::default(),
        }
    }

    //本次想做的配方可能也依赖指定原料，必须在旧单选择替代品之前登记。
    fn for_recipe(world: &'a GameWorld, owner: u8, stock: Vec<u32>, recipe: &ResolvedRecipe,
        batches: u32, source: Option<&CraftOrder>) -> Self {
        let excluded = source.map(|o| o.id);
        let mut planner = Self::new(world, owner, excluded, stock);
        planner.reserves.include(world, recipe, source, batches);
        planner.assign_orders(excluded);
        planner
    }

    //维持单的未来缺口只影响选料。认领预计产量时仍只扣定量和在制批次。
    fn assign_orders(&mut self, excluded: Option<u32>) {
        for job in JobId::crafters(&self.world.resources) {
            let queue = &self.world.workshops[job.index()];
            for order in queue.visible_orders(self.owner).filter(|o| Some(o.id) != excluded) {
                let remaining = queue.scheduled_batches(order);
                if remaining == 0 { continue; }
                let Some(recipe) = self.world.workshop_recipe(self.owner, job, &order.recipe_id) else { continue };
                let missing = self.claim(recipe, remaining, Some(order), Some(order.id));
                if missing.iter().any(|&n| n > 0) {
                    self.waiting.insert(order.id, (recipe, missing));
                }
            }
        }
    }

    //已排队的消费方记录依赖，玩家本次新选的目标直接作为追溯起点。
    fn claim(&mut self, recipe: &'a ResolvedRecipe, batches: u32, source: Option<&CraftOrder>, consumer: Option<u32>) -> Vec<u32> {
        self.world.claim_plan_inputs(self.owner, &recipe.ingredients, source, &mut self.stock, &mut self.reserves, batches,
            |kind, remaining| self.promises.claim(kind, remaining, consumer))
    }

    //只给本次实际用到的待产成品补料，不为无关工单自动追加订单。
    fn supply_linked(&mut self) {
        while self.plan.full.is_empty() {
            let Some(id) = self.promises.next() else { break };
            self.plan.linked += 1;
            if let Some((recipe, missing)) = self.waiting.remove(&id) {
                self.supplying = Some((recipe.job, id));
                self.expand(recipe, missing);
            }
        }
        self.supplying = None;
    }

    //跨工坊的材料在所属队列正常追加，同工坊的材料优先供给正在补料的工单。
    fn before(&self, job: JobId) -> Option<u32> {
        self.supplying.filter(|&(owner_job, _)| owner_job == job).map(|(_, id)| id)
    }

    //工单的插入位置参与预览校验，原工单换位后仍按编号定位。
    fn append(&mut self, recipe: &ResolvedRecipe, mode: CraftOrderMode) {
        let before = self.before(recipe.job);
        self.queues.append(&mut self.plan, recipe, mode, before);
    }

    //同一批次的副产物和超出需求的整批余量可供下一行或其他分支使用。
    fn take_surplus(&mut self, choices: &[ResourceId], mut need: u32) -> u32 {
        for id in choices {
            let available = &mut self.stock[id.0 as usize];
            let taken = need.min(*available);
            *available -= taken;
            if taken > 0 { self.promises.claim(*id, *available, None); }
            need -= taken;
            if need == 0 { break; }
        }
        need
    }

    //本层先分配全部已有原料，再展开还缺的分支，避免通用材料占用专用件。
    fn prepare(&mut self, recipe: &'a ResolvedRecipe, batches: u32, source: Option<&CraftOrder>) {
        let lacks = self.claim(recipe, batches, source, None);
        self.expand(recipe, lacks);
    }

    //新配方和既有订单缺口都按同一顺序展开，避免旧单的库存和已领材料被再次分配。
    fn expand(&mut self, recipe: &'a ResolvedRecipe, lacks: Vec<u32>) {
        self.ancestors.push(recipe);
        let mut manual = Vec::new();
        for (ing, missing) in recipe.ingredients.iter().zip(lacks) {
            if missing == 0 { continue; }
            let choices = ing.choices();
            let need = self.take_surplus(choices, missing);
            if need == 0 { continue; }
            let Some((child, item)) = supplier::choose(self, choices, need) else {
                manual.push((ing, need, None));
                continue;
            };
            if self.world.workshops[child.job.index()].paused_for(self.owner, false) {
                manual.push((ing, need, Some(child.job)));
                continue;
            }
            let count = child.batches_for(item, need);
            self.prepare(child, count, None);
            if !self.plan.full.is_empty() { break; }
            self.append(child, CraftOrderMode::Make(count));
            if !self.plan.full.is_empty() { break; }
            for &(kind, amount) in &child.produces {
                let n = &mut self.stock[kind.0 as usize];
                *n = n.saturating_add(amount.saturating_mul(count));
            }
            self.stock[item.0 as usize] -= need;
        }
        self.ancestors.pop();
        //后面一行的副产物也可能补足前面的缺口，但不能用尚未开工的本配方倒补自己的材料。
        for (ing, need, paused) in manual {
            let choices = ing.choices();
            let missing = self.take_surplus(choices, need);
            if missing > 0 { self.plan.gap(&ing.label, missing, choices, paused); }
        }
    }
}

impl GameWorld {
    //原料格按整单预分配后的余额估算，与提交计划共用库存、在途成品和已有工单的抵扣顺序。
    pub fn projected_shortages(&self, owner: u8, recipe: &ResolvedRecipe, source: Option<&CraftOrder>,
        stock: &crate::work_supplies::WorkshopStock, batches: u32) -> Vec<u32> {
        if self.waive_materials(owner, source) { return vec![0; recipe.ingredients.len()]; }
        let mut planner = Planner::for_recipe(self, owner, stock.including_transit(self).to_vec(), recipe, batches, source);
        planner.claim(recipe, batches, source, None)
    }

    //每次预览都按玩家所属城镇重新检查配方解锁、订单归属和剩余批数。
    pub fn craft_plan(&self, owner: u8, request: &CraftRequest) -> Result<CraftPlan, String> {
        let (recipe, mode, source) = match request {
            CraftRequest::Build { site_id, town } => return self.construction_plan(owner, *site_id, *town),
            CraftRequest::Feed { pasture_id } => return self.feed_plan(owner, *pasture_id),
            CraftRequest::Queue { job, recipe_id, mode } => {
                let (CraftOrderMode::Make(n) | CraftOrderMode::Maintain(n)) = mode;
                if !(1..=MAX_BATCHES).contains(n) { return Err(lang::tr("sim.crafting.number_productions_out_range").into()); }
                let recipe = self.workshop_recipe(owner, *job, recipe_id).ok_or(lang::tr("sim.crafting.recipe_longer_available"))?;
                (recipe, *mode, None)
            }
            CraftRequest::Supply { job, order_id } => {
                if self.workshops[job.index()].paused(owner) { return Err(lang::tr("sim.crafting.workshop_suspended_please_restore_finish").into()); }
                let order = self.workshops[job.index()].visible_orders(owner).find(|o| o.id == *order_id)
                    .ok_or(lang::tr("sim.crafting.original_work_order_completed_cancelled"))?;
                if self.workshops[job.index()].order_paused(order) {
                    return Err(lang::tr("sim.crafting.work_order_suspended_please_restore").into());
                }
                let recipe = self.workshop_recipe(owner, *job, &order.recipe_id).ok_or(lang::tr("sim.crafting.original_recipe_longer_available"))?;
                (recipe, order.mode, Some(order))
            }
        };
        //维持单只补足当前这一轮差额，未来库存下降时仍由原维持单触发制作。
        let batches = match mode {
            CraftOrderMode::Make(n) => n.saturating_sub(source.map_or(0, |o| o.completed)),
            CraftOrderMode::Maintain(n) => {
                if recipe.maintenance_yield() == 0 {
                    return Err(lang::tr("sim.crafting.net_increase_main_product_please").into());
                }
                super::Production::collect(self, owner).output(recipe).supply_batches(self, recipe, n, source)
            }
        };
        let mut stock = self.physical_stock(owner);
        self.add_incoming_products(owner, &mut stock);
        let mut planner = Planner::for_recipe(self, owner, stock, recipe, batches, source);
        planner.supplying = source.map(|o| (recipe.job, o.id));
        if !self.waive_materials(owner, source)
            && (source.is_some() || self.town(owner).preferences.auto_craft_recipe_dependencies) {
            if batches > 0 { planner.prepare(recipe, batches, source); }
            planner.supply_linked();
        }
        if source.is_none() && planner.plan.full.is_empty() {
            planner.append(recipe, mode);
        }
        Ok(planner.plan)
    }

    //只有房主城镇的新批次可以免原料，仍需工位、燃料、金币及正常制作时间。
    pub fn waive_materials(&self, owner: u8, order: Option<&CraftOrder>) -> bool {
        owner == 0 && (order.is_some_and(|o| o.materials_waived)
            || self.dev_free_craft && order.is_none_or(|o| o.supplies.is_empty() && o.claims.is_empty() && !o.on_bench()))
    }

    //普通制作与工地订货都由本城按当前库存和已排工单展开前置配方。
    pub(crate) fn queue_with_supplies(&mut self, owner: u8, job: JobId, recipe_id: String, mode: CraftOrderMode, front: bool) -> Result<(), String> {
        let mut plan = self.craft_plan(owner, &CraftRequest::Queue { job, recipe_id, mode })?;
        //以各工坊原来的首单为锚点，保留前置材料到成品的顺序。
        if front {
            for step in &mut plan.orders {
                step.before = self.workshops[step.job.index()].visible_orders(owner).next().map(|o| o.id);
            }
        }
        self.apply_craft_plan(owner, plan)
    }

    //手动确认的预览需要与当前缺口一致。
    pub(crate) fn confirm_craft_plan(&mut self, owner: u8, request: &CraftRequest, confirmed: &[PlannedCraft]) -> Result<(), String> {
        let plan = self.craft_plan(owner, request)?;
        if plan.full.is_empty() && (plan.orders.is_empty() || plan.orders != confirmed) {
            return Err(lang::tr("sim.crafting.additional_orders").into());
        }
        self.apply_craft_plan(owner, plan)
    }

    //整批校验后只写一次队列，同工坊的前置材料插在原工单前。
    pub(crate) fn apply_craft_plan(&mut self, owner: u8, plan: CraftPlan) -> Result<(), String> {
        if !plan.full.is_empty() { return Err(lang::tr("sim.crafting.s_enough_room_workshop_please").into()); }
        if !plan.orders.is_empty() { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        for step in plan.orders {
            let next = self.enqueue_craft_order(owner, step.job, step.recipe_id, step.mode);
            if let Some(order_id) = step.before {
                self.workshops[step.job.index()].place_at(owner, next, order_id);
            }
        }
        Ok(())
    }
}
