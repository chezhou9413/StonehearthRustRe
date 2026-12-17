use std::collections::{HashMap, HashSet};

use crate::storage::ItemQuality;
use crate::{GameWorld, ResourceId};

type StockKey = (u32, ResourceId, ItemQuality);

//预约按箱柜、品种和品质登记，实际占用的货位只在本轮清点中有效。
#[derive(Default)]
pub(super) struct HeldFood {
    pub opened: bool,
    pub units: u32,
}

//领餐先用开封的余餐，再和工坊、搬运一起按到期顺序占用整件。
pub(super) fn food_holds(
    world: &GameWorld,
    owner: u8,
    container: Option<u32>,
    meals: HashMap<StockKey, u32>,
    graded: &mut HashMap<StockKey, u32>,
) -> HashMap<(u32, usize), HeldFood> {
    let mut held = HashMap::<_, HeldFood>::new();
    let mut groups = HashMap::new();
    for &key in meals.keys() {
        groups.insert(key, Vec::new());
    }
    for (&key, &count) in graded.iter() {
        if count > 0 && container.is_none_or(|id| key.0 == id) && world.resources.get(key.1).meta.decay.is_some() {
            groups.entry(key).or_default();
        }
    }
    if groups.is_empty() { return held; }

    //只扫描有预约的箱柜，一叠物品按整件数处理。
    let cabinets: HashSet<_> = groups.keys().map(|key| key.0).collect();
    for f in &world.furniture {
        let Some(storage) = &f.storage else { continue };
        if f.owner != owner || !f.built || !cabinets.contains(&f.id) { continue; }
        for (slot, it) in storage.items.iter().enumerate() {
            let key = (f.id, it.resource_id(), it.quality);
            let Some(lots) = groups.get_mut(&key) else { continue };
            if it.stacks_left == 0 || it.build_voxels > 0 || it.food.expired(world.tick_count) { continue; }
            let units = world.intact_stack_units(it);
            let opened = it.food.portions > 0 && units < u32::from(it.stacks_left);
            lots.push((it.food.expiry_order(), slot, units, opened));
        }
    }

    for (key, mut lots) in groups {
        lots.sort_unstable_by_key(|&(expiry, slot, ..)| (expiry, slot));
        let mut diners = meals.get(&key).copied().unwrap_or(0);
        for &(_, slot, _, opened) in &lots {
            if diners == 0 { break; }
            if opened {
                held.entry((key.0, slot)).or_default().opened = true;
                diners -= 1;
            }
        }
        //从通用预约表移出本组，后续按货位统计时不能再扣一遍。
        let mut need = diners + graded.remove(&key).unwrap_or(0);
        for (_, slot, units, _) in lots {
            if need == 0 { break; }
            if units == 0 { continue; }
            let take = units.min(need);
            held.entry((key.0, slot)).or_default().units = take;
            need -= take;
        }
    }
    held
}
