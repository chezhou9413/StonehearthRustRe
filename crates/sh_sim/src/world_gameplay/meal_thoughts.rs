use sh_assets::vanilla::{ThoughtId, VanillaData};

use crate::entity::Citizen;
use crate::storage::ItemQuality;
use crate::survival::add_defined_thought;
use crate::ResourceId;

//续餐比较口味时始终重置时间窗，每吃完一道精品菜都单独记录品质奖励。
pub(super) fn finish(c: &mut Citizen, data: &VanillaData, food: ResourceId, quality: u8, item: ItemQuality) {
    let hours = data.constants.meals.thought_hours;
    let rules = &data.meal_thoughts;
    let replace = quality == 0 || !c.thoughts.iter().any(|t| {
        t.meal.as_ref().and_then(|m| m.taste).is_some_and(|(previous, _)| previous > quality)
    });
    c.thoughts.retain_mut(|t| t.continue_meal(replace, hours));

    let record = |c: &mut Citizen, id: ThoughtId, taste| {
        let def = data.traits_thoughts.get_thought(id);
        add_defined_thought(c, def, f32::MAX).record_serving(food, taste);
    };
    if replace {
        let taste = Some((quality, hours));
        if c.has_trait_uri("stonehearth:traits:goat") {
            record(c, if quality >= 5 { rules.goat_good } else { rules.goat_some }, taste);
        } else if quality == 0 && c.has_trait_uri("stonehearth:traits:carnivore") {
            record(c, rules.carnivore, taste);
        } else if quality == 0 && c.has_trait_uri("stonehearth:traits:herbivore") {
            record(c, rules.herbivore, taste);
        } else {
            for &id in &rules.flavors[usize::from(quality)] {
                record(c, id, taste);
            }
        }
        if c.has_trait_uri("stonehearth:traits:gourmand") {
            match quality {
                0..=2 => record(c, rules.offended, taste),
                5 | 6 => record(c, rules.pleased, taste),
                _ => {}
            }
        }
    }
    if item > ItemQuality::Normal {
        let index = item as usize - ItemQuality::Fine as usize;
        record(c, rules.item_quality[index], None);
    }
}
