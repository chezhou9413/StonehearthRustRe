use super::{Destination, HaulOffers, HaulSource, Pickup};
use crate::hauling::{decode_container_idx, encode_container_slot, is_container_slot};
use crate::nav::FailureCooldowns;
use crate::scheduler::adjacent_or_self_cells;
use crate::GameWorld;
use glam::IVec3;

impl HaulOffers {
    //货位本身和四邻都能交接，矿道口的邻格可能属于另一片连通区。
    fn reachable(&self, world: &GameWorld, slot: usize, region: u32) -> bool {
        region != 0 && self.regions[slot].get_or_init(|| {
            let mut ids = [0; 5];
            for (id, pos) in ids.iter_mut().zip(adjacent_or_self_cells(&world.terrain, world.stockpile_slots[slot].cell)) {
                *id = world.topology.region_of(pos);
            }
            ids
        }).contains(&region)
    }

    //同一派工轮次只会新增货位预约。按输入箱和普通仓分别缓存，满载后重选最近可达位置。
    pub(super) fn destination(&mut self, world: &GameWorld, region: u32, idx: usize, input: bool) -> Option<(usize, f32)> {
        let p = &self.pickups[idx];
        let key = (idx, region, input);
        if let Some(&cached) = self.destinations.get(&key) {
            let (slot, d) = cached?;
            let free = if is_container_slot(slot) {
                let st = world.furniture[decode_container_idx(slot)].storage.as_ref().unwrap();
                st.free_slots() > 0 && st.accepts(p.kind, &world.resources)
            } else { world.stockpile_slots[slot].is_available() };
            if free { return Some((slot, d)); }
        }
        let mut best = None;
        let mut nearest = f32::INFINITY;
        for oc in &self.containers {
            if oc.owner != p.owner || oc.is_input_bin != input
                || !matches!(p.source, HaulSource::Ground(_)) && oc.furn_idx == p.index { continue; }
            let dist = (oc.cell - p.cell).length_squared() as f32;
            if dist >= nearest { continue; }
            let st = world.furniture[oc.furn_idx].storage.as_ref().unwrap();
            if Destination::of(st) < p.destination || st.free_slots() == 0 || !st.accepts(p.kind, &world.resources)
                || !oc.stands(world).iter().any(|&cell| world.topology.region_of(cell) == region) { continue; }
            nearest = dist;
            best = Some(encode_container_slot(oc.furn_idx));
        }
        if !input {
            let pos = p.cell.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
            for zone in &self.zones {
                if zone.owner != p.owner || !zone.filter.accepts(p.kind, &world.resources)
                    || pos.distance_squared(pos.clamp(zone.min, zone.max)) >= nearest { continue; }
                for &(idx, loose) in &zone.slots {
                    let s = &world.stockpile_slots[idx];
                    if !s.is_available() || loose == 1
                        && (s.cell != p.cell || !matches!(p.source, HaulSource::Ground(_))) { continue; }
                    let dist = (s.cell - p.cell).length_squared() as f32;
                    if dist >= nearest || !self.reachable(world, idx, region) { continue; }
                    best = Some(idx);
                    nearest = dist;
                }
            }
        }
        let result = best.map(|slot| (slot, nearest));
        self.destinations.insert(key, result);
        result
    }

    //同一趟只往同一箱柜或堆场送货，每件都要先取得独立容量并核对交接站位连通性。
    pub(super) fn extra_slots(&self, world: &GameWorld, slot: usize, feet: IVec3, limit: usize) -> Vec<usize> {
        if limit == 0 { return Vec::new(); }
        if is_container_slot(slot) {
            let st = world.furniture[decode_container_idx(slot)].storage.as_ref().unwrap();
            return vec![slot; limit.min(st.free_slots().saturating_sub(1))];
        }
        let region = world.topology.region_of(feet);
        let main = &world.stockpile_slots[slot];
        let zone = self.zones.iter().find(|zone| zone.zone_id == main.zone_id).unwrap();
        zone.nearest(world, slot, limit, |i| self.reachable(world, i, region))
    }

    //先查地面，再查公共箱柜。只在最初货源周围搜索，不随每次拾取继续扩张范围。
    pub(super) fn nearby(&self, world: &GameWorld, region: u32, main: &Pickup, slot: usize, slots: &[usize], mut room: usize) -> Vec<(usize, usize)> {
        let dest = is_container_slot(slot).then(|| &world.furniture[decode_container_idx(slot)]);
        let target = dest.and_then(|f| f.storage.as_ref());
        let destination = target.map_or(Destination::Storage, Destination::of);
        let filter = if target.is_none() {
            world.stockpile_zones.iter().find(|z| z.id == world.stockpile_slots[slot].zone_id).map(|z| z.filter)
        } else { None };
        let mut candidates = Vec::new();
        let radius = world.resources.hauling.pickup_radius;
        let origin = main.cell;
        for x in origin.x.div_euclid(radius)-1..=origin.x.div_euclid(radius)+1 {
            for z in origin.z.div_euclid(radius)-1..=origin.z.div_euclid(radius)+1 {
                for &idx in self.grid.entries(main.owner, x, z) {
                    let p = &self.pickups[idx];
                    let d = (p.cell - origin).length_squared();
                    if d > radius * radius || destination < p.destination
                        || dest.is_some_and(|f| f.id == p.source.id())
                        || world.cooldowns.is_cooling(FailureCooldowns::pack_id(2, p.source.id()), world.tick_count) { continue; }
                    if !target.is_some_and(|s| s.accepts(p.kind, &world.resources))
                        && !filter.is_some_and(|f| f.accepts(p.kind, &world.resources)) { continue; }
                    let units = p.available(world, &self.boxes).saturating_sub(usize::from(p.source == main.source));
                    if units > 0 { candidates.push((matches!(p.source, HaulSource::Box { .. }), d, idx, units)); }
                }
            }
        }
        if candidates.is_empty() { return Vec::new(); }
        //先检查能装下的最近几件。只有遇到断路，才给剩余候选排序。
        let nearest = slots.len().min(candidates.len());
        if nearest < candidates.len() { candidates.select_nth_unstable(nearest); }
        candidates[..nearest].sort_unstable();
        let mut extra = Vec::new();
        for pos in 0..candidates.len() {
            if pos == nearest { candidates[nearest..].sort_unstable(); }
            let (_, _, idx, units) = candidates[pos];
            let weight = world.resources.carry_weight(self.pickups[idx].kind);
            if weight > room || self.pickups[idx].goals(world, region).next().is_none() { continue; }
            for _ in 0..units.min(room / weight) {
                room -= weight;
                extra.push((idx, slots[extra.len()]));
                if room == 0 || extra.len() == slots.len() { return extra; }
            }
        }
        extra
    }
}
