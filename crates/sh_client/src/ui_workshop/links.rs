use sh_assets::i18n as lang;
use super::{UiState, WorkshopPage};
use sh_sim::{CraftOrder, CraftOrderMode, JobId, ResolvedRecipe};

//只推荐本城能做且能选种的容器，优先无须另备种子的低等级配方。
pub(crate) fn planter_source(world: &sh_sim::GameWorld, owner: u8, item: sh_sim::ResourceId)
    -> Option<(&ResolvedRecipe, String)> {
    let defs = world.crops.planters.as_ref()?;
    let (crop, seed, recipe) = defs.crops.iter().enumerate()
        .filter(|(_, c)| !c.hidden && (c.item == item || c.plant == Some(item)))
        .filter_map(|(index, crop)| {
            let recipe = defs.pots.iter().filter(|(_, p)| p.choices.contains(&index))
                .filter_map(|(uri, _)| world.resources.find(uri))
                .flat_map(|id| world.workshop_producers(owner, id))
                .min_by_key(|r| (r.min_level, r.ingredients.len()))?;
            let seed = crop.seed.filter(|_| !world.crop_known(owner, &crop.key));
            Some((crop, seed, recipe))
        }).min_by_key(|(c, seed, r)| (seed.is_some(), c.level, r.min_level, r.ingredients.len()))?;
    let job = JobId::by_alias(&world.resources, &defs.job)?;
    let mut hint = lang::trf("ui.workshop.planter_source", &[
        format_args!("{}", recipe.name), format_args!("{}", crate::ui_hud::planters::label(world, crop)),
        format_args!("{}", crop.level), format_args!("{}", world.job_display_name(owner, job)),
    ]);
    if let Some(seed) = seed {
        hint.push_str(&lang::trf("ui.workshop.planter_seed", &[format_args!("{}", world.resources.get(seed).display_name)]));
    }
    if let Some(plant) = crop.plant {
        hint.push_str(lang::tr(if plant == item { "ui.workshop.planter_whole" } else { "ui.workshop.planter_pick" }));
    }
    Some((recipe, hint))
}

//找不到现成来源时，按本城种子和职业进度提示最容易种出的原料。
pub(crate) fn locate_ingredient(world: &sh_sim::GameWorld, owner: u8, choices: &[sh_sim::ResourceId])
    -> Result<sh_sim::farming::IngredientSource, String> {
    world.ingredient_source(owner, choices).map_err(|reason| {
        let problem = crate::ui_hud::harvest_issue(reason);
        let Some(crop) = world.crops.items.iter().filter(|c| choices.contains(&c.drop_resource) && world.crops.harvestable_field(c.id))
            .min_by_key(|c| (!world.crop_known(owner, &c.key), c.level_requirement, c.ordinal))
            else {
                if let Some((_, hint)) = choices.iter().find_map(|&id| planter_source(world, owner, id)) { return hint; }
                if let Some(&id) = choices.iter().find(|&&id| world.can_forage(id)) {
                    return lang::trf("ui.workshop.forage_source", &[format_args!("{}", world.resources.get(id).display_name)]);
                }
                return problem.to_owned();
            };
        let name = &crop.display_name;
        let (workers, level) = world.job_staff_stats(owner, JobId::Farmer);
        if !world.crop_known(owner, &crop.key) {
            lang::trf("ui.workshop.cultivation_need_unlock_seeds_first", &[format_args!("{problem}"), format_args!("{name}")])
        } else if workers == 0 {
            lang::trf("ui.workshop.active_farmers_town", &[format_args!("{problem}")])
        } else if world.farm_zones.iter().any(|z| z.owner == owner && z.crop == Some(crop.id)) {
            lang::trf("ui.workshop.we_ve_got_field_selection", &[format_args!("{problem}"), format_args!("{name}")])
        } else if level < crop.level_requirement {
            lang::trf("ui.workshop.selection_yes_class_farmer", &[format_args!("{problem}"), format_args!("{name}"), format_args!("{}", crop.level_requirement)])
        } else {
            lang::trf("ui.workshop.s_available_field_after_seeding", &[format_args!("{problem}"),
                        format_args!("{name}"),
                        format_args!("{:.1}", world.sowing_hours(owner, crop.id))])
        }
    })
}

//跳转只选中配方和填写数量，下单仍需玩家确认。
pub(crate) struct WorkshopTarget {
    job: JobId,
    recipe: String,
    order: Option<u32>,
    mode: CraftOrderMode,
}

impl WorkshopTarget {
    //跨职业寻找供货单，优先定位仍能开工的订单，只有暂停单时保留恢复入口。
    pub(crate) fn existing(world: &sh_sim::GameWorld, owner: u8, accepts: impl Fn(&ResolvedRecipe) -> bool) -> Option<Self> {
        let mut paused = None;
        for job in JobId::crafters(&world.resources) {
            for order in world.workshops[job.index()].visible_orders(owner) {
                let Some(recipe) = world.workshop_recipe(owner, job, &order.recipe_id) else { continue };
                if !accepts(recipe) { continue; }
                if !world.workshops[job.index()].order_paused(order) { return Some(Self::order(job, order)); }
                paused.get_or_insert((job, order));
            }
        }
        paused.map(|(job, order)| Self::order(job, order))
    }

    //从需求件数换算批数，同批重复的产物合并并扣除同件直耗。
    pub(crate) fn product(recipe: &ResolvedRecipe, id: sh_sim::ResourceId, needed: u32) -> Self {
        Self {
            job: recipe.job,
            recipe: recipe.id.clone(),
            order: None,
            mode: CraftOrderMode::Make(recipe.batches_for(id, needed)),
        }
    }

    //队列与造价单保留相同的工单编号，即使有多份同名配方也能核对已领原料。
    pub(crate) fn order(job: JobId, order: &CraftOrder) -> Self {
        let mode = match order.mode {
            CraftOrderMode::Make(n) => CraftOrderMode::Make(n.saturating_sub(order.completed)),
            maintain => maintain,
        };
        Self { job, recipe: order.recipe_id.clone(), order: Some(order.id), mode }
    }
}

impl WorkshopPage {
    //返回时按编号重读当前工单，已完工或撤销的单据不再抵扣已领取的材料。
    pub(super) fn refresh_source<'a>(&mut self, orders: &[&'a CraftOrder]) -> Option<&'a CraftOrder> {
        let id = self.source_order?;
        let source = orders.iter().copied().find(|o| o.id == id && self.selected_recipe.as_ref() == Some(&o.recipe_id));
        if let Some(order) = source {
            if let CraftOrderMode::Make(n) = order.mode {
                self.make_quantity = n.saturating_sub(order.completed).clamp(1, 99);
            }
        } else {
            //工单失效时重置数量与模式，同时保留返回上级时的滚动聚焦标记。
            let focus = self.focus_recipe;
            self.select_recipe(self.selected_recipe.clone());
            self.focus_recipe = focus;
        }
        source
    }

    //直达配方时取消搜索遮挡，下一次绘制将目标滚动到可见区域。
    pub(super) fn inspect(&mut self, target: WorkshopTarget) {
        self.search.clear();
        self.orders_view = false;
        self.select_recipe(Some(target.recipe));
        self.source_order = target.order;
        self.focus_recipe = true;
        match target.mode {
            CraftOrderMode::Make(n) => self.make_quantity = n.clamp(1, 99),
            CraftOrderMode::Maintain(n) => {
                self.maintain = true;
                self.maintain_quantity = n.clamp(1, 99);
            }
        }
    }
}

//跳到原料或工位时保留被替换的页面，同一职业内部跳转也能逐层返回。
pub(crate) struct ReturnPage {
    from: JobId,
    from_recipe: Option<String>,
    previous: WorkshopPage,
}

impl UiState {
    //从造价明细直接进入指定工单或待制作的配方。
    pub(crate) fn inspect_cost(&mut self, target: WorkshopTarget) {
        self.open_workshop(target.job, None);
        self.workshop_pages.entry(target.job).or_default().inspect(target);
    }

    //预览关闭后仍可查看关联的饲料工单或配方。
    pub(crate) fn inspect_feed(&mut self, world: &sh_sim::GameWorld, owner: u8, target: WorkshopTarget, pasture_id: u32) {
        self.inspect_cost(target);
        let request = sh_sim::CraftRequest::Feed { pasture_id };
        self.workshop_pages.entry(self.workshop_job).or_default().preview = Some(super::plan::Preview::new(world, owner, request));
    }

    //只有主动点选原料或工作台才建立返回路径，回到历史链上已有配方时直接回退防止堆积。
    pub(super) fn follow_requirement(&mut self, target: WorkshopTarget) {
        if self.workshop_job == target.job
            && self.workshop_pages.entry(target.job).or_default().selected_recipe.as_deref() == Some(target.recipe.as_str())
        {
            self.workshop_pages.entry(target.job).or_default().inspect(target);
            return;
        }
        if let Some(pos) = self.workshop_history.iter().position(|link| {
            link.from == target.job && link.from_recipe.as_deref() == Some(target.recipe.as_str())
        }) {
            while self.workshop_history.len() > pos {
                self.back_to_recipe();
            }
            //回到原工单时保留搜索条件、已领材料和手填数量。
            let page = self.workshop_pages.entry(target.job).or_default();
            if target.order.is_some() && target.order != page.source_order { page.inspect(target); }
            return;
        }
        let from_recipe = self.workshop_pages.entry(self.workshop_job).or_default().selected_recipe.clone();
        let slot = self.workshop_pages.entry(target.job).or_default();
        let mut previous = std::mem::take(slot);
        previous.cancel_sorting();
        self.workshop_history.push(ReturnPage { from: self.workshop_job, from_recipe, previous });
        self.workshop_job = target.job;
        slot.inspect(target);
    }

    //恢复先前的搜索和数量，切回来源职业并定位到上一级配方。
    pub(super) fn back_to_recipe(&mut self) {
        if let Some(link) = self.workshop_history.pop() {
            self.workshop_pages.insert(self.workshop_job, link.previous);
            self.workshop_job = link.from;
            let page = self.workshop_pages.entry(link.from).or_default();
            page.focus_recipe = true;
        }
    }
}
