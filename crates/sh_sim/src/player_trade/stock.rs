use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};

//按资源和品质合并后的交易交割需求表。
pub(super) type Needs = BTreeMap<(ResourceId, ItemQuality), u32>;

//单方玩家已核对足额的待取货清单。
pub(super) struct Plan {
    owner: u8,
    boxes: Vec<(usize, usize, u32)>,
    drops: Vec<usize>,
    accounts: Vec<(ResourceId, String, u32)>,
}

impl Plan {
    //只读核对单方库存并规划取货来源，任一项不足则返回 None。
    pub(super) fn prepare(world: &GameWorld, owner: u8, mut needs: Needs) -> Option<Self> {
        let mut boxes = Vec::new();
        if needs.is_empty() {
            return Some(Self { owner, boxes, drops: Vec::new(), accounts: Vec::new() });
        }
        for lot in world.ready_box_units(owner) {
            if let Entry::Occupied(mut entry) = needs.entry((lot.kind, lot.quality)) {
                let take = (*entry.get()).min(lot.units);
                *entry.get_mut() -= take;
                if *entry.get() == 0 { entry.remove(); }
                boxes.push((lot.furniture, lot.slot, take));
                if needs.is_empty() { break; }
            }
        }

        let mut drops = Vec::new();
        if !needs.is_empty() {
            for (idx, d) in world.dropped_items.iter().enumerate() {
                if d.reserved_by.is_some() || world.drop_owner(d) != owner || !world.intact_unit(d) {
                    continue;
                }
                if let Entry::Occupied(mut entry) = needs.entry((d.kind, d.quality)) {
                    *entry.get_mut() -= 1;
                    if *entry.get() == 0 { entry.remove(); }
                    drops.push(idx);
                    if needs.is_empty() { break; }
                }
            }
        }

        let mut accounts = Vec::new();
        if !needs.is_empty() {
            world.visit_available_reserves(owner, |key, kind, free| {
                if let Entry::Occupied(mut entry) = needs.entry((kind, ItemQuality::Normal)) {
                    let take = (*entry.get()).min(free);
                    *entry.get_mut() -= take;
                    if *entry.get() == 0 { entry.remove(); }
                    accounts.push((kind, key.to_owned(), take));
                }
            });
            if !needs.is_empty() { return None; }
        }

        Some(Self { owner, boxes, drops, accounts })
    }

    //按双方预检计划一次性取出交易货物，返回 from 与 to 各自交出的物品。
    pub(super) fn exchange(world: &mut GameWorld, from: Self, to: Self) -> (Vec<CarriedItem>, Vec<CarriedItem>) {
        let mut from_items = Vec::new();
        let mut to_items = Vec::new();
        take_boxes(world, from.boxes, &mut from_items);
        take_boxes(world, to.boxes, &mut to_items);
        take_drops(world, from.drops, to.drops, &mut from_items, &mut to_items);
        for item in &from_items { world.workshop_item_used(from.owner, item.resource_id()); }
        for item in &to_items { world.workshop_item_used(to.owner, item.resource_id()); }
        take_accounts(world, from.owner, from.accounts, &mut from_items);
        take_accounts(world, to.owner, to.accounts, &mut to_items);
        (from_items, to_items)
    }
}

//按家具和货位倒序从箱柜取货，避免货位移除导致下标失效。
fn take_boxes(world: &mut GameWorld, mut boxes: Vec<(usize, usize, u32)>, out: &mut Vec<CarriedItem>) {
    boxes.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| b.1.cmp(&a.1)));
    for (fi, slot, count) in boxes {
        for _ in 0..count {
            let item = world.furniture[fi].storage.as_mut().unwrap().take_unit_at(slot, &world.resources);
            out.push(item);
        }
    }
}

//合并双方地面物品下标并倒序移除，同时释放占用的堆放槽位。
fn take_drops(
    world: &mut GameWorld,
    from_drops: Vec<usize>,
    to_drops: Vec<usize>,
    from_items: &mut Vec<CarriedItem>,
    to_items: &mut Vec<CarriedItem>,
) {
    let mut drops = Vec::with_capacity(from_drops.len() + to_drops.len());
    drops.extend(from_drops.into_iter().map(|idx| (idx, false)));
    drops.extend(to_drops.into_iter().map(|idx| (idx, true)));
    if !drops.is_empty() { world.spatial.layout.items += 1; }
    drops.sort_unstable_by_key(|d| std::cmp::Reverse(d.0));
    for (idx, is_to) in drops {
        let d = world.dropped_items.swap_remove(idx);
        if let Some(slot) = d.stored_slot {
            world.stockpile_slots[slot].occupied_by = None;
        }
        let item = d.as_carried();
        if is_to { to_items.push(item); } else { from_items.push(item); }
    }
}

//扣减未预约的账本余额并生成对应的普通品质单件。
fn take_accounts(
    world: &mut GameWorld,
    owner: u8,
    accounts: Vec<(ResourceId, String, u32)>,
    out: &mut Vec<CarriedItem>,
) {
    for (kind, key, count) in accounts {
        world.consume_reserve(owner, &key, count);
        for _ in 0..count {
            let mut item = CarriedItem::new(kind, ItemQuality::Normal, 1);
            item.food = crate::scheduler::fresh_food(world, kind);
            out.push(item);
        }
    }
}
