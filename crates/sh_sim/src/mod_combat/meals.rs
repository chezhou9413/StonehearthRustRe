use super::{GameWorld, Unit};
use crate::{Citizen, ResourceId};
use crate::storage::ItemQuality;

impl GameWorld {
    //同一份食物既有喜欢的食材又有不耐受成分时，忌口优先。
    pub(crate) fn meal_preference(&self, c: &Citizen, item: ResourceId) -> i8 {
        let defs = &self.resources.abilities;
        let Some(rows) = defs.by_food.get(&item) else { return 0 };
        let mut result = 0;
        for &idx in rows {
            let taste = &defs.tastes[idx];
            if c.has_trait_uri(&taste.trait_uri) {
                if taste.preference < 0 { return -1; }
                result = taste.preference;
            }
        }
        result
    }

    //完整摄入后才结算特质和心情。提早离席或打断取水不会触发。
    pub(crate) fn finish_taste(&mut self, i: usize, item: ResourceId, quality: ItemQuality) {
        if self.resources.abilities.tastes.is_empty() { return; }
        let resources = self.resources.clone();
        let defs = &resources.abilities;
        let Some(rows) = defs.by_food.get(&item) else { return };
        let cat = &resources.vanilla.as_ref().unwrap().traits_thoughts;
        let c = &self.citizens[i];
        let (owner, id, preference) = (c.owner, c.id, self.meal_preference(c, item));
        if preference == 0 { return; }
        let duration = resources.modifiers.for_item(item).food_buff_duration[quality as usize - 1];
        for &idx in rows {
            let taste = &defs.tastes[idx];
            if taste.preference != preference || !self.citizens[i].has_trait_uri(&taste.trait_uri) { continue; }
            let thought = cat.get_thought(taste.thought);
            crate::survival::add_defined_thought(&mut self.citizens[i], thought, 0.5);
            if let Some(slot) = taste.status { self.set_mod_status_scaled(owner, id, Unit::citizen(id), slot, false, duration); }
        }
    }

    //食物使用实际单份的效果，容器只消耗一份。
    pub(crate) fn finish_meal_statuses(&mut self, i: usize, food: ResourceId, quality: ItemQuality) {
        if self.resources.abilities.meal_statuses.is_empty() && self.resources.abilities.tastes.is_empty() { return; }
        let resources = self.resources.clone();
        let (owner, id) = (self.citizens[i].owner, self.citizens[i].id);
        let duration = resources.modifiers.for_item(food).food_buff_duration[quality as usize - 1];
        if let Some(statuses) = resources.abilities.meal_statuses.get(&food) {
            for &slot in statuses { self.set_mod_status_scaled(owner, id, Unit::citizen(id), slot, false, duration); }
        }
        self.finish_taste(i, food, quality);
    }
}
