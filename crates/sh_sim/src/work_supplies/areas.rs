use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{source::Offer, visit_sources, Source};
use super::reservations::{ClaimSource, IngredientClaim};
use super::priority::SpecificInputs;
use crate::nav::FailureCooldowns;
use crate::{GameWorld, ResolvedIngredient, ResourceId};
use std::cell::{OnceCell, RefCell};
use std::collections::{HashMap, HashSet};

//一次派工或一帧工坊界面共用本城实物快照，按需查找各区域可领的原料。
pub struct WorkshopStock {
    pub totals: Vec<u32>,
    pub(super) owner: u8,
    offers: HashMap<ResourceId, Vec<Offer>>,
    areas: RefCell<HashMap<u32, AreaStock>>,
    with_transit: OnceCell<Vec<u32>>,
    production: OnceCell<crate::crafting::Production>,
    specific: Option<SpecificInputs>,
    pub(super) benches: OnceCell<super::BenchPlan>,
}

//每个连通区域记录可取件数和第一处受阻的货源。
pub(super) struct AreaStock {
    pub units: Vec<u32>,
    pub blocked: HashMap<ResourceId, Offer>,
    computed: HashSet<ResourceId>,
    containers: HashMap<u32, bool>,
}

impl GameWorld {
    //遍历指定城镇全部可领整件来源，构建工坊实物快照。
    pub fn workshop_stock(&self, owner: u8) -> WorkshopStock {
        WorkshopStock::collect(self, owner, |_| true, None)
    }

    //工坊面板在同一轮清点中取得原料和各品质的可放置成品，账面成品只补入普通档。
    pub fn workshop_panel_stock(&self, owner: u8) -> (WorkshopStock, Vec<[u32; 4]>) {
        let mut counts = vec![[0u32; 4]; self.resources.len()];
        let stock = WorkshopStock::collect(self, owner, |_| true, Some(&mut counts));
        self.count_reserves(owner, |i, n| counts[i][0] = counts[i][0].saturating_add(n));
        (stock, counts)
    }
}

impl WorkshopStock {
    //界面和备料计划计入已产出、尚待交付的实物。派工只能从可领取的货源取料。
    pub fn including_transit(&self, world: &GameWorld) -> &[u32] {
        self.with_transit.get_or_init(|| {
            let mut counts = self.totals.clone();
            world.add_incoming_products(self.owner, &mut counts);
            counts
        })
    }

    //新单的缺口提示单列被其他任务占用或已封存的实物，不再扣一次搬运中的货物。
    pub fn unavailable_units(&self, world: &GameWorld, ing: &ResolvedIngredient) -> u32 {
        let town = self.production.get_or_init(|| crate::crafting::Production::collect(world, self.owner));
        let total = world.ingredient_count(self.owner, ing, &town.actual);
        total.saturating_sub(world.ingredient_count(self.owner, ing, self.including_transit(world)))
    }

    //沿用工坊实际可领的货源，优先定位能提供最多整件原料的一处。
    pub fn ingredient_pickup(&self, choices: &[ResourceId]) -> Option<(glam::IVec3, super::PickupTarget)> {
        let offer = choices.iter().filter_map(|id| self.offers.get(id)).flatten()
            .max_by_key(|offer| offer.units)?;
        Some((offer.cell, offer.source.target()))
    }

    //同一帧的队列、原料格和取货提示复用完整产物清点，单纯查原料时不做额外遍历。
    pub fn output(&self, world: &GameWorld, recipe: &crate::ResolvedRecipe) -> crate::crafting::OutputStock {
        self.production.get_or_init(|| crate::crafting::Production::collect(world, self.owner)).output(recipe)
    }

    //只收集当前配方候选品种的整件来源，供取货现场使用。
    pub(super) fn for_batch(world: &GameWorld, owner: u8, ings: &[ResolvedIngredient]) -> Self {
        let mut wanted = HashSet::new();
        for ing in ings {
            wanted.extend(ing.choices().iter().copied());
        }
        Self::collect(world, owner, |kind| wanted.contains(&kind), None)
    }

    //可领整件按品种归组，未出现的品种也保留零库存。
    fn collect(world: &GameWorld, owner: u8, accepts: impl Fn(ResourceId) -> bool,
        mut counts: Option<&mut [[u32; 4]]>) -> Self {
        let mut totals = vec![0u32; world.resources.len()];
        let mut offers: HashMap<ResourceId, Vec<Offer>> = HashMap::new();
        visit_sources(
            world,
            owner,
            false,
            |kind, _| accepts(kind),
            |offer| {
                let idx = offer.kind.0 as usize;
                totals[idx] = totals[idx].saturating_add(offer.units);
                if let Some(rows) = &mut counts {
                    let count = &mut rows[idx][offer.grade as usize - 1];
                    *count = count.saturating_add(offer.units);
                }
                offers.entry(offer.kind).or_default().push(offer);
                false
            },
        );
        Self {
            totals,
            owner,
            offers,
            areas: RefCell::new(HashMap::new()),
            with_transit: OnceCell::new(),
            production: OnceCell::new(),
            specific: None,
            benches: OnceCell::new(),
        }
    }

    //同一连通区域内每个品种只检查一次，同一箱柜的货位共用通路判断。
    pub(super) fn area(
        &self,
        world: &GameWorld,
        region: u32,
        ings: &[ResolvedIngredient],
    ) -> std::cell::Ref<'_, AreaStock> {
        {
            let mut areas = self.areas.borrow_mut();
            let area = areas.entry(region).or_insert_with(|| AreaStock {
                units: vec![0; self.totals.len()],
                blocked: HashMap::new(),
                computed: HashSet::new(),
                containers: HashMap::new(),
            });
            for ing in ings {
                for &kind in ing.choices() {
                    if area.computed.insert(kind) {
                        self.count_kind(world, region, kind, area);
                    }
                }
            }
        }
        std::cell::Ref::map(self.areas.borrow(), |areas| &areas[&region])
    }

    //先保留同批其他行的用料，再从不影响专用配方的余量里选最近的可达货源。
    pub(super) fn assign(&mut self, world: &GameWorld, start: glam::IVec3, recipe: &crate::ResolvedRecipe,
        mut batch: super::ingredients::Batch) -> Vec<IngredientClaim> {
        let ings = &recipe.ingredients;
        let preferences = world.town(self.owner).ingredient_preferences.get(&recipe.id);
        self.with_transit.take();
        let region = world.topology.region_of(start);
        if self.specific.is_none() && ings.iter().any(|ing| ing.choices().len() > 1) {
            self.specific = Some(SpecificInputs::for_town(world, self.owner, None));
        }
        if let Some(needs) = &mut self.specific {
            for (ing, assigned) in ings.iter().zip(&batch.rows) {
                if let [(_, count)] = assigned.as_slice() {
                    needs.release(ing, *count);
                }
            }
        }
        let areas = self.areas.get_mut();
        let area = areas.get_mut(&region).expect_text("sim.work_supplies.tests_completed_trades_crafts_area");
        let mut claims = Vec::new();
        let mut candidates = Vec::new();
        let unrestricted = SpecificInputs::default();
        //每行从上一行最后选中的货源附近再找，减少从仓库折返出发点的次数。
        let mut origin = start;
        for (row, assigned) in batch.rows.into_iter().enumerate() {
            let mut left = 0;
            for (kind, amount) in assigned {
                *batch.used.get_mut(&kind).unwrap() -= amount;
                left += amount;
            }
            if left == 0 { continue; }
            candidates.clear();
            let options = ings[row].choices();
            let preferred = preferences.and_then(|rows| rows.get(&row));
            let specific = self.specific.as_ref().filter(|_| options.len() > 1).unwrap_or(&unrestricted);
            let mut spare = 0u32;
            for &kind in options {
                let keep = batch.used.get(&kind).copied().unwrap_or(0);
                let free = area.units[kind.0 as usize] - keep;
                if free == 0 { continue; }
                let surplus = specific.spare(kind, free);
                spare = spare.saturating_add(surplus);
                for (index, &offer) in self.offers[&kind].iter().enumerate() {
                    if offer.units > 0 && area.reachable(world, region, offer) {
                        //保留专用原料后优先采用玩家指定品种，同品种再按距离和保质期选择。
                        candidates.push((surplus == 0, preferred != Some(&kind), (offer.cell - origin).length_squared(),
                            offer.expiry_order, offer.id(), kind, index));
                    }
                }
            }
            //大部分配方行只要一件，没必要对整座仓库排序。
            if left == 1 {
                candidates.select_nth_unstable(0);
            } else {
                candidates.sort_unstable();
            }
            //先留足其他工单指定的品种。替代品不足时只动用配齐本行仍差的件数。
            let mut needed = left.saturating_sub(spare);
            for &(_, _, _, _, _, kind, index) in &candidates {
                let idx = kind.0 as usize;
                let keep = batch.used.get(&kind).copied().unwrap_or(0);
                let offer = &mut self.offers.get_mut(&kind).unwrap()[index];
                let free = area.units[idx] - keep;
                let units = specific.pick(kind, free, left.min(offer.units), &mut needed);
                if units == 0 { continue; }
                claims.push(IngredientClaim { row, source: ClaimSource { item: (offer.source, kind) }, units });
                self.totals[idx] -= units;
                area.units[idx] -= units;
                offer.units -= units;
                origin = offer.cell;
                left -= units;
                if left == 0 { break; }
            }
            assert_eq!(left, 0, "{}", lang::tr("sim.work_supplies.distribution_raw_materials_excess_accessible"));
        }
        //同一箱柜的两侧可能属于不同区域，其他区域下次只重查本批占用的品种。
        for (&id, other) in areas.iter_mut() {
            if id == region { continue; }
            for claim in &claims {
                let (_, kind) = claim.source.item;
                if other.computed.remove(&kind) {
                    other.units[kind.0 as usize] = 0;
                    other.blocked.remove(&kind);
                }
            }
        }
        claims
    }

    //统计单个品种在指定通路区域内的可达件数与首个受阻来源坐标。
    fn count_kind(&self, world: &GameWorld, region: u32, kind: ResourceId, area: &mut AreaStock) {
        let Some(offers) = self.offers.get(&kind) else {
            return;
        };
        let idx = kind.0 as usize;
        for &offer in offers {
            if offer.units == 0 { continue; }
            if area.reachable(world, region, offer) {
                area.units[idx] = area.units[idx].saturating_add(offer.units);
            } else {
                area.blocked.entry(kind).or_insert(offer);
            }
        }
    }
}

impl AreaStock {
    //同一箱柜内的不同物资使用相同的取件位置。
    fn reachable(&mut self, world: &GameWorld, region: u32, offer: Offer) -> bool {
        //暂时无法寻路的箱柜仍有库存，保留货源供缺料提示定位，派工时再排除。
        if region == 0 || world.cooldowns.is_cooling(FailureCooldowns::pack_id(8, offer.id()), world.tick_count) {
            return false;
        }
        let check = || offer.stands(world).into_iter().any(|p| world.topology.region_of(p) == region);
        match offer.source {
            Source::Container(id, _) => *self.containers.entry(id).or_insert_with(check),
            Source::Ground(_) => check(),
        }
    }
}
