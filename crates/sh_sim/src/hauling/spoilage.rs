use std::collections::{HashMap, HashSet};
use crate::{CitizenTask, GameWorld};
use super::{HaulSource, release_dest_lock, skip_pickup};

//同一货架上的整件按品质替代，先保留已经在取的货，再分配顺路件。
pub(crate) fn reconcile_haul_stock(world: &mut GameWorld, affected: &HashSet<u32>) {
    let changed = |source: HaulSource| matches!(source,
        HaulSource::Box { id, voxels: 0, .. } if affected.contains(&id));
    let mut waiting = Vec::new();
    let mut seen = HashSet::new();
    let mut stock = HashMap::new();
    for (i, c) in world.citizens.iter().enumerate() {
        let mut interested = false;
        for source in c.haul_sources().filter(|&source| changed(source)) {
            interested = true;
            let id = source.id();
            if seen.insert(id) {
                for (key, n) in world.haul_balance(c.work_player(), id) {
                    *stock.entry(key).or_insert(0u32) += n;
                }
            }
        }
        if interested { waiting.push((c.path.len(), c.id, i)); }
    }
    waiting.sort_unstable();
    let mut claim = |source| {
        if !changed(source) { return true; }
        let Some(n) = stock.get_mut(&source) else { return false };
        if *n == 0 { return false; }
        *n -= 1;
        true
    };
    let mut missing = Vec::new();
    for &(_, _, i) in &waiting {
        let c = &world.citizens[i];
        if let CitizenTask::HaulPickup { source, slot_idx } | CitizenTask::PickingUp { source, slot_idx, .. } = c.task
            && c.carrying.is_none() && !claim(source) {
            missing.push((i, source, slot_idx));
        }
    }
    //先释放多出的顺路预约，再让缺货的居民接手同趟仍然可取的货。
    for (_, cid, i) in waiting {
        world.citizens[i].haul_stops.retain(|stop| {
            if stop.source.is_none_or(&mut claim) { return true; }
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, stop.slot_idx, cid);
            false
        });
    }
    for (i, source, slot) in missing { skip_pickup(world, i, source, slot); }
}
