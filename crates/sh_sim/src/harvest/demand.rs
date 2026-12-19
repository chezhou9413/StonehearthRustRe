use std::collections::{BTreeMap, HashMap};

use sh_assets::building_template::BuildMaterial;

use crate::{ConstructionPhase, GameWorld, ResourceId};

mod choices;
mod incoming;
mod materials;
pub(crate) use choices::HarvestChoices;
use incoming::Expected;
use materials::Materials;

//每个城镇每轮派工只清点一次订单和库存。只在确实需要比较产物时结算预计收获。
#[derive(Default)]
pub(crate) struct HarvestDemand {
    stock: Option<HarvestStock>,
    pending: Vec<Expected>,
}

//指定物品单独计数，能用不同原料满足的配方行共享同一份材料缺口。
#[derive(Default)]
struct HarvestStock {
    exact: Vec<u32>,
    surplus: Vec<u32>,
    materials: Materials,
    food_gap: Option<BTreeMap<u32, f32>>,
    expected_food: HashMap<u32, f32>,
}

impl HarvestDemand {
    //上轮仍在途的采收先计入，之后只扣除本轮刚分派的任务。
    pub(crate) fn need(&mut self, world: &GameWorld, owner: u8, region: u32, id: ResourceId) -> u32 {
        let stock = self.stock.get_or_insert_with(|| {
            let incoming = Expected::active(world, owner);
            let mut stock = world.harvest_needs(owner, &incoming);
            for item in incoming { stock.reserve(world, item); }
            stock
        });
        for item in self.pending.drain(..) { stock.reserve(world, item); }
        stock.need(world, owner, region, id)
    }
}

impl HarvestStock {
    //按整件满足指定原料、替代材料或建材，剩下的食物只抵扣收获者所在区域的缺口。
    fn reserve(&mut self, world: &GameWorld, item: Expected) {
        let id = item.id;
        let exact = &mut self.exact[id.0 as usize];
        if *exact > 0 {
            *exact -= 1;
            return;
        }
        if self.materials.consume(id, 1) > 0 { return; }
        if let Some(food) = &world.resources.get(id).meta.food && food.satisfaction > 0.0 {
            let energy = food.satisfaction * f32::from(item.portions);
            *self.expected_food.entry(item.region).or_default() += energy;
        }
    }

    //工坊与施工使用整件需求，食物按当地一天仍缺的热量折成整篮数。
    fn need(&mut self, world: &GameWorld, owner: u8, region: u32, id: ResourceId) -> u32 {
        let mut need = self.exact[id.0 as usize].saturating_add(self.materials.need(id));
        if let Some(food) = &world.resources.get(id).meta.food
            && food.satisfaction > 0.0 && food.servings > 0 {
            let gaps = self.food_gap.get_or_insert_with(|| world.food_shortfalls(owner, &mut self.surplus));
            if let Some(&gap) = gaps.get(&region) {
                let arriving = self.expected_food.get(&region).copied().unwrap_or(0.0);
                let energy = food.satisfaction * f32::from(food.servings);
                need = need.saturating_add(((gap - arriving).max(0.0) / energy).ceil() as u32);
            }
        }
        need
    }
}

impl GameWorld {
    //先扣除各工地已领和预约的材料，再将全城剩余格数减去可复用余料。
    fn building_harvest_needs(&self, owner: u8, fragments: [u32; 4]) -> [u32; 4] {
        let mut total = [0u32; 4];
        for site in self.unfinished_buildings() {
            if site.owner != owner || site.free_build
                || !matches!(site.phase, ConstructionPhase::Clearing | ConstructionPhase::Building) { continue; }
            for (want, remaining) in total.iter_mut().zip(self.site_materials(site).unpaid()) {
                *want = want.saturating_add(remaining);
            }
        }
        if total == [0; 4] { return total; }
        self.resources.building_costs(std::array::from_fn(|i| total[i].saturating_sub(fragments[i])))
    }

    //定量单按剩余批次计算，维持单按主产物缺口换算，暂停后只保留在制需求。
    fn harvest_needs(&self, owner: u8, incoming: &[Expected]) -> HarvestStock {
        let mut needs = vec![0u32; self.resources.len()];
        let mut groups = BTreeMap::<&str, (&[ResourceId], u32)>::new();
        self.visit_input_demand(owner, None, |ingredient, count| {
            if let Some(id) = ingredient.exact_res {
                let want = &mut needs[id.0 as usize];
                *want = want.saturating_add(count);
            } else if let (Some(key), Some(ids)) = (ingredient.material.as_deref(), ingredient.candidates.as_deref()) {
                let (_, want) = groups.entry(key).or_insert((ids, 0));
                *want = want.saturating_add(count);
            }
        });

        //只使用可领取的整件。工地、工坊和居民已经预订的物品各自由对应任务结算。
        let mut stock = vec![0u32; self.resources.len()];
        let mut moving = vec![0u32; self.resources.len()];
        let mut fragments = [0u32; 4];
        let mut count = |units: &mut [u32], id: ResourceId, voxels: u16, n: u32| {
            if voxels == 0 {
                units[id.0 as usize] += n;
            } else if let Some(mat) = BuildMaterial::ALL.into_iter().find(|&mat| self.matches_build_material(id, mat)) {
                fragments[mat as usize] += u32::from(voxels);
            }
        };
        crate::work_supplies::visit_sources(self, owner, true, |_, _| true, |offer| {
            count(&mut stock, offer.kind, offer.voxels, offer.units);
            false
        });
        crate::blueprint_restock::transit::Transit::visit(self, owner, |id, _, voxels, n| {
            count(&mut moving, id, voxels, n);
        });
        //搬运中的收获篮随后按实际份数和区域计入，不能再作为通用在途库存分给订单。
        for item in incoming.iter().filter(|item| item.in_transit) {
            moving[item.id.0 as usize] -= 1;
        }
        for ((want, transit), free) in needs.iter_mut().zip(&mut moving).zip(&mut stock) {
            let take = (*want).min(*transit);
            *want -= take;
            *transit -= take;
            let take = (*want).min(*free);
            *want -= take;
            *free -= take;
        }
        //替代选择较少的配方先用库存，候选数量相同时沿用材料名称顺序。
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by_key(|(ids, _)| ids.len());
        let mut materials = Materials::default();
        for (ids, count) in groups {
            materials.add(ids.iter().copied(), count);
        }
        let building = self.building_harvest_needs(owner, fragments);
        for mat in BuildMaterial::ALL {
            materials.add(self.resources.building_resource(mat).candidates.iter().copied(), building[mat as usize]);
        }
        materials.allocate(&mut moving);
        materials.allocate(&mut stock);
        HarvestStock { exact: needs, surplus: stock, materials, ..HarvestStock::default() }
    }
}
