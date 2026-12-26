use crate::hauling::{destination_stands, encode_container_slot};
use crate::nav::FailureCooldowns;
use crate::GameWorld;
use glam::{IVec3, Vec3};
use std::collections::{HashMap, HashSet};

//先送背包里第一件有去处的货，同一件货按距离和输出箱偏好选仓位。
pub(super) fn choose(world: &GameWorld, i: usize) -> Option<(usize, usize, IVec3)> {
    let c = &world.citizens[i];
    //同种成品共用过滤结果，记录首件的位置，交接时才调整背包。
    let mut kinds = Vec::new();
    for (bag_idx, item) in c.craft_pack.iter().enumerate() {
        let kind = item.resource_id();
        if !kinds.iter().any(|&(_, id)| id == kind) {
            kinds.push((bag_idx, kind));
        }
    }

    let start = c.cell_pos();
    //临时工作台刚占住脚下格时，从实际能迈出的邻格判断连通性。
    let exits = (world.topology.region_of(start) == 0)
        .then(|| crate::scheduler::adjacent_preferred_cells(&world.terrain, start));
    let departures = exits.as_deref().unwrap_or(std::slice::from_ref(&start));
    let mut best: Option<(usize, usize, IVec3)> = None;
    let mut nearest = f32::INFINITY;
    let output_bias = world.resources.workshop_rules().settings.output_box_distance_factor.powi(2);
    let mut consider = |bag_idx: usize, slot: usize, cell: IVec3, factor: f32| {
        let distance = c.pos.distance_squared(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)) * factor;
        if best.is_some_and(|(first, _, _)| (bag_idx, distance) >= (first, nearest))
            || world.cooldowns.is_cooling(FailureCooldowns::pack_cell(10, cell), world.tick_count) {
            return;
        }
        let goals = destination_stands(world, slot, cell);
        if departures.iter().any(|&p| world.topology.any_connected(p, &goals)) {
            best = Some((bag_idx, slot, cell));
            nearest = distance;
        }
    };

    let closed = world.unavailable_cabinets();
    let filters = world.job_definition(c.owner, c.job).map_or(&[][..], |j| j.output_filters.as_slice());
    for (idx, f) in world.furniture.iter().enumerate() {
        if !f.built || f.owner != c.owner || closed.contains(&f.id) { continue; }
        let Some(st) = &f.storage else { continue; };
        if st.free_slots() == 0 || !world.public_cabinet(f) { continue; }
        if let Some(&(bag_idx, _)) = kinds.iter().find(|&&(_, kind)| st.accepts_product(kind, &world.resources, filters)) {
            let factor = if st.is_output_box { output_bias } else { 1.0 };
            consider(bag_idx, encode_container_slot(idx), f.cell, factor);
        }
    }

    //每个堆场只查一次过滤器，场内所有空格共用结果。
    let zones: HashMap<_, usize> = world
        .stockpile_zones
        .iter()
        .filter(|z| z.owner == c.owner)
        .filter_map(|z| {
            let &(bag_idx, _) = kinds
                .iter()
                .find(|&&(_, kind)| z.filter.accepts(kind, &world.resources))?;
            Some((z.id, bag_idx))
        })
        .collect();
    if !zones.is_empty() {
        let occupied: HashSet<_> = world
            .dropped_items
            .iter()
            .filter(|d| d.stored_slot.is_none())
            .map(|d| d.cell)
            .collect();
        for (idx, slot) in world.stockpile_slots.iter().enumerate() {
            if !slot.is_available() {
                continue;
            }
            let Some(&bag_idx) = zones.get(&slot.zone_id) else {
                continue;
            };
            let p = slot.cell;
            if !occupied.contains(&p)
                && !world.construction_at(p)
                && world.terrain.is_walkable(p.x, p.y, p.z)
            {
                consider(bag_idx, idx, p, 1.0);
            }
        }
    }

    best
}
