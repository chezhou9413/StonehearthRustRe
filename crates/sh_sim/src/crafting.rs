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
use std::sync::Arc;
use sh_assets::vanilla::recipes::{RecipeCatalog, RecipeId, RecipeIngredientMatcher, VanillaRecipeDef};

use crate::jobs::JobId;
use crate::storage::ItemQuality;

// 原版工坊配方分类（对应 show_team_workshop 左侧折叠栏）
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
            RecipeCategory::Tools => "工具与转职信物",
            RecipeCategory::Workbenches => "工作台与设施",
            RecipeCategory::Refined => "精炼材料",
            RecipeCategory::Furniture => "家具与装饰",
            RecipeCategory::Equipment => "武器与防具",
            RecipeCategory::Food => "料理与药剂",
        }
    }
}

// 配方单条原料需求（key 可指向仓储基础资源 wood/stone/berry/fiber 或已制作成品 key）
#[derive(Debug, Clone, Copy)]
pub struct CraftIngredient {
    pub key: &'static str,
    pub label: &'static str,
    pub amount: u32,
}

// 制作产出类型
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CraftOutput {
    Talisman(JobId),
    Item {
        key: &'static str,
        label: &'static str,
        amount: u32,
        placeable_uri: Option<&'static str>,
    },
}

// 单条原版工坊配方定义
#[derive(Debug, Clone, Copy)]
pub struct CraftRecipe {
    pub id: &'static str,
    pub job: JobId,
    pub category: RecipeCategory,
    pub name: &'static str,
    pub description: &'static str,
    pub icon_path: &'static str,
    pub min_level: u8,
    pub work_secs: f32,
    pub worth: u32,
    pub ingredients: &'static [CraftIngredient],
    pub output: CraftOutput,
}

// 工坊单条排队指令模式（定量制作 / 维持库存）
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CraftOrderMode {
    Make(u32),
    Maintain(u32),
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
    Processing { started: u64, until: u64 },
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
    pub assigned_to: Option<u32>,
    pub(crate) ingredient_wait: Option<IngredientWait>,
    //备齐原料后才预约工位，同一台面上已有的批次保留工位编号。
    pub bench_id: Option<u32>,
    //尚未领走的原料按批次保留货源，领取后才进入备料包。
    pub(crate) claims: Vec<crate::work_supplies::IngredientClaim>,
    //按配方行保管备料。开工前由工匠携带，开工后留在工作台。
    pub supplies: Vec<(usize, crate::storage::CarriedItem)>,
    //按取料顺序放到台面，成品生成后不再保留原料。
    pub laid: usize,
    pub products: Vec<crate::storage::CarriedItem>,
    pub reserve_supplies: Vec<(usize, String)>,
    //临时工位占用的地格或固定设备旁的退料位置。
    pub supply_cell: Option<glam::IVec3>,
}

impl CraftOrder {
    //实际占用工位的起止时刻，供派工、倒计时和进度展示使用。
    pub fn unattended_period(&self) -> Option<(u64, u64)> {
        match self.ingredient_wait {
            Some(IngredientWait::Processing { started, until }) => Some((started, until)),
            _ => None,
        }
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
        self.unattended_period().is_none() && self.supplies.iter().any(|(_, item)| item.food.expired(tick))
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
    pub orders: Vec<CraftOrder>,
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
        if let Some(index) = self.orders.iter().position(|o| o.id == order_id) {
            let owner = self.orders.remove(index).owner;
            self.reconsider(owner);
        }
    }

    //上移或下移只交换本城相邻的两单。
    pub fn move_order(&mut self, owner: u8, order_id: u32, up: bool) {
        let Some(i) = self.orders.iter().position(|o| o.owner == owner && o.id == order_id && o.parent_id.is_none()) else { return; };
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
        let Some(from) = self.orders.iter().position(|o| o.owner == owner && o.id == order_id && o.parent_id.is_none()) else { return; };
        let Some(to) = self.orders.iter().position(|o| o.owner == owner && o.id == target_id && o.parent_id.is_none()) else { return; };
        if from != to {
            let order = self.orders.remove(from);
            self.orders.insert(to, order);
            self.reconsider(owner);
        }
    }
}

//没有对应的职业配方目录时，按工匠选用内置清单。
pub fn recipes_for_job(job: JobId) -> impl Iterator<Item = &'static CraftRecipe> {
    ALL_RECIPES.iter().filter(move |r| r.job == job)
}

//编译后的原料要求可指定单件物品、一组可替换物品或账本品种。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedIngredient {
    pub exact_res: Option<ResourceId>,
    pub candidates: Option<Arc<[ResourceId]>>,
    pub material: Option<String>,
    pub legacy_key: String,
    pub material_icon: Option<String>,
    pub label: String,
    pub amount: u32,
}

//编译后的配方仅在本次加载中保留目录下标，存档与工单仍引用稳定编号。
#[derive(Debug, Clone)]
pub struct ResolvedRecipe {
    pub id: String,
    pub source_id: Option<RecipeId>,
    pub job: JobId,
    pub category: RecipeCategory,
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
    pub workshop_uri: Option<String>,
    pub unattended_times: Vec<[f32; 2]>,
    pub work_secs: f32,
    pub worth: u32,
    pub ingredients: Vec<ResolvedIngredient>,
    pub talisman_job: Option<JobId>,
    pub produces: Vec<(ResourceId, u32)>,
    pub output_key: String,
    pub(crate) reserve_yield: u32,
    pub placeable_uri: Option<String>,
}

impl ResolvedRecipe {
    //新批次按开工者当时的心情和困倦计算，固定动作配方沿用动作时长。
    pub fn duration_for(&self, worker: &crate::Citizen, world: &crate::GameWorld) -> f32 {
        let resources = &world.resources;
        let call = worker.mod_call(&self.id, f64::from(self.effort.unwrap_or(self.work_secs)));
        resources.native.numeric(sh_assets::native::Point::CraftTime, call, &self.id, |input| {
            if self.effort.is_none() { return input; }
            let rules = resources.workshop_rules();
            let mut rate = worker.mood_band(resources).work_speed_mult(resources);
            rate *= world.mod_state.resident_effects(resources, worker).work_rate();
            if worker.buffs.has(crate::buffs::BuffKind::Groggy) {
                rate *= rules.settings.groggy_speed_multiplier;
            }
            f64::from((rules.effort_seconds * input as f32 / rate).round().max(1.0) * crate::calendar::SIM_SECONDS_PER_HOUR / 3600.0)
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

//按成品声明的职业识别信物，普通工具和装备不能充当转职物品。
fn detect_talisman_job(resources: &ResourceCatalog, recipe: &VanillaRecipeDef) -> Option<JobId> {
    let &(id, _) = recipe.produces.first()?;
    let alias = resources.get(id).meta.talisman_job.as_deref()?;
    JobId::by_alias(resources, alias)
}

//保留职业目录的排序、风味文本和配方指定的工作动作。
fn from_vanilla_def(resources: &ResourceCatalog, rdef: &VanillaRecipeDef) -> Option<ResolvedRecipe> {
    let job = JobId::by_alias(resources, &rdef.job_alias)?;
    let primary_res = rdef.produces.first().map(|&(rid, _)| resources.get(rid));
    let output_key = primary_res.map(|d| d.key.clone()).unwrap_or_else(|| rdef.key.clone());
    let worth = primary_res.map(|d| d.meta.net_worth_gold).unwrap_or(10);
    let placeable_uri = primary_res.map(|d| d.uri.clone());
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
    let ings = rdef
        .ingredients
        .iter()
        .map(|ing| match &ing.matcher {
            RecipeIngredientMatcher::Exact(rid) => ResolvedIngredient {
                exact_res: Some(*rid),
                material: None,
                candidates: None,
                legacy_key: resources.get(*rid).key.clone(),
                material_icon: None,
                label: ing.display_label.clone(),
                amount: ing.count.max(1) as u32,
            },
            RecipeIngredientMatcher::Material(ids) => {
                let rule = resources.vanilla.as_ref()
                    .and_then(|data| data.constants.stack_rules.get(ing.material.as_deref()?));
                ResolvedIngredient {
                    exact_res: None,
                    candidates: Some(ids.clone()),
                    material: ing.material.clone(),
                    legacy_key: String::new(),
                    material_icon: rule.and_then(|r| r.icon.clone()),
                    label: rule.and_then(|r| r.name.clone()).unwrap_or_else(|| ing.display_label.clone()),
                    amount: ing.count.max(1) as u32,
                }
            }
        })
        .collect();
    let produces = rdef
        .produces
        .iter()
        .map(|&(rid, qty)| (rid, qty.max(1) as u32))
        .collect();
    Some(ResolvedRecipe {
        id: rdef.full_id.clone(),
        source_id: Some(rdef.id),
        reserve_yield: 1,
        job,
        category: map_category(&rdef.category_key),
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
        workshop_uri: rdef.workshop_uri.clone(),
        unattended_times: rdef.unattended_times.clone(),
        work_secs,
        worth,
        ingredients: ings,
        talisman_job: detect_talisman_job(resources, rdef),
        produces,
        output_key,
        placeable_uri,
    })
}

//原版目录没有对应条目时，内置简表沿用自身时长。
fn from_static_recipe(resources: &ResourceCatalog, rec: &CraftRecipe) -> ResolvedRecipe {
    let workshop_uri = if rec.id == "carp_workbench" {
        None
    } else {
        let short = rec.job.vanilla_alias().rsplit(':').next().unwrap();
        Some(format!("stonehearth:{short}:workbench"))
    };
    let ings = rec
        .ingredients
        .iter()
        .map(|ing| ResolvedIngredient {
            exact_res: resources.find(ing.key),
            material: None,
            candidates: None,
            legacy_key: ing.key.to_string(),
            material_icon: None,
            label: ing.label.to_string(),
            amount: ing.amount,
        })
        .collect();
    let (talisman_job, produces, output_key, reserve_yield, placeable_uri) = match rec.output {
        CraftOutput::Talisman(j) => (Some(j), Vec::new(), rec.id.to_string(), 1, None),
        CraftOutput::Item { key, amount, placeable_uri, .. } => {
            let produces = resources
                .find(key)
                .map(|rid| vec![(rid, amount)])
                .unwrap_or_default();
            (None, produces, key.to_string(), amount, placeable_uri.map(str::to_string))
        }
    };
    ResolvedRecipe {
        id: rec.id.to_string(),
        source_id: None,
        reserve_yield,
        job: rec.job,
        category: rec.category,
        category_name: rec.category.label().to_string(),
        category_ordinal: 1000 + rec.category as i32,
        flavor: String::new(),
        effort: None,
        unattended_times: Vec::new(),
        tool: if rec.id == "carp_workbench" { Some(crate::HeldTool::Hammer) } else { crate::HeldTool::for_crafter_job(rec.job) },
        name: rec.name.to_string(),
        description: rec.description.to_string(),
        icon_path: rec.icon_path.to_owned(),
        min_level: rec.min_level,
        manual_unlock: false,
        workshop_uri,
        work_secs: rec.work_secs,
        worth: rec.worth,
        ingredients: ings,
        talisman_job,
        produces,
        output_key,
        placeable_uri,
    }
}

// 检查已放置工作台 URI 是否满足配方的严格工作台前置要求（支持升级版等效工作台）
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
        let rules = self.resources.workshop_rules();
        let guild = self.town(c.owner).town_progression.tier3_shrine == Some(1);
        let table = if guild { &rules.settings.guild_quality_chances } else { &rules.quality_chances };
        let row = &table[usize::from(c.job_level.saturating_sub(1)).min(table.len() - 1)];
        let quality = source.and_then(|id| self.resources.vanilla.as_ref()?.recipes.get(id).quality_scale.as_deref());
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

// 将目录 URI 规范为城镇工坊成品库存键（优先取精确配方 key，否则取 URI 末段）
pub fn craft_key_for_uri(uri: &str) -> String {
    if let Some(r) = ALL_RECIPES.iter().find(|r| match r.output {
        CraftOutput::Item {
            placeable_uri: Some(u),
            ..
        } => u == uri,
        _ => false,
    }) && let CraftOutput::Item { key, .. } = r.output
    {
        return key.to_string();
    }
    uri.rsplit(':').next().unwrap_or(uri).to_string()
}

const ING_WOOD_1: &[CraftIngredient] = &[CraftIngredient { key: "wood", label: "原木", amount: 1 }];
const ING_WOOD_2: &[CraftIngredient] = &[CraftIngredient { key: "wood", label: "原木", amount: 2 }];
const ING_WOOD_3: &[CraftIngredient] = &[CraftIngredient { key: "wood", label: "原木", amount: 3 }];
const ING_STONE_2: &[CraftIngredient] = &[CraftIngredient { key: "stone", label: "石块", amount: 2 }];
const ING_STONE_3: &[CraftIngredient] = &[CraftIngredient { key: "stone", label: "石块", amount: 3 }];
const ING_WOOD_STONE: &[CraftIngredient] = &[
    CraftIngredient { key: "wood", label: "原木", amount: 1 },
    CraftIngredient { key: "stone", label: "石块", amount: 2 },
];
const ING_FIBER_2: &[CraftIngredient] = &[CraftIngredient { key: "fiber", label: "纤维", amount: 2 }];
const ING_FIBER_3: &[CraftIngredient] = &[CraftIngredient { key: "fiber", label: "纤维", amount: 3 }];
const ING_WOOD_FIBER: &[CraftIngredient] = &[
    CraftIngredient { key: "wood", label: "原木", amount: 2 },
    CraftIngredient { key: "fiber", label: "纤维", amount: 2 },
];
const ING_CLOTH_WOOD: &[CraftIngredient] = &[
    CraftIngredient { key: "cloth_bolt", label: "布匹", amount: 2 },
    CraftIngredient { key: "wood", label: "原木", amount: 2 },
];
const ING_INGOT_1: &[CraftIngredient] = &[CraftIngredient { key: "iron_ingot", label: "铁锭", amount: 1 }];
const ING_INGOT_2: &[CraftIngredient] = &[CraftIngredient { key: "iron_ingot", label: "铁锭", amount: 2 }];
const ING_INGOT_WOOD: &[CraftIngredient] = &[
    CraftIngredient { key: "iron_ingot", label: "铁锭", amount: 1 },
    CraftIngredient { key: "wood", label: "原木", amount: 1 },
];
const ING_GEAR_INGOT: &[CraftIngredient] = &[
    CraftIngredient { key: "iron_gear", label: "铁齿轮", amount: 2 },
    CraftIngredient { key: "iron_ingot", label: "铁锭", amount: 1 },
];
const ING_BERRY_FIBER: &[CraftIngredient] = &[
    CraftIngredient { key: "berry", label: "浆果/食物", amount: 2 },
    CraftIngredient { key: "fiber", label: "纤维", amount: 1 },
];
const ING_FOOD_2: &[CraftIngredient] = &[CraftIngredient { key: "berry", label: "食材", amount: 2 }];
const ING_FOOD_3: &[CraftIngredient] = &[CraftIngredient { key: "berry", label: "食材", amount: 3 }];

//账本成品及其图标、价格和摆放实体。
pub const ALL_RECIPES: &[CraftRecipe] = &[
    // === 木匠 Carpenter ===
    CraftRecipe {
        id: "carp_mason_chisel",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "石匠凿子",
        description: "将一名工人转职为石匠的必备工具。",
        icon_path: "stonehearth/jobs/mason/mason_chisel/mason_chisel.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 12,
        ingredients: ING_WOOD_STONE,
        output: CraftOutput::Talisman(JobId::Mason),
    },
    CraftRecipe {
        id: "carp_weaver_spindle",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "织布纺锤",
        description: "将一名工人转职为织布工的必备工具。",
        icon_path: "stonehearth/jobs/weaver/weaver_spindle/weaver_spindle.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 12,
        ingredients: ING_WOOD_FIBER,
        output: CraftOutput::Talisman(JobId::Weaver),
    },
    CraftRecipe {
        id: "carp_farmer_hoe",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "农夫铁锄",
        description: "将一名工人转职为农夫的开荒农具。",
        icon_path: "stonehearth/jobs/farmer/farmer_hoe/farmer_hoe.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 10,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Talisman(JobId::Farmer),
    },
    CraftRecipe {
        id: "carp_trapper_knife",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "猎人剥皮刀",
        description: "将一名工人转职为猎人的野外猎刀。",
        icon_path: "stonehearth/jobs/trapper/trapper_knife/trapper_knife.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 10,
        ingredients: ING_WOOD_STONE,
        output: CraftOutput::Talisman(JobId::Trapper),
    },
    CraftRecipe {
        id: "carp_footman_sword",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "步兵木剑",
        description: "将一名工人转职为步兵的训练配剑。",
        icon_path: "stonehearth/data/loadouts/images/items/wooden_sword.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 12,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Talisman(JobId::Footman),
    },
    CraftRecipe {
        id: "carp_shepherd_crook",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "牧羊手杖",
        description: "将 2 级猎人转职为牧羊人的雕花木杖。",
        icon_path: "stonehearth/jobs/shepherd/shepherd_crook/shepherd_crook.png",
        min_level: 2,
        work_secs: 5.5,
        worth: 18,
        ingredients: ING_WOOD_3,
        output: CraftOutput::Talisman(JobId::Shepherd),
    },
    CraftRecipe {
        id: "carp_archer_bow",
        job: JobId::Carpenter,
        category: RecipeCategory::Tools,
        name: "猎弓",
        description: "将 3 级步兵转职为弓箭手的反曲木弓。",
        icon_path: "stonehearth/entities/weapons/bow/bow.png",
        min_level: 2,
        work_secs: 6.0,
        worth: 22,
        ingredients: ING_WOOD_FIBER,
        output: CraftOutput::Talisman(JobId::Archer),
    },
    CraftRecipe {
        id: "carp_workbench",
        job: JobId::Carpenter,
        category: RecipeCategory::Workbenches,
        name: "木匠工作台",
        description: "木匠的专属手工锯台，摆放后可显著提升木工效率。",
        icon_path: "stonehearth/jobs/carpenter/carpenter_workbench/carpenter_workbench.png",
        min_level: 1,
        work_secs: 5.0,
        worth: 18,
        ingredients: ING_WOOD_3,
        output: CraftOutput::Item {
            key: "carpenter_workbench",
            label: "木匠工作台",
            amount: 1,
            placeable_uri: Some("stonehearth:carpenter:workbench"),
        },
    },
    CraftRecipe {
        id: "carp_chair",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "拱背木椅",
        description: "结实典雅的木制靠背椅，提升室内美观度。",
        icon_path: "stonehearth/entities/furniture/arch_backed_chair/arch_backed_chair.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 12,
        ingredients: ING_WOOD_1,
        output: CraftOutput::Item {
            key: "arch_backed_chair",
            label: "拱背木椅",
            amount: 1,
            placeable_uri: Some("stonehearth:furniture:arch_backed_chair"),
        },
    },
    CraftRecipe {
        id: "carp_wooden_door",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "原木房门",
        description: "房屋建筑必备的木制入口门，建造含门建筑或单独摆放时需先在木匠工坊制作。",
        icon_path: "stonehearth/entities/construction/wooden_door/wooden_door.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 14,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Item {
            key: "wooden_door",
            label: "原木房门",
            amount: 1,
            placeable_uri: Some("stonehearth:portals:wooden_door"),
        },
    },
    CraftRecipe {
        id: "carp_wooden_window",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "木格窗框",
        description: "透光保暖的木制窗框，用于房屋墙面安装与采光。",
        icon_path: "stonehearth/entities/construction/wooden_window_frame/wooden_window_frame.png",
        min_level: 1,
        work_secs: 3.5,
        worth: 10,
        ingredients: ING_WOOD_1,
        output: CraftOutput::Item {
            key: "wooden_window_frame",
            label: "木格窗框",
            amount: 1,
            placeable_uri: Some("stonehearth:portals:wooden_window_frame"),
        },
    },
    CraftRecipe {
        id: "carp_dining_table",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "木制餐桌",
        description: "供居民用餐交谈的长方木桌，提升用餐心情与室内美观。",
        icon_path: "stonehearth/entities/furniture/dining_table/dining_table.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 16,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Item {
            key: "dining_table",
            label: "木制餐桌",
            amount: 1,
            placeable_uri: Some("stonehearth:furniture:dining_table"),
        },
    },
    CraftRecipe {
        id: "carp_wall_lantern",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "木框壁灯",
        description: "悬挂于墙体或屋檐的暖光灯笼，夜晚照亮城镇街道。",
        icon_path: "stonehearth/entities/decoration/wooden_wall_lantern/wooden_wall_lantern.png",
        min_level: 1,
        work_secs: 3.0,
        worth: 11,
        ingredients: ING_WOOD_1,
        output: CraftOutput::Item {
            key: "wooden_wall_lantern",
            label: "木框壁灯",
            amount: 1,
            placeable_uri: Some("stonehearth:decoration:wooden_wall_lantern"),
        },
    },
    CraftRecipe {
        id: "carp_small_crate",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "小型木板箱",
        description: "整洁收纳城镇物资的木箱，减少地面杂乱扣分。",
        icon_path: "stonehearth/entities/containers/small_crate/small_crate.png",
        min_level: 1,
        work_secs: 3.5,
        worth: 12,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Item {
            key: "small_crate",
            label: "小型木板箱",
            amount: 1,
            placeable_uri: Some("stonehearth:containers:small_crate"),
        },
    },
    CraftRecipe {
        id: "carp_picket_fence",
        job: JobId::Carpenter,
        category: RecipeCategory::Furniture,
        name: "木栅栏",
        description: "用于圈定牧场边界与庭院围栏的尖木栅栏。",
        icon_path: "stonehearth/entities/construction/picket_fence/picket_fence.png",
        min_level: 1,
        work_secs: 2.5,
        worth: 8,
        ingredients: ING_WOOD_1,
        output: CraftOutput::Item {
            key: "picket_fence",
            label: "木栅栏",
            amount: 2,
            placeable_uri: Some("stonehearth:construction:picket_fence"),
        },
    },
    CraftRecipe {
        id: "carp_wooden_shield",
        job: JobId::Carpenter,
        category: RecipeCategory::Equipment,
        name: "加固木盾",
        description: "为步兵提供基础格挡防护的橡木圆盾。",
        icon_path: "stonehearth/entities/armor/wooden_shield/wooden_shield.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 14,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Item {
            key: "wooden_shield",
            label: "加固木盾",
            amount: 1,
            placeable_uri: None,
        },
    },
    // === 石匠 Mason ===
    CraftRecipe {
        id: "mason_blacksmith_hammer",
        job: JobId::Mason,
        category: RecipeCategory::Tools,
        name: "铁匠锻锤",
        description: "将一名工人转职为铁匠的沉重石铸锻锤。",
        icon_path: "stonehearth/jobs/blacksmith/blacksmith_hammer/blacksmith_hammer.png",
        min_level: 1,
        work_secs: 5.0,
        worth: 16,
        ingredients: ING_WOOD_STONE,
        output: CraftOutput::Talisman(JobId::Blacksmith),
    },
    CraftRecipe {
        id: "mason_herbalist_staff",
        job: JobId::Mason,
        category: RecipeCategory::Tools,
        name: "草药师法杖",
        description: "将一名工人转职为草药师的翠玉研药杖。",
        icon_path: "stonehearth/jobs/herbalist/herbalist_staff/herbalist_staff.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 14,
        ingredients: ING_WOOD_STONE,
        output: CraftOutput::Talisman(JobId::Herbalist),
    },
    CraftRecipe {
        id: "mason_cook_spoon",
        job: JobId::Mason,
        category: RecipeCategory::Tools,
        name: "厨师木勺",
        description: "将 2 级农夫转职为厨师的秘制汤勺。",
        icon_path: "stonehearth/jobs/cook/cook_spoon/cook_spoon.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 14,
        ingredients: ING_WOOD_2,
        output: CraftOutput::Talisman(JobId::Cook),
    },
    CraftRecipe {
        id: "mason_workbench",
        job: JobId::Mason,
        category: RecipeCategory::Workbenches,
        name: "石匠雕台",
        description: "石匠专属雕刻与切割台。",
        icon_path: "stonehearth/jobs/mason/mason_workbench/mason_workbench.png",
        min_level: 1,
        work_secs: 5.5,
        worth: 20,
        ingredients: ING_STONE_3,
        output: CraftOutput::Item {
            key: "mason_workbench",
            label: "石匠雕台",
            amount: 1,
            placeable_uri: Some("stonehearth:mason:workbench"),
        },
    },
    CraftRecipe {
        id: "mason_stone_fence",
        job: JobId::Mason,
        category: RecipeCategory::Furniture,
        name: "鹅卵石矮墙",
        description: "坚固古朴的石砌庭院围栏。",
        icon_path: "stonehearth/entities/construction/cobblestone_fence/cobblestone_fence.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 12,
        ingredients: ING_STONE_2,
        output: CraftOutput::Item {
            key: "cobblestone_fence",
            label: "鹅卵石矮墙",
            amount: 2,
            placeable_uri: None,
        },
    },
    // === 织布工 Weaver ===
    CraftRecipe {
        id: "weaver_cloth_bolt",
        job: JobId::Weaver,
        category: RecipeCategory::Refined,
        name: "精纺布匹",
        description: "由野生丝绸草纺制的高级布卷，用于制作舒适床铺与服饰。",
        icon_path: "stonehearth/entities/refined/cloth_bolt/cloth_bolt.png",
        min_level: 1,
        work_secs: 3.5,
        worth: 10,
        ingredients: ING_FIBER_2,
        output: CraftOutput::Item {
            key: "cloth_bolt",
            label: "布匹",
            amount: 2,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "weaver_comfy_bed",
        job: JobId::Weaver,
        category: RecipeCategory::Furniture,
        name: "舒适棉被床",
        description: "松软暖和的高级卧床，让居民夜晚迅速恢复精力。",
        icon_path: "stonehearth/entities/furniture/comfy_bed/comfy_bed.png",
        min_level: 1,
        work_secs: 5.5,
        worth: 26,
        ingredients: ING_CLOTH_WOOD,
        output: CraftOutput::Item {
            key: "comfy_bed",
            label: "舒适棉被床",
            amount: 1,
            placeable_uri: Some("stonehearth:furniture:comfy_bed"),
        },
    },
    CraftRecipe {
        id: "weaver_padded_vest",
        job: JobId::Weaver,
        category: RecipeCategory::Equipment,
        name: "棉甲背心",
        description: "轻便耐穿的布面护甲。",
        icon_path: "stonehearth/entities/armor/cloth_padded_vest/cloth_padded_vest.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 18,
        ingredients: ING_FIBER_3,
        output: CraftOutput::Item {
            key: "cloth_padded_vest",
            label: "棉甲背心",
            amount: 1,
            placeable_uri: None,
        },
    },
    // === 铁匠 Blacksmith ===
    CraftRecipe {
        id: "smith_iron_ingot",
        job: JobId::Blacksmith,
        category: RecipeCategory::Refined,
        name: "精炼铁锭",
        description: "由采矿原石熔炼提纯的优质铁锭，锻造装备的基石。",
        icon_path: "stonehearth/entities/refined/iron_ingot/iron_ingot.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 16,
        ingredients: ING_STONE_2,
        output: CraftOutput::Item {
            key: "iron_ingot",
            label: "铁锭",
            amount: 2,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "smith_iron_gear",
        job: JobId::Blacksmith,
        category: RecipeCategory::Refined,
        name: "铁制齿轮",
        description: "工程师制造机关与自动炮塔的精密传动零件。",
        icon_path: "stonehearth/entities/refined/iron_gear/iron_gear.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 20,
        ingredients: ING_INGOT_1,
        output: CraftOutput::Item {
            key: "iron_gear",
            label: "铁齿轮",
            amount: 2,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "smith_knight_shield",
        job: JobId::Blacksmith,
        category: RecipeCategory::Tools,
        name: "骑士圆盾",
        description: "将 3 级步兵转职为骑士的精钢重盾。",
        icon_path: "stonehearth/entities/armor/knights_shield/knights_shield.png",
        min_level: 1,
        work_secs: 6.0,
        worth: 34,
        ingredients: ING_INGOT_2,
        output: CraftOutput::Talisman(JobId::Knight),
    },
    CraftRecipe {
        id: "smith_engineer_wrench",
        job: JobId::Blacksmith,
        category: RecipeCategory::Tools,
        name: "工程师扳手",
        description: "将 2 级铁匠转职为工程师的精密扳手。",
        icon_path: "stonehearth/jobs/engineer/engineer_wrench/engineer_wrench.png",
        min_level: 2,
        work_secs: 6.0,
        worth: 36,
        ingredients: ING_INGOT_2,
        output: CraftOutput::Talisman(JobId::Engineer),
    },
    CraftRecipe {
        id: "smith_long_sword",
        job: JobId::Blacksmith,
        category: RecipeCategory::Equipment,
        name: "精钢长剑",
        description: "锋利平衡的制式单手长剑。",
        icon_path: "stonehearth/entities/weapons/long_sword/long_sword.png",
        min_level: 1,
        work_secs: 5.5,
        worth: 28,
        ingredients: ING_INGOT_WOOD,
        output: CraftOutput::Item {
            key: "long_sword",
            label: "精钢长剑",
            amount: 1,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "smith_iron_mail",
        job: JobId::Blacksmith,
        category: RecipeCategory::Equipment,
        name: "锁子铁甲",
        description: "大幅提升防卫小队防御力的精锻护甲。",
        icon_path: "stonehearth/entities/armor/iron_mail/iron_mail.png",
        min_level: 2,
        work_secs: 6.5,
        worth: 40,
        ingredients: ING_INGOT_2,
        output: CraftOutput::Item {
            key: "iron_mail",
            label: "锁子铁甲",
            amount: 1,
            placeable_uri: None,
        },
    },
    // === 草药师 Herbalist ===
    CraftRecipe {
        id: "herb_cleric_tome",
        job: JobId::Herbalist,
        category: RecipeCategory::Tools,
        name: "牧师圣典",
        description: "将 2 级草药师转职为牧师的祝圣经卷。",
        icon_path: "stonehearth/jobs/cleric/cleric_tome/cleric_tome.png",
        min_level: 2,
        work_secs: 5.5,
        worth: 26,
        ingredients: ING_BERRY_FIBER,
        output: CraftOutput::Talisman(JobId::Cleric),
    },
    CraftRecipe {
        id: "herb_tonic",
        job: JobId::Herbalist,
        category: RecipeCategory::Food,
        name: "草药恢复合剂",
        description: "温和高效的草本疗伤药剂。",
        icon_path: "stonehearth/jobs/herbalist/herbalist_mortar/herbalist_mortar.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 16,
        ingredients: ING_BERRY_FIBER,
        output: CraftOutput::Item {
            key: "healing_tonic",
            label: "草药恢复合剂",
            amount: 2,
            placeable_uri: None,
        },
    },
    // === 厨师 Cook ===
    CraftRecipe {
        id: "cook_corn_bread",
        job: JobId::Cook,
        category: RecipeCategory::Food,
        name: "金黄玉米面包",
        description: "松软香甜的烘烤主食，深受居民喜爱。",
        icon_path: "stonehearth/entities/food/corn_bread/corn_bread/corn_bread.png",
        min_level: 1,
        work_secs: 3.5,
        worth: 14,
        ingredients: ING_FOOD_2,
        output: CraftOutput::Item {
            key: "corn_bread",
            label: "玉米面包",
            amount: 3,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "cook_stew",
        job: JobId::Cook,
        category: RecipeCategory::Food,
        name: "丰盛杂烩炖菜",
        description: "热气腾腾的营养浓汤，夜晚归营时的最佳慰藉。",
        icon_path: "stonehearth/entities/food/bug_meat_stew/bug_meat_stew/bug_meat_stew.png",
        min_level: 1,
        work_secs: 4.5,
        worth: 20,
        ingredients: ING_FOOD_3,
        output: CraftOutput::Item {
            key: "hearty_stew",
            label: "丰盛炖菜",
            amount: 2,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "cook_layered_cake",
        job: JobId::Cook,
        category: RecipeCategory::Food,
        name: "庆典双层蛋糕",
        description: "庆祝城镇繁荣的招牌甜点。",
        icon_path: "stonehearth/entities/food/cake_layered/cake_layered/cake_layered.png",
        min_level: 2,
        work_secs: 5.5,
        worth: 34,
        ingredients: ING_FOOD_3,
        output: CraftOutput::Item {
            key: "layered_cake",
            label: "双层蛋糕",
            amount: 1,
            placeable_uri: None,
        },
    },
    // === 工程师 Engineer ===
    CraftRecipe {
        id: "eng_iron_door",
        job: JobId::Engineer,
        category: RecipeCategory::Furniture,
        name: "机械重铁门",
        description: "高强度机关装甲门，牢牢守卫要塞入口。",
        icon_path: "stonehearth/entities/construction/iron_door/iron_door.png",
        min_level: 1,
        work_secs: 6.0,
        worth: 42,
        ingredients: ING_GEAR_INGOT,
        output: CraftOutput::Item {
            key: "iron_door",
            label: "机械重铁门",
            amount: 1,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "eng_bronze_portcullis",
        job: JobId::Engineer,
        category: RecipeCategory::Equipment,
        name: "青铜升降闸门",
        description: "由齿轮组驱动的城塞升降闸门。",
        icon_path: "stonehearth/entities/construction/bronze_portcullis/bronze_portcullis.png",
        min_level: 2,
        work_secs: 6.5,
        worth: 52,
        ingredients: ING_GEAR_INGOT,
        output: CraftOutput::Item {
            key: "bronze_portcullis",
            label: "青铜闸门",
            amount: 1,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "eng_turnip_turret",
        job: JobId::Engineer,
        category: RecipeCategory::Equipment,
        name: "自动防卫弩炮塔",
        description: "自动索敌射箭的机械哨塔，制作完毕自动部署于营地防线。",
        icon_path: "stonehearth/entities/gizmos/turnip_shooter/turnip_shooter.png",
        min_level: 1,
        work_secs: 5.5,
        worth: 48,
        ingredients: ING_GEAR_INGOT,
        output: CraftOutput::Item {
            key: "auto_turret",
            label: "自动防卫弩炮塔",
            amount: 1,
            placeable_uri: None,
        },
    },
    // === 陶工信物（石匠打造）===
    CraftRecipe {
        id: "mason_potter_cutter",
        job: JobId::Mason,
        category: RecipeCategory::Tools,
        name: "陶工切泥刀（转职信物）",
        description: "用于在转职树中将居民晋升为陶工。",
        icon_path: "stonehearth/jobs/potter/potter_cutter/potter_cutter.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 26,
        ingredients: ING_STONE_2,
        output: CraftOutput::Talisman(JobId::Potter),
    },
    // === 陶工 Potter ===
    CraftRecipe {
        id: "potter_kiln",
        job: JobId::Potter,
        category: RecipeCategory::Workbenches,
        name: "陶艺烧窑炉",
        description: "高温烧制陶砖与精细瓷器的核心陶窑。",
        icon_path: "stonehearth/jobs/potter/potter_kiln/potter_kiln.png",
        min_level: 1,
        work_secs: 5.0,
        worth: 30,
        ingredients: ING_STONE_2,
        output: CraftOutput::Item {
            key: "potter_kiln",
            label: "陶艺烧窑炉",
            amount: 1,
            placeable_uri: Some("stonehearth:potter:kiln"),
        },
    },
    CraftRecipe {
        id: "potter_clay_bin",
        job: JobId::Potter,
        category: RecipeCategory::Furniture,
        name: "彩釉陶储物缸",
        description: "结实防潮的储物陶缸，显著扩充城镇仓库容量并提升魅力。",
        icon_path: "stonehearth/entities/containers/input_bin_clay_blue/input_bin_clay_blue.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 22,
        ingredients: ING_STONE_2,
        output: CraftOutput::Item {
            key: "clay_storage_bin",
            label: "彩釉陶储物缸",
            amount: 1,
            placeable_uri: None,
        },
    },
    CraftRecipe {
        id: "potter_geomancer_talisman",
        job: JobId::Potter,
        category: RecipeCategory::Tools,
        name: "地术师晶杖（转职信物）",
        description: "用于在转职树中将资深石匠晋升为地术师。",
        icon_path: "stonehearth/jobs/geomancer/geomancer_talisman/geomancer_talisman.png",
        min_level: 1,
        work_secs: 5.5,
        worth: 45,
        ingredients: ING_STONE_2,
        output: CraftOutput::Talisman(JobId::Geomancer),
    },
    CraftRecipe {
        id: "mason_stone_brazier",
        job: JobId::Mason,
        category: RecipeCategory::Furniture,
        name: "石雕火盆",
        description: "夜晚点亮城镇广场的暖光石火盆，提升环境魅力与防御视野。",
        icon_path: "stonehearth/entities/decoration/stone_brazier/stone_brazier.png",
        min_level: 1,
        work_secs: 4.0,
        worth: 16,
        ingredients: ING_STONE_2,
        output: CraftOutput::Item {
            key: "stone_brazier",
            label: "石雕火盆",
            amount: 1,
            placeable_uri: Some("stonehearth:decoration:stone_brazier"),
        },
    },
];
