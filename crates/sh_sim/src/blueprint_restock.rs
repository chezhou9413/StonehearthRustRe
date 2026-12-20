use sh_assets::i18n as lang;
use std::collections::BTreeMap;
use sh_assets::building_template::BuildMaterial;
use crate::{ConstructionPhase, ConstructionSite, CraftOrderMode, FixtureSupply, GameWorld, JobId, ResourceId};

pub(crate) mod transit;

//与手动工单的批数范围一致，工坊总容量由载入的定义决定。
pub(crate) const MAX_BATCHES: u32 = 99;

//一张按整批折算的工单。配方编号只由模拟端决定。
pub struct RestockOrder {
    pub item: ResourceId,
    pub job: JobId,
    pub batches: u32,
    recipe_id: String,
}

//玩家仍需自行解决的件数，满队列保留对应的工坊。
pub struct RestockGap {
    pub name: String,
    pub count: u32,
    pub full: Option<JobId>,
    pub paused: Option<JobId>,
}

//预览只说明现有工单能抵扣的件数和工坊容量，不承诺本工地独占产物。
#[derive(Default)]
pub struct SiteRestock {
    pub orders: Vec<RestockOrder>,
    pub sites: usize,
    pub incoming: u32,
    pub moving: u32,
    pub manual: u32,
    pub paused: u32,
    pub shortfalls: Vec<RestockGap>,
    covered: BTreeMap<(ResourceId, u8), (u32, u32)>,
    pub full: Vec<JobId>,
}

impl SiteRestock {
    //保留指定品质的物品名，超出工坊容量的数量按实物件数显示。
    fn record_gap(&mut self, name: &str, grade: u8, count: u32, full: Option<JobId>, paused: Option<JobId>) {
        if count == 0 { return; }
        if let Some(job) = full {
            if !self.full.contains(&job) { self.full.push(job); }
        } else if paused.is_some() {
            self.paused += count;
        } else {
            self.manual += count;
        }
        let name = if grade > 1 {
            format!("{name}（{}）", crate::storage::ItemQuality::from_u8(grade).label())
        } else { name.to_owned() };
        self.shortfalls.push(RestockGap { name, count, full, paused });
    }

    //明细分别列出已确定品质的实物和未确定品质的预计产量。
    pub fn covered(&self, item: ResourceId, quality: Option<crate::storage::ItemQuality>) -> (u32, u32) {
        self.covered.get(&(item, quality.map_or(0, |q| q as u8))).copied().unwrap_or_default()
    }
}

impl ConstructionSite {
    //允许在暂停期间为原工序备料，竣工撤场后不再向工坊下单。
    pub fn can_restock(&self) -> bool {
        !self.free_build && matches!(self.work_phase(), ConstructionPhase::Clearing
            | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)
    }
}

impl GameWorld {
    //仅补当前工地，也允许提前为暂停的工地备料。
    pub fn site_restock(&self, site: &ConstructionSite) -> SiteRestock {
        self.restock_plan(site, false)
    }

    //合并本城所有施工中的蓝图，其他暂停的工程不占用本次采购额度。
    pub fn town_restock(&self, site: &ConstructionSite) -> SiteRestock {
        self.restock_plan(site, true)
    }

    //快捷补单和完整备料共用同一批施工目标，始终保留主动选中的暂停工地。
    pub(crate) fn restock_totals<'a>(&'a self, site: &'a ConstructionSite, town: bool)
        -> (usize, Vec<u32>, BTreeMap<&'a str, [u32; 5]>) {
        let mut sites = 0;
        let owner = site.owner;
        let mut unpaid = vec![0u32; self.resources.building_materials().len()];
        let mut grouped = BTreeMap::new();
        let others = self.unfinished_buildings().filter(|s| s.owner == owner && s.id != site.id
            && s.phase != ConstructionPhase::Paused && s.can_restock());
        for s in std::iter::once(site).chain(town.then_some(others).into_iter().flatten()) {
            sites += 1;
            for (sum, n) in unpaid.iter_mut().zip(self.site_materials(s).unpaid()) {
                *sum = sum.saturating_add(n);
            }
            self.pending_fixtures(s, Some(&mut grouped));
        }
        (sites, unpaid, grouped)
    }

    //先抵扣同名物品，只有结构用料可以继续领取同标签的替代品。返回尚未满足的件数。
    pub(crate) fn take_build_output(&self, stock: &mut [u32], item: ResourceId, material: Option<BuildMaterial>, count: u32) -> u32 {
        if count == 0 { return 0; }
        let slot = &mut stock[item.0 as usize];
        let mut left = count.saturating_sub(*slot);
        *slot = slot.saturating_sub(count);
        if let Some(mat) = material && left > 0 {
            for kind in &self.resources.building_resource(mat).candidates {
                let n = &mut stock[kind.0 as usize];
                if *n == 0 { continue; }
                let used = (*n).min(left);
                *n -= used;
                left -= used;
                if left == 0 { break; }
            }
        }
        left
    }

    //先合计未交付的格数与各品质的实物件数，再统一抵扣整件、余料、搬运和工坊产量。
    fn restock_plan(&self, site: &ConstructionSite, town: bool) -> SiteRestock {
        let mut plan = SiteRestock::default();
        if !site.can_restock() { return plan; }
        let owner = site.owner;
        let (sites, unpaid, grouped) = self.restock_totals(site, town);
        plan.sites = sites;
        let moving = transit::Transit::collect(self, owner);
        let mut pending = vec![0; self.resources.len()];
        self.add_planned_products(owner, None, &mut pending);
        let mut byproducts = vec![0u32; self.resources.len()];
        let mut gaps = Vec::new();
        let mut added = vec![0; self.workshops.len()];
        let mut propose = |item: ResourceId, grade: u8, shortage: u32, net: u32, material: Option<BuildMaterial>| {
            if shortage == 0 { return; }
            let carried = shortage.saturating_sub(net);
            let uncovered = if grade == 0 { self.take_build_output(&mut pending, item, material, net) } else { net };
            let covered = net - uncovered;
            plan.moving += carried;
            plan.incoming += covered;
            plan.covered.insert((item, grade), (carried, covered));
            //本次拟订的工单尚未确认，只在合并算单时抵扣副产物，不计入造价行的在途件数。
            let mut left = if grade == 0 { self.take_build_output(&mut byproducts, item, material, uncovered) } else { uncovered };
            if left == 0 { return; }
            let recipe = match material {
                Some(mat) => self.building_crafter(mat).and_then(|job| self.blueprint_recipe(owner, item, Some(job))),
                None if grade == 0 => self.blueprint_recipe(owner, item, None),
                None => None,
            };
            let Some(recipe) = recipe.filter(|r| r.produces.is_empty() || r.net_output(item) != 0) else {
                gaps.push((item, grade, material, left, None, None));
                return;
            };
            if self.workshops[recipe.job.index()].paused(owner) {
                gaps.push((item, grade, material, left, None, Some(recipe.job)));
                return;
            }
            let mut batches = recipe.batches_for(item, left);
            let i = recipe.job.index();
            let slots = self.resources.workshop_rules().max_orders.saturating_sub(self.workshops[i].count(owner));
            while batches > 0 {
                if added[i] >= slots {
                    gaps.push((item, grade, material, left, Some(recipe.job), None));
                    break;
                }
                let count = batches.min(MAX_BATCHES);
                plan.orders.push(RestockOrder { item, job: recipe.job, batches: count, recipe_id: recipe.id.clone() });
                added[i] += 1;
                batches -= count;
                let output = count.saturating_mul(recipe.batch_units(item));
                let used = output.min(left);
                left -= used;
                let spare = &mut byproducts[item.0 as usize];
                *spare = spare.saturating_add(output - used);
                //同一批的副产物也可抵扣后面各行，不重复计入同种物品。
                for (idx, &(id, _)) in recipe.produces.iter().enumerate() {
                    if id == item || recipe.produces[..idx].iter().any(|&(other, _)| other == id) { continue; }
                    let n = &mut byproducts[id.0 as usize];
                    *n = n.saturating_add(count.saturating_mul(recipe.net_output(id)));
                }
            }
        };
        let (stock, salvage) = self.building_material_stock(owner);
        for mat in self.resources.building_materials() {
            let rule = self.resources.building_resource(mat);
            let i = mat.slot();
            let cells = unpaid[i].saturating_sub(salvage[i]);
            let need = cells.div_ceil(rule.stacks).saturating_sub(stock[i]);
            let net = cells.saturating_sub(moving.fragments[i]).div_ceil(rule.stacks)
                .saturating_sub(stock[i]).saturating_sub(moving.units[i]);
            propose(rule.id, 0, need, net, Some(mat));
        }
        let mut unknown = Vec::new();
        if !grouped.is_empty() {
            let stock = if town { FixtureSupply::for_town(self, owner) } else { self.fixture_supply(owner, Some(site.id)) };
            for (uri, needs) in grouped {
                let Some(item) = self.resources.find(uri) else {
                    unknown.push((uri, needs));
                    continue;
                };
                let now = stock.for_restock(item, &needs, [0; 4]);
                let transit = moving.items.get(&item).copied().unwrap_or_default();
                let after = stock.for_restock(item, &needs, transit);
                for i in 0..5 {
                    propose(item, i as u8, needs[i].saturating_sub(now[i]), needs[i].saturating_sub(after[i]), None);
                }
            }
        }
        //晚于原料行排入的配方也可能产出所缺物品，指定品质不能拿预计产量抵扣。
        for (item, grade, material, left, full, paused) in gaps {
            let count = if grade == 0 { self.take_build_output(&mut byproducts, item, material, left) } else { left };
            plan.record_gap(&self.resources.get(item).display_name, grade, count, full, paused);
        }
        for (uri, needs) in unknown {
            for (grade, count) in needs.into_iter().enumerate() {
                plan.record_gap(uri, grade as u8, count, None, None);
            }
        }
        plan
    }

    //每批先排原料再排成品，前置单占用的空位也计入本城的工坊上限。
    pub(crate) fn enqueue_building_batches(&mut self, owner: u8, job: JobId, recipe_id: &str, batches: u32) -> u32 {
        let mut left = batches;
        while left > 0 {
            let count = left.min(MAX_BATCHES);
            if self.queue_with_supplies(owner, job, recipe_id.to_owned(), CraftOrderMode::Make(count)).is_err() { break; }
            left -= count;
        }
        batches - left
    }

    //房主按当前的工地、库存和工坊空位结算，回执只说明实际排入的工单。
    pub fn restock_building(&mut self, owner: u8, site_id: u32, town: bool) -> Result<String, String> {
        if owner != 0 && !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed) {
            return Err(lang::tr("sim.blueprint_restock.please_finish_camping_first").into());
        }
        let site = self.building(site_id).filter(|s| s.owner == owner)
            .ok_or(lang::tr("sim.blueprint_restock.site_found_town"))?;
        if !site.can_restock() { return Err(lang::tr("sim.blueprint_restock.work_site_longer_receiving_payroll").into()); }
        let plan = self.restock_plan(site, town);
        let mut overflow: u32 = plan.shortfalls.iter().filter(|g| g.full.is_some()).map(|g| g.count).sum();
        if plan.orders.is_empty() {
            return Err(if overflow > 0 { lang::trf("sim.blueprint_restock.queue_full_committed_2", &[format_args!("{overflow}")]) }
                else if plan.paused > 0 { lang::trf("sim.blueprint_restock.need_workshop_suspended_please_restore", &[format_args!("{}", plan.paused)]) }
                else if plan.manual > 0 { lang::trf("sim.blueprint_restock.still_s_up_prepare_yourself", &[format_args!("{}", plan.manual)]) }
                else if plan.incoming + plan.moving > 0 { lang::tr("sim.blueprint_restock.work_orders_materials_transit_filled").into() }
                else { lang::tr("sim.blueprint_restock.existing_stock_sufficient_replenishments_require").into() });
        }
        let mut count = 0;
        let mut batches = 0;
        for order in plan.orders {
            let queued = self.enqueue_building_batches(owner, order.job, &order.recipe_id, order.batches);
            if queued > 0 { count += 1; }
            batches += queued;
            if queued < order.batches && let Some(recipe) = self.workshop_recipe(owner, order.job, &order.recipe_id) {
                overflow += (order.batches - queued) * recipe.batch_units(order.item);
            }
        }
        if count == 0 { return Err(lang::trf("sim.blueprint_restock.queue_full_committed_2", &[format_args!("{overflow}")])); }
        let mut message = if town { lang::trf("sim.blueprint_restock.additional_site_sheet_batch", &[format_args!("{}", plan.sites), format_args!("{count}"), format_args!("{batches}")]) }
            else { lang::trf("sim.blueprint_restock.added_sheet_batch", &[format_args!("{count}"), format_args!("{batches}")]) };
        if overflow > 0 { message.push_str(&lang::trf("sim.blueprint_restock.queue_full_committed", &[format_args!("{overflow}")])); }
        if plan.paused > 0 { message.push_str(&lang::trf("sim.blueprint_restock.workshop_suspended_committed", &[format_args!("{}", plan.paused)])); }
        if plan.manual > 0 { message.push_str(&lang::trf("sim.blueprint_restock.s_up_items", &[format_args!("{}", plan.manual)])); }
        Ok(message)
    }
}
