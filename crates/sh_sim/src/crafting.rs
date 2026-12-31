use sh_assets::i18n as lang;
mod book;
mod batches;
mod maintenance;
mod plan;
mod quantities;
pub use book::RecipeBook;
pub(crate) use maintenance::Production;
pub use maintenance::OutputStock;
pub use plan::{CraftPlan, CraftRequest, PlannedCraft, SupplyGap};


use sh_assets::defs::{ResourceCatalog, ResourceId};
use sh_assets::vanilla::recipes::{RecipeCatalog, RecipeId, RecipeIngredientMatcher, VanillaRecipeDef};

use crate::jobs::JobId;
use crate::storage::ItemQuality;

//工坊配方分类（对应 show_team_workshop 左侧折叠栏）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RecipeCategory {
    Tools,
    Workbenches,
    Refined,
    Furniture,
    Equipment,
    Food,
}

impl RecipeCategory {
    pub const ALL: [RecipeCategory; 6] = [
        RecipeCategory::Tools,
        RecipeCategory::Workbenches,
        RecipeCategory::Refined,
        RecipeCategory::Furniture,
        RecipeCategory::Equipment,
        RecipeCategory::Food,
    ];

    pub fn label(self) -> &'static str {
        match self {
            RecipeCategory::Tools => lang::tr("sim.crafting.tools_conversions"),
            RecipeCategory::Workbenches => lang::tr("sim.crafting.workstations_facilities"),
            RecipeCategory::Refined => lang::tr("sim.crafting.refined_materials"),
            RecipeCategory::Furniture => lang::tr("sim.crafting.furniture_decorations"),
            RecipeCategory::Equipment => lang::tr("sim.crafting.weapons_defence_equipment"),
            RecipeCategory::Food => lang::tr("sim.crafting.cuisine_pharmacists"),
        }
    }
}

// 工坊单条排队指令模式（定量制作 / 维持库存）
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CraftOrderMode {
    Make(u32),
    Maintain(u32),
}

impl CraftOrderMode {
    //并行批次和主单的归类以主单模式为准。
    pub fn is_maintain(self) -> bool { matches!(self, Self::Maintain(_)) }
}

//缺料或找不到通路时先保留已领材料，超时退料后再定时重新派工。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) enum IngredientWait {
    Searching { retry: u64, deadline: u64 },
    //工匠已备齐原料，在设备空闲或重新检查通路时继续。
    Bench { retry: u64 },
    Deferred { until: u64 },
    //本轮找料失败，先让队列中其余能开工的订单通过。
    Stuck,
    //原料已放齐，工位自行加工。存档保留抽取后的时间，读档无需重新计时。
    Processing { stage: usize, started: u64, until: u64, factor: f32, frozen: Option<u64> },
    //未派单的缺料提示不占用工作台，也不阻止其他工匠接单。
    Missing { deadline: u64 },
}

//工坊单条排队订单。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CraftOrder {
    pub owner: u8,
    pub id: u32,
    //额外并行批次只占工位，不占玩家的订单栏位。主单记录全部批次的累计产量。
    pub(crate) parent_id: Option<u32>,
    pub recipe_id: String,
    pub mode: CraftOrderMode,
    //只在主单上记录。暂停后不再派新批次，已经接手的工匠可以收尾。
    pub paused: bool,
    pub completed: u32,
    pub progress: f32,
    //本批首次开工时确定的总时长。中断、交接和读档都沿用该工时。
    pub batch_seconds: Option<f32>,
    //投料完成至实际收尾前原料封存在设备里，取消时按原有到期日退料。
    pub(crate) sealed: bool,
    //免料仅在尚未领取原料时确定，暂停或转交工作不改变这一批。
    #[serde(default)]
    pub materials_waived: bool,
    pub assigned_to: Option<u32>,
    pub(crate) ingredient_wait: Option<IngredientWait>,
    //备齐原料后才预约工位，同一台面上已有的批次保留工位编号。
    pub bench_id: Option<u32>,
    //直接在设备上安排的单批订单，领料中断时也保留玩家选择的设备。
    #[serde(default)]
    pub requested_bench: Option<u32>,
    //单批制作并放置的目的蓝图，出货时锁定其中一件成品。
    #[serde(default)]
    pub installation: Option<u32>,
    //尚未领走的原料按批次保留货源，领取后才进入备料包。
    pub(crate) claims: Vec<crate::work_supplies::IngredientClaim>,
    //按配方行保管备料。开工前由工匠携带，开工后留在工作台。
    pub supplies: Vec<(usize, crate::storage::CarriedItem)>,
    //按取料顺序放到台面，成品生成后不再保留原料。
    pub laid: usize,
    pub products: Vec<crate::storage::CarriedItem>,
    //临时工位占用的地格或固定设备旁的退料位置。
    pub supply_cell: Option<glam::IVec3>,
}

impl ironvoxel::maps::Entity for CraftOrder {
    //持久编号独立于当前行号和所属城镇。
    fn entity_id(&self) -> u64 { u64::from(self.id) }
}

impl CraftOrder {
    //已落料的工位和投料前的指定设备都不能让其他订单占用。
    pub fn station(&self) -> Option<u32> {
        self.bench_id.or(self.requested_bench)
    }

    //实际占用工位的起止时刻，供派工、倒计时和进度展示使用。
    pub fn unattended_period(&self) -> Option<(u64, u64)> {
        match self.ingredient_wait {
            Some(IngredientWait::Processing { started, until, .. }) => Some((started, until)),
            _ => None,
        }
    }

    //自动加工时按设备时钟显示进度，季节停产时保持暂停那一刻的读数。
    pub fn station_progress(&self, now: u64) -> f32 {
        if let Some(IngredientWait::Processing { started, until, frozen, .. }) = self.ingredient_wait {
            let elapsed = frozen.unwrap_or(now).saturating_sub(started);
            return (elapsed as f32 / (until - started) as f32).min(1.0);
        }
        self.progress
    }

    //工位面板显示当前阶段，序号从一开始。
    pub fn unattended_stage(&self) -> Option<usize> {
        match self.ingredient_wait {
            Some(IngredientWait::Processing { stage, .. }) => Some(stage + 1),
            _ => None,
        }
    }

    //季节停产期间暂停进度和倒计时，工位仍归原批次使用。
    pub fn seasonal_pause(&self) -> bool {
        matches!(self.ingredient_wait, Some(IngredientWait::Processing { frozen: Some(_), .. }))
    }

    //停工和换人期间仍按原工位的进度显示剩余工时。
    pub(crate) fn remaining_minutes(&self) -> Option<f32> {
        let remaining = self.batch_seconds? * (1.0 - self.progress);
        Some(remaining * 60.0 / crate::calendar::SIM_SECONDS_PER_HOUR)
    }

    //材料尚未放下时允许更换工位，已有半成品或待取成品的台面须保留。
    pub(crate) fn release_empty_bench(&mut self) -> bool {
        if self.on_bench() { return false; }
        self.bench_id = None;
        self.supply_cell = None;
        true
    }

    //有物品或制作进度的工位只能继续这一批。
    pub fn on_bench(&self) -> bool {
        self.laid > 0 || self.batch_seconds.is_some() || !self.products.is_empty()
    }

    //台面上的物品由所有权转移决定，背包中的物资不会重复显示。
    pub fn worktop_items(&self) -> impl Iterator<Item = &crate::storage::CarriedItem> {
        self.supplies.iter().take(self.laid).map(|(_, item)| item).chain(&self.products)
    }

    //物品到期到统一结算变质之间，不能再领用、加工或交付这一批。
    pub fn has_expired_items(&self, tick: u64) -> bool {
        !self.sealed && self.supplies.iter().any(|(_, item)| item.food.expired(tick))
            || self.products.iter().any(|item| item.food.expired(tick))
    }

    //定量单做完最后一批后只需取走台面成品，无需再准备原料。
    pub fn awaiting_final_pickup(&self) -> bool {
        matches!(self.mode, CraftOrderMode::Make(n) if self.completed >= n)
    }

    //完成定量目标后，最后一批成品仍需从工位取走。
    pub fn fulfilled(&self) -> bool {
        self.products.is_empty() && matches!(self.mode, CraftOrderMode::Make(n) if self.completed >= n)
    }
}

//同职业的订单共用容器，各城镇独立暂停与排序。
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct WorkshopQueue {
    pub paused_owners: Vec<u8>,
    //两列分别保存暂停直接制作和维持库存的城镇，独立于工坊总开关。
    #[serde(default)]
    pub paused_groups: [Vec<u8>; 2],
    pub orders: ironvoxel::ecs::Dense<CraftOrder>,
}

impl WorkshopQueue {

    //手动排单的容量按城镇与职业分别计算。
    pub fn count(&self, owner: u8) -> usize {
        self.visible_orders(owner).count()
    }

    //读取当前城镇的开工状态。
    pub fn paused(&self, owner: u8) -> bool {
        self.paused_owners.contains(&owner)
    }

    //工坊总开关保留每列原来的状态。
    pub fn paused_for(&self, owner: u8, maintain: bool) -> bool {
        self.paused(owner) || self.paused_groups[maintain as usize].contains(&owner)
    }

    //只拦截新批次，恢复时重新检查缺料订单。
    pub(crate) fn set_group_paused(&mut self, owner: u8, maintain: bool, paused: bool) {
        let owners = &mut self.paused_groups[maintain as usize];
        if owners.contains(&owner) == paused { return; }
        if paused {
            owners.push(owner);
        } else {
            owners.retain(|&id| id != owner);
            self.reconsider(owner);
        }
    }

    //补货、升级或调整队列时可提前重新检查，尚未扫完队列的失败单继续让位。
    pub(crate) fn reconsider(&mut self, owner: u8) {
        for order in self.orders.iter_mut().filter(|o| o.owner == owner) {
            match &mut order.ingredient_wait {
                Some(IngredientWait::Searching { retry, .. }) => *retry = 0,
                Some(IngredientWait::Deferred { .. }) => order.ingredient_wait = None,
                _ => {}
            }
        }
    }

    //暂停只阻止本城下一次接单，工匠会完成手里这一批。
    pub fn toggle_pause(&mut self, owner: u8) {
        if let Some(i) = self.paused_owners.iter().position(|&o| o == owner) {
            self.paused_owners.swap_remove(i);
            self.reconsider(owner);
        } else {
            self.paused_owners.push(owner);
        }
    }

    //只允许本城设置主单的目标状态，联机重复提交不会把订单切换回去。
    pub(crate) fn set_order_paused(&mut self, owner: u8, id: u32, paused: bool) -> bool {
        let Some(order) = self.orders.iter_mut().find(|o| o.owner == owner && o.id == id && o.parent_id.is_none())
            else { return false };
        if order.paused == paused || order.awaiting_final_pickup() { return false; }
        order.paused = paused;
        if !paused && order.assigned_to.is_none() && !order.on_bench() {
            order.ingredient_wait = None;
        }
        true
    }

    //新订单在创建时就归入指定城镇。
    pub fn enqueue(&mut self, owner: u8, id: u32, recipe_id: impl Into<String>, mode: CraftOrderMode) {
        self.reconsider(owner);
        self.orders.push(CraftOrder::new(owner, id, recipe_id.into(), mode, None));
    }

    //按编号移除已经结算的订单。
    pub fn remove(&mut self, order_id: u32) {
        if let Some(index) = self.orders.index_of(order_id) {
            let owner = self.orders.remove(index).owner;
            self.reconsider(owner);
        }
    }

    //上移或下移只交换本城相邻的两单。
    pub fn move_order(&mut self, owner: u8, order_id: u32, up: bool) {
        let Some(i) = self.orders.index_of(order_id).filter(|&i| self.orders[i].owner == owner && self.orders[i].parent_id.is_none()) else { return; };
        let same_queue = |&p: &usize| self.orders[p].owner == owner && self.orders[p].parent_id.is_none();
        let other = if up {
            (0..i).rev().find(same_queue)
        } else {
            (i + 1..self.orders.len()).find(same_queue)
        };
        if let Some(j) = other {
            self.orders.swap(i, j);
            self.reconsider(owner);
        }
    }

    //拖动期间订单可能完成，松手时重新核对两端的编号和归属。
    pub fn place_at(&mut self, owner: u8, order_id: u32, target_id: u32) {
        let Some(from) = self.orders.index_of(order_id).filter(|&i| self.orders[i].owner == owner && self.orders[i].parent_id.is_none()) else { return; };
        let Some(to) = self.orders.index_of(target_id).filter(|&i| self.orders[i].owner == owner && self.orders[i].parent_id.is_none()) else { return; };
        if from != to {
            let order = self.orders.remove(from);
            self.orders.insert(to, order);
            self.reconsider(owner);
        }
    }
}

//沿用加载阶段编译的物品和材质条件，金币只参与余额结算。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedIngredient {
    pub currency: bool,
    pub matcher: RecipeIngredientMatcher,
    pub material: Option<String>,
    pub material_icon: Option<String>,
    pub label: String,
    pub amount: u32,
}

impl ResolvedIngredient {
    //派工、采集和补料只处理需要实际领取的物品。
    pub fn choices(&self) -> &[ResourceId] {
        if self.currency { &[] } else { self.matcher.items() }
    }

    //精确指定的实物和只有一种候选的材质在模组查询中仍有区别。
    pub fn exact_item(&self) -> Option<ResourceId> {
        match self.matcher {
            RecipeIngredientMatcher::Exact(id) if !self.currency => Some(id),
            _ => None,
        }
    }
}

//编译后的配方仅在本次加载中保留目录下标，存档与工单仍引用稳定编号。
#[derive(Debug, Clone)]
pub struct ResolvedRecipe {
    pub id: String,
    pub source_id: RecipeId,
    pub job: JobId,
    pub category: RecipeCategory,
    pub category_key: String,
    pub category_name: String,
    pub category_ordinal: i32,
    pub flavor: String,
    pub effort: Option<f32>,
    pub(crate) tool: Option<crate::HeldTool>,
    pub name: String,
    pub description: String,
    pub icon_path: String,
    pub min_level: u8,
    pub manual_unlock: bool,
    pub required_kingdom: Option<String>,
    pub ignore_recycling: bool,
    pub(crate) gold_cost: u32,
    pub workshop_uri: Option<String>,
    pub unattended_times: Vec<sh_assets::vanilla::recipes::UnattendedStage>,
    pub variable_yields: Vec<(usize, u16)>,
    pub work_secs: f32,
    pub worth: u32,
    pub ingredients: Vec<ResolvedIngredient>,
    pub talisman_job: Option<JobId>,
    pub produces: Vec<(ResourceId, u32)>,
}

impl ResolvedRecipe {
    //只有在这种设备上自行加工的配方能从装填菜单发起。
    pub fn processes_at(&self, uri: &str) -> bool {
        !self.unattended_times.is_empty() && self.workshop_uri.as_deref() == Some(uri)
    }

    //只有设备明确允许自动再次装填的原料才会续作。
    pub fn auto_refill(&self, resources: &crate::ResourceCatalog) -> bool {
        let Some(bench) = self.workshop_uri.as_deref().and_then(|uri| resources.find(uri))
            .and_then(|id| resources.get(id).meta.furniture.as_ref()) else { return false };
        self.ingredients.iter().filter_map(ResolvedIngredient::exact_item)
            .any(|id| bench.refill_inputs.contains(&resources.get(id).uri))
    }

    //只限制本职业的接单范围，转职后仍能接其他职业的订单。
    pub fn accepts_worker(&self, world: &crate::GameWorld, c: &crate::Citizen) -> bool {
        world.town(c.owner).craft_exclusions.get(&c.id)
            .is_none_or(|(job, excluded)| *job != self.job || !excluded.contains(&self.category_key))
    }

    //加载时已校验非空产物表，首件统一用于维持库存、蓝图与教学。
    pub fn primary_item(&self) -> ResourceId { self.produces[0].0 }

    //新批次按开工者当时的心情和困倦计算，固定动作配方沿用动作时长。
    pub fn duration_for(&self, worker: &crate::Citizen, world: &crate::GameWorld) -> f32 {
        self.duration_at(worker, world, None)
    }

    //预览优先使用已选工位，开工时传入调度器实际分配的编号。
    pub fn duration_at(&self, worker: &crate::Citizen, world: &crate::GameWorld, station: Option<u32>) -> f32 {
        let resources = &world.resources;
        let bench = self.workshop_uri.as_deref().and_then(|uri| {
            world.workshop_fixtures(worker.owner, uri)
                .filter(|f| station.is_none_or(|id| id == f.id))
                .min_by_key(|f| (!f.has_fuel(resources), f.reserved_by.is_some(), f.pos.distance_squared(worker.pos) as u32, f.id))
        });
        let time = bench.and_then(|f| f.workshop_spec(resources)).map_or(1.0, |(_, w)| w.crafting_time_modifier);
        let body = f32::from(worker.condition_body(resources));
        let bonus = worker.preference_work_bonus(resources);
        let mut speed = (1.0 + body * resources.modifiers.body_work_rate + bonus).max(0.05);
        if self.job == JobId::Blacksmith && worker.job == self.job {
            speed *= 1.0 + f32::from(worker.job_level) * resources.careers.blacksmith_speed_per_level;
        }
        let mut call = worker.mod_call(&self.id, f64::from(self.effort.unwrap_or(self.work_secs)));
        call.args = [bench.map_or(0, |f| f.id).into(), time.into(), body.into(), bonus.into()];
        resources.native.numeric(sh_assets::native::Point::CraftTime, call, &self.id, |input| {
            if self.effort.is_none() { return input * f64::from(time / speed); }
            let rules = resources.workshop_rules();
            let mut rate = worker.mood_band(resources).work_speed_mult(resources);
            rate *= world.mod_state.resident_effects(resources, worker).work_rate() * worker.gear.bonuses.work;
            if worker.buffs.has(crate::buffs::BuffKind::Groggy) {
                rate *= rules.settings.groggy_speed_multiplier;
            }
            f64::from((rules.effort_seconds * input as f32 * time / (rate * speed)).round().max(1.0) * crate::calendar::SIM_SECONDS_PER_HOUR / 3600.0)
        }).clamp(0.0, f64::from(f32::MAX)) as f32
    }
}

//内置简表按键名归入通用分类。
fn map_category(cat_key: &str) -> RecipeCategory {
    let low = cat_key.to_ascii_lowercase();
    if low.contains("tool") || low.contains("talisman") {
        RecipeCategory::Tools
    } else if low.contains("workshop") || low.contains("workbench") || low.contains("station") {
        RecipeCategory::Workbenches
    } else if low.contains("refine") || low.contains("ingot") || low.contains("material") || low.contains("cloth") {
        RecipeCategory::Refined
    } else if low.contains("armor") || low.contains("weapon") || low.contains("combat") || low.contains("shield") {
        RecipeCategory::Equipment
    } else if low.contains("food") || low.contains("cook") || low.contains("potion") || low.contains("medicine") || low.contains("drink") {
        RecipeCategory::Food
    } else {
        RecipeCategory::Furniture
    }
}

//保留职业目录的排序、风味文本和配方指定的工作动作。
fn from_vanilla_def(resources: &ResourceCatalog, rdef: &VanillaRecipeDef) -> Option<ResolvedRecipe> {
    let job = JobId::by_alias(resources, &rdef.job_alias)?;
    let primary = resources.get(rdef.produces[0].0);
    let rules = resources.workshop_rules();
    let effect = rdef.work_effect.as_str();
    let seconds = rdef.effort.map_or_else(|| rules.unit_seconds(effect) * rdef.work_units,
        |effort| effort * rules.effort_seconds);
    let tool = match effect {
        "work" => Some(crate::HeldTool::Hammer),
        "smith" => Some(crate::HeldTool::BlacksmithHammer),
        "chisel" => Some(crate::HeldTool::MasonHammer),
        "saw" => Some(crate::HeldTool::Saw),
        "wrench" => Some(crate::HeldTool::Wrench),
        "herbalist_grind" => Some(crate::HeldTool::Pestle),
        "work_geomancer" => Some(crate::HeldTool::Talisman),
        "fiddle" | "work_weaver" => None,
        _ => crate::HeldTool::for_crafter_job(job),
    };
    let work_secs = seconds.round() * crate::calendar::SIM_SECONDS_PER_HOUR / 3600.0;
    let currency = resources.vanilla.as_ref().and_then(|data| data.recipes.currency);
    let ings: Vec<_> = rdef.ingredients.iter().map(|ing| {
        let payment = matches!(ing.matcher, RecipeIngredientMatcher::Exact(id) if Some(id) == currency);
        let rule = resources.vanilla.as_ref()
            .and_then(|data| data.constants.stack_rules.get(ing.material.as_deref()?));
        let material_icon = if payment {
            resources.get(ing.matcher.items()[0]).icon_path.clone()
        } else {
            rule.and_then(|r| r.icon.clone())
        };
        ResolvedIngredient {
            currency: payment,
            matcher: ing.matcher.clone(),
            material: ing.material.clone(),
            material_icon,
            label: rule.and_then(|r| r.name.clone()).unwrap_or_else(|| ing.display_label.clone()),
            amount: u32::from(ing.count),
        }
    }).collect();
    let produces = rdef.produces.iter().map(|&(rid, qty)| (rid, u32::from(qty))).collect();
    Some(ResolvedRecipe {
        id: rdef.full_id.clone(),
        source_id: rdef.id,
        job,
        category: map_category(&rdef.category_key),
        category_key: rdef.category_key.clone(),
        category_name: rdef.category_name.clone(),
        category_ordinal: rdef.category_ordinal,
        flavor: rdef.flavor.clone(),
        effort: rdef.effort,
        tool,
        name: rdef.recipe_name.clone(),
        description: rdef.description.clone(),
        icon_path: rdef.icon_path.clone().unwrap_or_default(),
        min_level: rdef.level_requirement,
        manual_unlock: rdef.manual_unlock,
        required_kingdom: rdef.required_kingdom.clone(),
        ignore_recycling: rdef.ignore_recycling,
        gold_cost: ings.iter().filter(|i| i.currency).map(|i| i.amount).sum(),
        workshop_uri: rdef.workshop_uri.clone(),
        unattended_times: rdef.unattended_times.clone(),
        variable_yields: rdef.variable_yields.clone(),
        work_secs,
        worth: primary.meta.net_worth_gold,
        ingredients: ings,
        talisman_job: primary.meta.talisman_job.as_deref().and_then(|alias| JobId::by_alias(resources, alias)),
        produces,
    })
}

//工作台可直接匹配配方，也可由目录中登记的等效工作台代替。
pub fn workshop_matches(
    placed_uri: &str,
    required_uri: &str,
    catalog: Option<&RecipeCatalog>,
) -> bool {
    placed_uri == required_uri || catalog.and_then(|cat| cat.workshop_equivalents.get(required_uri))
        .is_some_and(|equivalents| equivalents.iter().any(|uri| uri == placed_uri))
}

impl crate::GameWorld {
    //同批所有成品使用完工者当前的等级和灵感。配方预览只算概率，不消耗随机数。
    pub fn craft_quality_chances(&self, c: &crate::Citizen, required: u8, source: Option<RecipeId>) -> [f32; 4] {
        let quality = source.and_then(|id| self.resources.vanilla.as_ref()?.recipes.get(id).quality_scale.as_deref());
        self.category_quality_chances(c, required, quality)
    }

    //照料与制作按各自分类取熟练度，品质上限和灵感沿用同一张职业表。
    pub(crate) fn category_quality_chances(&self, c: &crate::Citizen, required: u8,
        quality: Option<&sh_assets::vanilla::recipes::QualityScale>) -> [f32; 4] {
        let rules = self.resources.workshop_rules();
        let guild = self.town(c.owner).town_progression.tier3_shrine == Some(1);
        let table = if guild { &rules.settings.guild_quality_chances } else { &rules.quality_chances };
        let row = &table[usize::from(c.job_level.saturating_sub(1)).min(table.len() - 1)];
        let scale = if let Some(rule) = quality {
            let entity = crate::mod_components::key(sh_assets::components::Kind::Citizen, c.id);
            let value = self.mod_state.components.read(entity, &rule.component)
                .and_then(|v| v.numbers.get(&rule.field)).copied()
                .unwrap_or_else(|| self.resources.components[&rule.component].defaults.numbers[&rule.field]);
            let fraction = (value as f32 / rule.maximum.get() as f32).clamp(0.0, 1.0);
            1.0 + f32::from(rule.bonus_percent) * 0.01 * fraction
        } else {
            1.0 + rules.settings.level_quality_bonus * f32::from(c.job_level.saturating_sub(required))
        };
        let extra = c.inspiration(self) * rules.inspiration_bonus;
        let higher = &row[1..];
        let mut chances = [0.0; 4];
        //普通档先扣除所有高档的权重。负灵感只把对应高档降到零，再按从低到高的累积区间抽取。
        let mut cumulative = 1.0 - higher.iter().map(|&(_, base)| base * scale).sum::<f32>()
            - higher.len() as f32 * extra;
        chances[0] = cumulative.clamp(0.0, 1.0);
        for (index, &(tier, base)) in higher.iter().enumerate() {
            let lower = cumulative.clamp(0.0, 1.0);
            cumulative += (base * scale + extra).max(0.0);
            let upper = if index + 1 == higher.len() { 1.0 } else { cumulative.clamp(0.0, 1.0) };
            chances[usize::from(tier) - 1] = upper - lower;
        }
        chances
    }
}

//逐件抽取品质，跳过当前职业等级还未开放的档位。
pub fn roll_item_quality(chances: [f32; 4], roll: f32) -> ItemQuality {
    let mut cumulative = 0.0;
    let mut selected = ItemQuality::Normal;
    for (index, chance) in chances.into_iter().enumerate() {
        if chance == 0.0 { continue; }
        selected = ItemQuality::from_u8(index as u8 + 1);
        cumulative += chance;
        if roll <= cumulative { break; }
    }
    selected
}
