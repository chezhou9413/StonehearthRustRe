use sh_assets::i18n as lang;
use super::{ResolvedRecipe, from_vanilla_def};
use crate::{GameWorld, JobId, KingdomKind, ResourceId};
use sh_assets::defs::ResourceCatalog;
use std::collections::HashMap;
use std::sync::Arc;

//每个阵营的工坊保持目录顺序，派工用编号直接定位相同的配方。
#[derive(Default)]
struct JobRecipes {
    rows: Vec<Arc<ResolvedRecipe>>,
    index: HashMap<String, usize>,
}

//同一份数据文件被多个阵营使用时只解析一次。
pub struct RecipeBook {
    jobs: [Vec<JobRecipes>; 3],
    producers: [HashMap<ResourceId, Vec<Arc<ResolvedRecipe>>>; 3],
    consumers: [Vec<Vec<JobId>>; 3],
    pub(crate) pours: [HashMap<ResourceId, (ResourceId, u16)>; 3],
    pub(crate) field_seeds: [HashMap<ResourceId, (ResourceId, u32)>; 3],
}

impl RecipeBook {
    //按实际职业清单编译，保留同名配方在不同阵营下的不同用料。
    pub(crate) fn compile(resources: &ResourceCatalog) -> Self {
        let catalog = resources.vanilla.as_ref().map(|data| &data.recipes);
        let defs: Vec<_> = catalog.into_iter().flat_map(|v| &v.recipes)
            .map(|d| from_vanilla_def(resources, d).map(Arc::new)).collect();
        //从单瓶分杯配方取得实际杯数和饮用效果，居民直接取用，工坊不再生产散杯。
        let mut pours = std::array::from_fn(|_| HashMap::new());
        let mut field_seeds = std::array::from_fn(|_| HashMap::new());
        let jobs: [Vec<_>; 3] = std::array::from_fn(|kingdom| JobId::all(resources).map(|job| {
            let alias = job.alias(resources);
            let mut list = JobRecipes::default();
            if let Some(ids) = catalog.and_then(|cat| cat.recipes_for(kingdom, alias)) {
                for id in ids {
                    let Some(rec) = &defs[id.0 as usize] else { continue };
                    if rec.job == job && !list.index.contains_key(&rec.id) {
                        //只有同种散籽制成单包的配方能在农田直接留种，不替代混合原料或付费配方。
                        if let [ingredient] = rec.ingredients.as_slice()
                            && let Some(seed) = ingredient.exact_item()
                            && ingredient.amount > 0 && rec.gold_cost == 0
                            && resources.get(seed).meta.raw_category == "seed"
                            && let &[(pack, 1)] = rec.produces.as_slice()
                            && resources.get(pack).meta.unlock_crop.is_some() {
                            field_seeds[kingdom].insert(seed, (pack, ingredient.amount));
                        }
                        if let [ingredient] = rec.ingredients.as_slice()
                            && ingredient.amount == 1 && let Some(bottle) = ingredient.exact_item()
                            && let &[(cup, count)] = rec.produces.as_slice()
                            && count > 1 && let Ok(count) = u16::try_from(count)
                            && resources.get(bottle).meta.food.is_none()
                            && (resources.get(bottle).meta.drink.is_some() || rec.category_key == "ace_pour_drinks")
                            && resources.needs.iter().any(|n| n.drink_satiety && n.supplies.iter().any(|s| s.0 == cup)) {
                            pours[kingdom].insert(bottle, (cup, count));
                            continue;
                        }
                        list.index.insert(rec.id.clone(), list.rows.len());
                        list.rows.push(rec.clone());
                    }
                }
            }
            list
        }).collect());
        //主产物和副产物都能用于补料，同批的同一品种只登记一次。
        let producers = std::array::from_fn(|kingdom| {
            let mut index = HashMap::<ResourceId, Vec<Arc<ResolvedRecipe>>>::new();
            for job in JobId::crafters(resources) {
                for rec in &jobs[kingdom][job.index()].rows {
                    for (i, &(id, _)) in rec.produces.iter().enumerate() {
                        if !rec.produces[..i].iter().any(|&(other, _)| other == id) {
                            index.entry(id).or_default().push(rec.clone());
                        }
                    }
                }
            }
            index
        });
        //配方指定的物品和可替换材质都能唤醒本王国相应职业的工坊。
        let consumers = std::array::from_fn(|kingdom| {
            let mut users = vec![Vec::new(); resources.len()];
            for job in JobId::crafters(resources) {
                for rec in &jobs[kingdom][job.index()].rows {
                    for ing in &rec.ingredients {
                        for &id in ing.matcher.items() {
                            let list = &mut users[id.0 as usize];
                            if list.last() != Some(&job) { list.push(job); }
                        }
                    }
                }
            }
            users
        });
        Self { jobs, producers, consumers, pours, field_seeds }
    }

    //按阵营和职业一起查找，不能用别的工坊编号提交同名订单。
    fn get(&self, kingdom: KingdomKind, job: JobId, id: &str) -> Option<&Arc<ResolvedRecipe>> {
        let list = self.jobs[kingdom as usize].get(job.index())?;
        list.rows.get(*list.index.get(id)?)
    }
}

impl ResolvedRecipe {
    //已经领取的实物和占用的工位必须仍然适用，不能用同名的另一份配方直接结算。
    fn accepts_batch(&self, other: &Self) -> bool {
        self.ingredients == other.ingredients && self.produces == other.produces
            && self.unattended_times == other.unattended_times && self.variable_yields == other.variable_yields
            && self.required_kingdom == other.required_kingdom
            && self.workshop_uri == other.workshop_uri && self.talisman_job == other.talisman_job
    }
}

impl GameWorld {
    //入库通知和图鉴按王国、品种直接查找使用该原料的职业。
    pub fn workshop_consumers(&self, owner: u8, item: ResourceId) -> &[JobId] {
        &self.recipe_book.consumers[self.player_kingdom(owner) as usize][item.0 as usize]
    }

    //房主和客机的配方分别使用所属城镇阵营。
    pub fn player_kingdom(&self, owner: u8) -> KingdomKind {
        self.players.iter().find(|p| p.player_id == owner).map_or(self.kingdom, |p| p.kingdom())
    }

    //共享同一职业表的两个城镇也可以有不同的专属配方。
    fn recipe_for_kingdom(&self, owner: u8, rec: &ResolvedRecipe) -> bool {
        rec.required_kingdom.as_deref().is_none_or(|id| self.kingdom_id(owner) == Some(id))
    }

    //下单、库存提示和自动补料都按本城已学会的配方筛选。
    fn recipe_unlocked(&self, owner: u8, rec: &ResolvedRecipe) -> bool {
        self.recipe_for_kingdom(owner, rec)
            && (!matches!(rec.job, JobId::Extension { .. }) || self.job_definition(owner, rec.job).is_some())
            && (!rec.manual_unlock || self.town(owner).unlocked_recipes.contains(&rec.id))
    }

    //剧情与远征只授予本城王国目录中需要单独学习的配方。
    pub(crate) fn learnable_recipe_job(&self, owner: u8, id: &str) -> Option<JobId> {
        let kingdom = self.player_kingdom(owner);
        JobId::crafters(&self.resources).find(|&job| self.recipe_book.get(kingdom, job, id)
            .is_some_and(|r| r.manual_unlock && self.recipe_for_kingdom(owner, r) && self.job_definition(owner, job).is_some()))
    }

    //界面只借用当前城镇可见的配方，搜索时不复制图标路径和原料列表。
    pub fn workshop_recipes(&self, owner: u8, job: JobId) -> impl Iterator<Item = &ResolvedRecipe> {
        self.recipe_book.jobs[self.player_kingdom(owner) as usize][job.index()].rows.iter()
            .map(AsRef::as_ref).filter(move |r| self.recipe_unlocked(owner, r))
    }

    //搜索时说明本王国尚未选择的晋升路线会解锁哪些试炼材料，不开放下单权限。
    pub fn trial_recipes(&self, owner: u8, job: JobId) -> impl Iterator<Item = (&ResolvedRecipe, usize)> {
        let trials = &self.town_trials(owner).trials;
        self.recipe_book.jobs[self.player_kingdom(owner) as usize][job.index()].rows.iter()
            .map(AsRef::as_ref).filter(move |r| r.manual_unlock && self.recipe_for_kingdom(owner, r) && !self.recipe_unlocked(owner, r))
            .filter_map(move |r| trials.iter().position(|paths| paths.iter()
                .any(|trial| trial.rewards.on_choice.contains(&r.id))).map(|i| (r, i + 2)))
    }

    //开发者工具只列房主所属王国能够手动学习且尚未获得的配方。
    pub fn dev_locked_recipes(&self) -> impl Iterator<Item = &ResolvedRecipe> {
        self.recipe_book.jobs[self.player_kingdom(0) as usize].iter()
            .flat_map(|job| &job.rows).map(AsRef::as_ref)
            .filter(|r| r.manual_unlock && self.recipe_for_kingdom(0, r) && self.job_definition(0, r.job).is_some()
                && !self.town(0).unlocked_recipes.contains(&r.id))
    }

    //阵营目录随内容包重建，建城后解锁的配方每次按当前玩家权限筛选。
    pub fn workshop_producers(&self, owner: u8, item: ResourceId) -> impl Iterator<Item = &ResolvedRecipe> {
        self.recipe_book.producers[self.player_kingdom(owner) as usize].get(&item)
            .into_iter().flatten().map(AsRef::as_ref).filter(move |r| self.recipe_unlocked(owner, r))
    }

    //派工、下单和交付共用权限与配方数据。
    pub fn workshop_recipe(&self, owner: u8, job: JobId, id: &str) -> Option<&Arc<ResolvedRecipe>> {
        self.recipe_book.get(self.player_kingdom(owner), job, id).filter(|r| self.recipe_unlocked(owner, r))
    }

    //接收居民时按房主王国的已知配方交接工单，无法接手的批次在原城仍存在时退料。
    pub(crate) fn inherit_workshops(&mut self, former: u8) {
        let mut returned = Vec::new();
        for job in JobId::crafters(&self.resources) {
            let queue = &self.workshops[job.index()];
            let incompatible: Vec<_> = queue.visible_orders(former).filter_map(|order| {
                let key = &order.recipe_id;
                let old = self.workshop_recipe(former, job, key);
                let next = self.workshop_recipe(0, job, key);
                if matches!((old, next), (Some(a), Some(b)) if a.accepts_batch(b)) { return None; }
                Some((order.id, old.map_or_else(|| key.clone(), |r| r.name.clone())))
            }).collect();
            for (id, name) in incompatible {
                crate::work_supplies::cancel_order(self, job, id);
                returned.push(name);
            }
            let queue = &mut self.workshops[job.index()];
            let paused = [queue.paused_for(former, false), queue.paused_for(former, true)];
            for order in queue.orders.iter_mut().filter(|o| o.owner == former) {
                order.owner = 0;
                if order.parent_id.is_none() && paused[order.mode.is_maintain() as usize] { order.paused = true; }
            }
        }
        //原城的账面材料也包含刚从工单退回的份额。
        if let Some(player) = self.players.iter_mut().find(|p| p.player_id == former) {
            for (key, units) in std::mem::take(&mut player.reserve_items) {
                let entry = self.crafted_items.entry(key).or_default();
                *entry = entry.saturating_add(units);
            }
        }
        if !returned.is_empty() {
            self.push_bulletin(crate::BulletinKind::Info, "i18n(sim.crafting.some_work_orders_cannot_handed)".into(),
                lang::message("sim.crafting.following_formulations_materials_products_places", &[format_args!("{}", returned.join(lang::tr("ui.common.list_separator")))]),
                None, Vec::new());
            self.bulletins[0].recipient = Some(0);
        }
    }

    //热更新前检查队列，避免已领取的材料被用来完成另一份配方。
    pub fn prepare_recipe_book(&self, resources: &ResourceCatalog) -> Result<RecipeBook, String> {
        let book = RecipeBook::compile(resources);
        for job in JobId::all(&self.resources) {
            for order in &self.workshops[job.index()].orders {
                let kingdom = self.player_kingdom(order.owner);
                let current = self.recipe_book.get(kingdom, job, &order.recipe_id);
                let next = book.get(kingdom, job, &order.recipe_id);
                if !matches!((current, next), (Some(a), Some(b)) if a.accepts_batch(b) && a.manual_unlock == b.manual_unlock)
                {
                    return Err(lang::trf("sim.crafting.orders_recipe_changed_please_complete", &[format_args!("{}", order.id), format_args!("{}", order.recipe_id)]));
                }
            }
        }
        Ok(book)
    }
}
