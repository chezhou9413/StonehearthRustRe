use sh_assets::defs::{ResourceCatalog, ResourceId};
use sh_assets::vanilla::MaterialMask;

use crate::building::{ConstructionSite, PlacedFurniture};
use crate::resources::DroppedItem;
use crate::storage::containers::{FoodState, ItemQuality};

// 城镇增量总账（O(1) 查询物品余量、材质余量、食物分、净值与总容量，消除每帧全表扫描）
#[derive(Debug, Clone)]
pub struct TownInventoryLedger {
    pub dirty: bool,
    pub total_by_res: Vec<u32>,
    pub stored_by_res: Vec<u32>,
    pub loose_by_res: Vec<u32>,
    pub material_counts: [u32; 64],
    pub stored_item_count: usize,
    pub edibles_score: u32,
    pub net_worth_items: u32,
    pub net_worth_buildings: u32,
    pub net_worth_gold: u32,
    pub total_net_worth: u32,
    pub has_any_cooked_food: bool,
    pub has_any_raw_food: bool,
}

impl Default for TownInventoryLedger {
    fn default() -> Self {
        Self {
            dirty: true,
            total_by_res: Vec::new(),
            stored_by_res: Vec::new(),
            loose_by_res: Vec::new(),
            material_counts: [0; 64],
            stored_item_count: 0,
            edibles_score: 0,
            net_worth_items: 0,
            net_worth_buildings: 0,
            net_worth_gold: 0,
            total_net_worth: 0,
            has_any_cooked_food: false,
            has_any_raw_food: false,
        }
    }
}

impl TownInventoryLedger {
    #[inline]
    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    // 在数据发生变更时刷新总账（未脏时直接 O(1) 返回）
    pub fn ensure_fresh(
        &mut self,
        resources: &ResourceCatalog,
        dropped_items: &[DroppedItem],
        furniture: &[PlacedFurniture],
        buildings: &[ConstructionSite],
        gold: u32,
    ) {
        let n_res = resources.len();
        if !self.dirty && self.total_by_res.len() == n_res {
            if self.net_worth_gold != gold {
                self.total_net_worth = self.total_net_worth.saturating_sub(self.net_worth_gold).saturating_add(gold);
                self.net_worth_gold = gold;
            }
            return;
        }
        self.dirty = false;
        self.total_by_res.clear();
        self.total_by_res.resize(n_res, 0);
        self.stored_by_res.clear();
        self.stored_by_res.resize(n_res, 0);
        self.loose_by_res.clear();
        self.loose_by_res.resize(n_res, 0);
        self.material_counts = [0; 64];
        self.stored_item_count = 0;
        self.edibles_score = 0;
        self.has_any_cooked_food = false;
        self.has_any_raw_food = false;

        let mut item_worth_sum = 0.0f32;
        let total_by_res = &mut self.total_by_res;
        let stored_by_res = &mut self.stored_by_res;
        let loose_by_res = &mut self.loose_by_res;
        let stored_item_count = &mut self.stored_item_count;
        let material_counts = &mut self.material_counts;
        let edibles_score = &mut self.edibles_score;
        let has_any_cooked_food = &mut self.has_any_cooked_food;
        let has_any_raw_food = &mut self.has_any_raw_food;

        let mut fragment_slots = 0;
        let mut add_item = |kind: ResourceId, quality: ItemQuality, is_stored: bool, quantity: u16, food: FoodState| {
            let idx = kind.0 as usize;
            let count = u32::from(quantity);
            if idx >= n_res {
                return;
            }
            total_by_res[idx] += count;
            if is_stored {
                stored_by_res[idx] += count;
                *stored_item_count += quantity as usize;
            } else {
                loose_by_res[idx] += count;
            }
            let def = resources.get(kind);
            let mut m = def.meta.material_mask.0;
            while m != 0 {
                let b = m.trailing_zeros() as usize;
                material_counts[b] += count;
                m &= m - 1;
            }
            if food.portions > 0 && let Some(spec) = &def.meta.food {
                //同一组只可能打开第一篮，其余各篮仍保留装篮时的份数。
                *edibles_score += u32::from(food.portions) + (count - 1) * u32::from(food.full_portions(spec));
                if def.meta.material_mask.intersects(MaterialMask(MaterialMask::PREPARED_FOOD)) {
                    *has_any_cooked_food = true;
                } else {
                    *has_any_raw_food = true;
                }
            }
            // 原版口径：基础资源（木/石/黏土/矿石/纤维）与食物不计入城镇净值
            if def.meta.raw_category != "food" {
                item_worth_sum += quality.inventory_score(resources, &def.meta) as f32 * count as f32;
            }
        };

        for item in dropped_items {
            if item.build_voxels > 0 { fragment_slots += usize::from(item.stored_slot.is_some()); continue; }
            add_item(item.kind, item.quality, item.stored_slot.is_some(), 1, item.food);
        }
        let mut furn_worth_sum = 0.0f32;
        for f in furniture {
            if let Some(def) = resources.find(&f.uri).map(|id| resources.get(id))
                && def.meta.raw_category != "food" && f.delivery == crate::installation::Delivery::OnSite
            {
                furn_worth_sum += f.quality.inventory_score(resources, &def.meta) as f32;
            }
            if let Some(st) = &f.storage {
                for ci in &st.items {
                    if ci.build_voxels > 0 { fragment_slots += 1; continue; }
                    add_item(ci.resource_id(), ci.quality, true, ci.stacks_left, ci.food);
                }
            }
        }
        //余料占据真实货位，不能当成一整件出售或投入生产。
        self.stored_item_count += fragment_slots;
        item_worth_sum += furn_worth_sum;

        let bld_worth = buildings.iter().map(|site| site.net_worth(resources)).sum();
        self.net_worth_items = item_worth_sum.round() as u32;
        self.net_worth_buildings = bld_worth;
        self.net_worth_gold = gold;
        self.total_net_worth = self.net_worth_items + self.net_worth_buildings + self.net_worth_gold;
    }

    #[inline]
    pub fn count(&self, id: ResourceId) -> u32 {
        self.total_by_res.get(id.0 as usize).copied().unwrap_or(0)
    }
}
