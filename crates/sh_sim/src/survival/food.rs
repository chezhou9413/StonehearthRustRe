mod regions;

use std::collections::BTreeMap;
use regions::{Access, MealRegions};

use crate::calendar::TICKS_PER_HOUR;
use crate::storage::FoodState;
use crate::{CitizenRace, CitizenTask, GameWorld, ResourceId};
use crate::world_gameplay::space::personal_interval;

//口粮按居民可以取得的实际份数统计，城镇净值和迁入使用各自的物品分数。
#[derive(Clone, Copy, Default)]
pub struct FoodOutlook {
    pub residents: u32,
    pub hungry: u32,
    pub hungry_seeking: u32,
    pub hungry_dining: u32,
    pub portions: u32,
    pub camp: u32,
    pub expiring: u32,
    pub days: Option<f32>,
    pub regions: usize,
    pub inaccessible: u32,
}

impl GameWorld {
    //营地账本允许多个成品名指向同一种食物，盘点时按定义合并。
    pub fn camp_food_resource(&self, key: &str) -> Option<ResourceId> {
        self.resources.meal_rules().camp_food.iter().find(|(name, _)| name == key).map(|(_, id)| *id)
    }

    //居民领餐和余粮盘点从同一个营地位置查找取餐格。
    pub(crate) fn meal_camp_cell(&self, owner: u8) -> glam::IVec3 {
        self.players.iter().find(|p| p.player_id == owner)
            .map_or(self.camp_center, |p| glam::Vec3::from_array(p.camp_center)).floor().as_ivec3()
    }

    //入营取餐在抵达时才确定具体菜品，预估时让离营地更近的居民先按口味选餐。
    pub(crate) fn camp_meal_stock(&self, owner: u8, mut add: impl FnMut(ResourceId, u32)) {
        let mut stock: Vec<_> = self.resources.meal_rules().camp_food.iter()
            .filter_map(|(key, id)| {
                let n = self.reserve_count(owner, key);
                let spec = self.resources.get(*id).meta.food.as_ref()?;
                (n > 0 && spec.satisfaction > 0.0).then_some((*id, n))
            }).collect();
        if stock.is_empty() { return; }
        let mut waiting: Vec<_> = self.citizens.iter().filter(|c| c.owner == owner && c.carrying.is_none()
            && matches!(c.task, CitizenTask::SeekFood { food_item_id: None, container: None, resource: None, .. })).collect();
        waiting.sort_unstable_by_key(|c| (c.path.len(), c.id));
        for c in waiting {
            let Some((_, count)) = stock.iter_mut().filter(|(_, n)| *n > 0).max_by_key(|(kind, _)| {
                let meta = &self.resources.get(*kind).meta;
                crate::survival_tasks::food_rating(c, meta.material_mask, meta.food.as_ref().unwrap().quality_tier)
            }) else { break };
            *count -= 1;
        }
        for (kind, count) in stock {
            if count > 0 { add(kind, count); }
        }
    }

    //按日消耗和保质期估算可用天数，座位和个人偏好另在实际进食时结算。
    pub fn food_outlook(&self, owner: u8) -> FoodOutlook {
        self.meal_supply(owner, None).0
    }

    //各区只用本区可领、且工坊用完原料后仍有的食物抵扣一天的消耗。
    pub(crate) fn food_shortfalls(&self, owner: u8, surplus: &mut [u32]) -> BTreeMap<u32, f32> {
        self.meal_supply(owner, Some(surplus)).1.shortfalls()
    }

    //城镇库存与采集派工共用食物状态和居民消耗，营地口粮不占用工坊实物。
    fn meal_supply(&self, owner: u8, mut surplus: Option<&mut [u32]>) -> (FoodOutlook, MealRegions) {
        let mut supply = FoodOutlook::default();
        let meals = self.resources.meal_rules();
        let mut regions = MealRegions::default();
        for (i, c) in self.citizens.iter().enumerate().filter(|(_, c)| c.owner == owner && c.race != CitizenRace::Construct
            && !c.is_incapacitated() && !self.campaigns.titan.snared(c.id)) {
            supply.residents += 1;
            if c.food_energy <= meals.hungry {
                supply.hungry += 1;
                match c.task {
                    CitizenTask::SeekFood { .. } => supply.hungry_seeking += 1,
                    CitizenTask::Eat { .. } => supply.hungry_dining += 1,
                    _ => {}
                }
            }
            let interval = personal_interval(self.world_seed, c.id, meals.behavior.calorie_interval_seconds);
            regions.add(self, i, 24.0 * c.calorie_burn(meals, &self.town(c.owner).story.gm) / interval);
        }
        let tomorrow = self.tick_count + 24 * TICKS_PER_HOUR;
        let mut batches = BTreeMap::new();
        let mut count = |kind: ResourceId, portions: u32, expires: u64, access: &Access| {
            if portions == 0 { return; }
            let Some(spec) = &self.resources.get(kind).meta.food else { return };
            if spec.satisfaction <= 0.0 { return; }
            if *access == Access::Blocked && supply.residents > 0 {
                supply.inaccessible += portions;
                return;
            }
            if expires != 0 && expires <= tomorrow { supply.expiring += portions; }
            supply.portions += portions;
            let key = (expires == 0, expires, access.clone());
            *batches.entry(key).or_insert(0.0) += f64::from(spec.satisfaction) * f64::from(portions);
        };
        let mut whole = BTreeMap::new();
        let mut visit = |kind: ResourceId, portions: u32, food: FoodState, access: &Access| {
            let Some(stock) = &mut surplus else {
                count(kind, portions, food.expires_at, access);
                return;
            };
            let Some(spec) = &self.resources.get(kind).meta.food else { return };
            let size = u32::from(food.full_portions(spec));
            //工单净余量由全城库存算出，扣掉封闭仓库中没有人能领的整件。
            if *access == Access::Blocked {
                let left = &mut stock[kind.0 as usize];
                *left = left.saturating_sub(portions / size);
                return;
            }
            //开封余餐不能用于生产，整篮按到期时间和实际装篮量归组。
            count(kind, portions % size, food.expires_at, access);
            if portions >= size {
                let key = (food.expires_at == 0, food.expires_at, size, kind, access.clone());
                *whole.entry(key).or_insert(0u32) += portions / size;
            }
        };
        for d in &self.dropped_items {
            if d.food.portions > 0 && d.build_voxels == 0 && d.reserved_by.is_none()
                && !d.food.expired(self.tick_count) && self.drop_owner(d) == Some(owner) {
                visit(d.kind, u32::from(d.food.portions), d.food, &regions.ground(self, d.cell));
            }
        }
        //枚举按柜逐格返回，同一柜只查一遍外围取货格。
        let mut cabinet = None;
        let mut access = Access::Blocked;
        for lot in self.free_box_meals(owner) {
            if cabinet != Some(lot.furniture) {
                cabinet = Some(lot.furniture);
                access = regions.stands(self, self.installation_stands(&self.furniture[lot.furniture]));
            }
            visit(lot.kind, lot.portions, lot.meal_food(self), &access);
        }
        //尚未选定货源的订单按先用临期食材估算，优先给居民留下更耐放的整篮。
        if let Some(stock) = surplus {
            for ((_, expires, size, kind, access), units) in whole.into_iter().rev() {
                let left = &mut stock[kind.0 as usize];
                let keep = units.min(*left);
                *left -= keep;
                count(kind, keep * size, expires, &access);
            }
        }
        for (idx, kind, food) in self.table_servings(owner, false) {
            let access = regions.stands(self, self.installation_stands(&self.furniture[idx]));
            count(kind, food.portions.into(), food.expires_at, &access);
        }
        let mut camp = None;
        self.camp_meal_stock(owner, |kind, units| {
            let servings = self.resources.get(kind).meta.food.as_ref().unwrap().servings;
            let portions = units.saturating_mul(u32::from(servings));
            let access = camp.get_or_insert_with(|| regions.ground(self, self.meal_camp_cell(owner)));
            if *access != Access::Blocked || supply.residents == 0 { supply.camp += portions; }
            count(kind, portions, 0, access);
        });
        regions.forecast(self.tick_count, batches, &mut supply);
        (supply, regions)
    }
}
