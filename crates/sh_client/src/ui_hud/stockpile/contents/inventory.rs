use super::*;

//计算箱柜堆叠中因过期或已开封而不可整件领取的件数。
fn non_intact_units(world: &GameWorld, kind: ResourceId, food: FoodState, stacks: u16) -> u32 {
    let count = u32::from(stacks);
    if count == 0 {
        return 0;
    }
    if food.expired(world.tick_count) {
        return count;
    }
    if let Some(spec) = world.resources.get(kind).meta.food.as_ref()
        && food.portions < food.full_portions(spec)
    {
        return 1;
    }
    0
}

//相同物品按品质、署名和剩余建材格数分组，单次遍历汇总可用数、占用数和食物信息。
pub(super) fn inventory(world: &GameWorld, store: Store<'_>) -> BTreeMap<StockKey, Stock> {
    let mut rows: BTreeMap<StockKey, Stock> = BTreeMap::new();
    match store {
        Store::Zone(zone) => {
            for it in &world.dropped_items {
                if !it.stored_slot.is_some_and(|s| world.stockpile_slots[s].zone_id == zone.id) {
                    continue;
                }
                let row = rows.entry((it.kind, it.quality, it.maker, it.build_voxels)).or_default();
                row.total += 1;
                row.food.record(world, it.kind, it.food, 1);
                if it.reserved_by.is_some() {
                    row.occupied += 1;
                } else if world.intact_unit(it) {
                    row.free += 1;
                    row.source.get_or_insert(ItemSource::Ground(it.id));
                } else if it.build_voxels == 0 {
                    row.unusable_food += 1;
                }
            }
        }
        Store::Box(f, st) => {
            for it in &st.items {
                let kind = it.resource_id();
                let row = rows.entry((kind, it.quality, it.maker, it.build_voxels)).or_default();
                row.total += u32::from(it.stacks_left);
                if it.build_voxels > 0 {
                    row.box_fragment = true;
                } else {
                    row.food.record(world, kind, it.food, it.stacks_left);
                    row.unusable_food += non_intact_units(world, kind, it.food, it.stacks_left);
                }
            }
            for (_, it) in &st.installation_claims {
                let kind = it.resource_id();
                let row = rows.entry((kind, it.quality, it.maker, it.build_voxels)).or_default();
                let count = u32::from(it.stacks_left);
                row.total += count;
                row.occupied += count;
                if it.build_voxels > 0 {
                    row.box_fragment = true;
                } else {
                    row.food.record(world, kind, it.food, it.stacks_left);
                }
            }
            for (index, units) in world.available_container_units(f.owner, f.id) {
                let it = st.items[index];
                if let Some(row) = rows.get_mut(&(it.resource_id(), it.quality, it.maker, 0)) {
                    row.free += units;
                    row.source = Some(ItemSource::Container(f.id, it.quality, it.maker));
                }
            }
            for (&(_, _, _, voxels), row) in &mut rows {
                if voxels == 0 {
                    //箱柜整件数扣除可领数、不可整领食物数与安装占位，即为任务预约占用数。
                    let intact_in_box = row.total.saturating_sub(row.occupied + row.unusable_food);
                    row.occupied += intact_in_box.saturating_sub(row.free);
                }
            }
        }
    }
    rows
}
