use super::*;
use crate::VoxelWorld;
use crate::building::{LadderCell, ScaffoldCell, SiteVoxel};

impl<T> ListChanges<T> {
    //先撤销截掉的尾部和被替换的旧行，再登记新行。交换删除时不能误删刚移过来的实体。
    pub(super) fn visit(&self, old: &[T], present: bool, same: impl Fn(&T, &T) -> bool, mut edit: impl FnMut(usize, &T)) {
        if !present {
            for (i, item) in old.iter().enumerate().skip(self.len) { edit(i, item); }
        }
        for (i, new) in &self.rows {
            let previous = old.get(*i);
            if previous.is_some_and(|v| same(v, new)) { continue; }
            if present { edit(*i, new); }
            else if let Some(v) = previous { edit(*i, v); }
        }
    }
}

//道路通行标记位于路面上方，拆掉路面时同时撤销。
pub(super) fn voxel(terrain: &mut VoxelWorld, v: &SiteVoxel, present: bool) {
    if !v.placed { return; }
    if present { terrain.add_built_solid(v.world_cell); }
    else { terrain.remove_built_solid(v.world_cell); }
    if v.kind == BuildVoxelKind::Road { terrain.set_road_cell(v.world_cell + IVec3::Y, present); }
}

//只有已经搭好且尚未拆除的脚手架能站人。
pub(super) fn scaffold(terrain: &mut VoxelWorld, s: &ScaffoldCell, present: bool) {
    if !s.built || s.removed { return; }
    if present { terrain.add_built_scaffold(s.cell); }
    else { terrain.remove_built_scaffold(s.cell); }
}

//工地梯子只在实际搭拆时改变攀爬格。
pub(super) fn ladder(terrain: &mut VoxelWorld, l: &LadderCell, present: bool) {
    if !l.built || l.removed { return; }
    if present { terrain.add_built_ladder(l.cell); }
    else { terrain.remove_built_ladder(l.cell); }
}

//整栋替换时，施工阶段、材料和预约变动都不影响已建成的格子。
fn same_site(a: &ConstructionSite, b: &ConstructionSite) -> bool {
    let blocks = |v: &SiteVoxel| v.placed.then_some((v.world_cell, v.kind));
    let platforms = |s: &ScaffoldCell| (s.built && !s.removed).then_some(s.cell);
    let steps = |l: &LadderCell| (l.built && !l.removed).then_some(l.cell);
    a.voxels.iter().filter_map(blocks).eq(b.voxels.iter().filter_map(blocks))
        && a.scaffolds.iter().filter_map(platforms).eq(b.scaffolds.iter().filter_map(platforms))
        && a.ladders.iter().filter_map(steps).eq(b.ladders.iter().filter_map(steps))
}

//门锁、桥梁延伸和结界启停改变占地，库存与耐久变化不改变。
fn same_fixture(a: &PlacedFurniture, b: &PlacedFurniture) -> bool {
    a.built == b.built && (!a.built || a.id == b.id && a.owner == b.owner && a.uri == b.uri
        && a.cell == b.cell && a.yaw == b.yaw && a.blocks_walk == b.blocks_walk && a.locked == b.locked
        && a.gate_closed == b.gate_closed && a.extensions == b.extensions && (a.charge == 0) == (b.charge == 0))
}

impl WorldDomainDelta {
    //联机只增减本批变化的占地，不清空全图通行标记，也不重放未变的森林和矿石。
    pub(super) fn sync_occupancy(&self, world: &mut GameWorld) -> Result<(), String> {
        let terrain = &mut world.terrain;
        for present in [false, true] {
            if let Some(d) = &self.props {
                d.visit(&world.props, present, |a, b| a.kind == b.kind && a.pos == b.pos, |_, p| {
                    let (lo, hi) = p.kind.bounds(p.pos.floor().as_ivec3());
                    terrain.update_collision(lo, hi, present, false);
                });
            }
            if let Some(d) = &self.harvest_nodes {
                let layer = &mut world.spatial.harvest_nodes;
                d.visit(&world.harvest_nodes, present, |a, b| a.id == b.id && a.cell == b.cell, |i, n| {
                    if present {
                        world.harvest_index.ids.insert(n.id, i);
                        layer.insert(n.id as usize, n.cell.x, n.cell.z);
                    } else {
                        world.harvest_index.unregister(n.id);
                        layer.remove(n.id as usize, n.cell.x, n.cell.z);
                    }
                });
                d.visit(&world.harvest_nodes, present, |a, b| a.kind == b.kind && a.cell == b.cell, |_, n| {
                    let (lo, hi) = n.occupied_bounds();
                    terrain.update_harvest_space(lo, hi, present);
                    if let Some((min, end)) = n.collision_bounds() { terrain.update_collision(min, end, present, false); }
                });
            }
            if let Some(d) = &self.trapping_zones {
                d.visit(&world.trapping_zones, present, |a, b| a.traps.iter().map(|t| t.cell).eq(b.traps.iter().map(|t| t.cell)),
                    |_, zone| for t in &zone.traps { t.sync_occupancy(terrain, &world.resources, present); });
            }
            if let Some(d) = &self.standalone_ladders {
                d.visit(&world.standalone_ladders, present, |a, b| a.base == b.base && a.built == b.built, |_, l| {
                    for (dy, &built) in l.built.iter().enumerate() {
                        if !built { continue; }
                        let p = l.base + IVec3::Y * dy as i32;
                        if !present { terrain.remove_built_ladder(p); }
                        else if terrain.in_bounds(p.x, p.y, p.z) && !terrain.get(p.x, p.y, p.z).is_solid() {
                            terrain.add_built_ladder(p);
                        }
                    }
                });
            }
            if let Some(d) = &self.buildings {
                d.visit(&world.buildings, present, same_site, |_, site| {
                    for v in &site.voxels { voxel(terrain, v, present); }
                    for s in &site.scaffolds { scaffold(terrain, s, present); }
                    for l in &site.ladders { ladder(terrain, l, present); }
                });
            }
            for progress in &self.site_progress { progress.sync_occupancy(&world.buildings, terrain, present)?; }
            if let Some(d) = &self.furniture {
                d.visit(&world.furniture, present, same_fixture, |_, f| f.sync_occupancy(terrain, &world.resources, present));
            }
        }
        Ok(())
    }
}
