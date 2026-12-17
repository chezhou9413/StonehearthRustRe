use glam::{IVec3, Vec3};
use sh_assets::building_template::BuildVoxelKind;

use crate::building::{BuildWorkKind, ConstructionSite};
use crate::entity::{Citizen, CitizenTask};
use crate::voxel_world::VoxelMaterial;
use crate::GameWorld;

impl Citizen {
    //施工和往返领取材料期间属于同一工位预约。
    pub(crate) fn build_stand(&self) -> Option<(BuildWorkKind, IVec3)> {
        match self.task {
            CitizenTask::BuildWork { kind, stand, .. } => Some((kind, stand)),
            CitizenTask::WorkSupply(trip) => trip.build_stand(),
            _ => None,
        }
    }
}

impl ConstructionSite {
    //同一施工块内检查实际站位。不同层的同一列可以各自施工。
    pub(super) fn stand_available(&self, workers: &[Citizen], idx: usize, stand: IVec3) -> bool {
        workers.iter().all(|c| {
            let Some((BuildWorkKind::BuildVoxel { site_id, idx: other }, pos)) = c.build_stand() else {
                return true;
            };
            //同一砌块只发一份预约，送料回程仍可沿用自己的工位。
            pos != stand || site_id != self.id || other == idx || self.plan.group[other] != self.plan.group[idx]
        })
    }

    //薄墙和立柱沿同一列自下向上砌，楼板从选定格向周围铺开。
    fn batch(&self, idx: usize, height: i32, radius: i32, limit: usize, occupied: impl Fn(IVec3) -> bool) -> Vec<usize> {
        let mut out = vec![idx];
        let origin = self.voxels[idx].world_cell;
        let (lo, hi) = self.plan.bounds(idx);
        let available = |i: usize| {
            let v = &self.voxels[i];
            !v.placed && v.reserved_by.is_none() && !occupied(v.world_cell)
        };
        if lo.x == hi.x || lo.z == hi.z {
            let (top, _) = self.plan.work_band(idx, height);
            for y in origin.y + 1..=top.min(origin.y.saturating_add(height - 1)) {
                let Some(i) = self.plan.neighbor(idx, origin.with_y(y)) else { break; };
                if !available(i) { break; }
                out.push(i);
                if out.len() >= limit { break; }
            }
        } else {
            let mut nearby = Vec::new();
            let span = (hi - lo).max_element().min(radius);
            for z in (origin.z - span).max(lo.z)..=(origin.z + span).min(hi.z) {
                for x in (origin.x - span).max(lo.x)..=(origin.x + span).min(hi.x) {
                    let p = IVec3::new(x, origin.y, z);
                    let dist = (p - origin).length_squared();
                    if dist == 0 || dist > radius * radius { continue; }
                    if let Some(i) = self.plan.neighbor(idx, p) && available(i) {
                        nearby.push((dist, i));
                    }
                }
            }
            nearby.sort_unstable();
            out.extend(nearby.into_iter().take(limit - 1).map(|(_, i)| i));
        }
        out
    }
}

impl GameWorld {
    //并行寻路可能选中同一站位，依派工次序确认本轮的独占位置。
    pub(crate) fn can_start_build_at(&self, kind: BuildWorkKind, stand: IVec3) -> bool {
        let BuildWorkKind::BuildVoxel { site_id, idx } = kind else { return true; };
        let Some(site) = self.buildings.iter().find(|s| s.id == site_id) else { return false; };
        let rules = self.resources.construction_rules();
        let height = rules.height[self.city_tier(site.owner).clamp(1, 3) as usize - 1];
        site.plan.work_band(idx, height).1 < rules.permits.reserve_stand_at
            || site.stand_available(&self.citizens, idx, stand)
    }
}

//一轮只结算实际砌好的格子，仍能在原处继续挥锤时不重新排队寻路。
pub(super) fn finish(world: &mut GameWorld, site_id: u32, idx: usize, worker: usize) -> bool {
    let Some(index) = world.buildings.iter().position(|s| s.id == site_id) else { return false; };
    let tier = world.city_tier(world.buildings[index].owner).clamp(1, 3) as usize - 1;
    let rules = world.resources.construction_rules();
    let duration = rules.duration;
    let rate = rules.rate[tier];
    let who = world.citizens[worker].id;
    let stand = world.citizens[worker].cell_pos();
    let site = &mut world.buildings[index];
    let primary = &mut site.voxels[idx];
    if primary.placed || primary.reserved_by != Some(who) { return false; }
    primary.reserved_by = None;
    let (origin, kind, mat) = (primary.world_cell, primary.kind, primary.mat);
    site.prepare_plan(&world.terrain, &world.resources);
    let occupied = |cell| world.citizens.iter().any(|c| {
        let covers = |feet| cell == feet || cell == feet + IVec3::Y;
        covers(c.cell_pos()) || c.build_stand().is_some_and(|(_, pos)| covers(pos))
    });
    if !site.plan.ready(idx) || !super::hammer_path(&world.terrain, stand, origin)
        || !super::structural_support(&world.terrain, origin, kind) || occupied(origin) {
        site.voxels[idx].skip_until = world.sim_time + 0.5;
        return false;
    }

    //只用本人的一件材料，最后一锤不足一批时只砌能支付的格数。
    let capacity = if site.free_build { rate } else {
        world.citizens[worker].build_capacity(world.resources.building_resource(mat).stacks) as usize
    };
    if capacity == 0 { return false; }
    let batch = site.batch(idx, rules.height[tier], rules.distance, rate.saturating_add(1), occupied);
    let mut placed = Vec::new();
    for &i in batch.iter().take(rate.min(capacity)) {
        let v = &mut site.voxels[i];
        v.placed = true;
        site.plan.placed(i, v);
        placed.push((v.world_cell, v.kind == BuildVoxelKind::Road));
    }
    if !site.free_build {
        let c = &mut world.citizens[worker];
        //一件最多 65536 格。本轮已砌至少一格，剩余格数可由余料字段保存。
        c.carrying_voxels = (capacity - placed.len()) as u16;
        if c.carrying_voxels == 0 {
            c.carrying = None;
            c.carrying_maker = None;
            c.carrying_component = None;
            c.carrying_quality = crate::storage::ItemQuality::Normal;
            c.carrying_food = Default::default();
        }
    }
    site.mesh_dirty = true;
    site.missing_reason = None;
    for (p, road) in placed {
        if !world.terrain.get(p.x, p.y, p.z).is_air() {
            world.set_terrain_voxel(p, VoxelMaterial::Air);
        }
        world.terrain.add_built_solid(p);
        if road { world.terrain.set_road_cell(p + IVec3::Y, true); }
    }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.encounter_subject(worker, crate::survival::TalkSubject::Building);

    let Some(&next) = batch.get(rate) else { return false; };
    let site = &mut world.buildings[index];
    let v = &mut site.voxels[next];
    if !site.free_build && world.citizens[worker].carrying.is_none()
        || !super::hammer_path(&world.terrain, stand, v.world_cell)
        || !super::structural_support(&world.terrain, v.world_cell, v.kind) { return false; }
    v.reserved_by = Some(who);
    world.citizens[worker].task = CitizenTask::BuildWork {
        stand,
        kind: BuildWorkKind::BuildVoxel { site_id, idx: next },
        target_pos: v.world_cell.as_vec3() + Vec3::splat(0.5),
        remaining: duration,
        swing_timer: 0.0,
    };
    true
}
