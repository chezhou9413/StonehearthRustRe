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
    //已派工的居民在往返取料期间仍然占用工位。
    pub(super) fn claims<'a>(&'a self, world: &'a GameWorld) -> impl Iterator<Item = (usize, IVec3)> + 'a {
        world.citizens.iter().filter_map(|c| {
            let (BuildWorkKind::BuildVoxel { site_id, idx }, stand) = c.build_stand()? else { return None; };
            (site_id == self.id).then_some((idx, stand))
        })
    }

    //寻路完成或送料归来时使用已经落定的实际工位。
    pub(super) fn filter_stands(&self, world: &GameWorld, idx: usize, goals: &mut Vec<IVec3>) {
        self.exclude_claims(world, idx, goals, self.claims(world));
    }

    //不让两名工人互相站在对方待砌的位置。
    pub(super) fn exclude_claims(&self, world: &GameWorld, idx: usize, goals: &mut Vec<IVec3>,
        claims: impl Iterator<Item = (usize, IVec3)>) {
        let target = self.voxels[idx].world_cell;
        let mut taken = Vec::new();
        for (other, stand) in claims {
            if other == idx { continue; }
            if blocks(&world.terrain, target, stand) {
                goals.clear();
                return;
            }
            let cell = self.voxels[other].world_cell;
            goals.retain(|&p| !blocks(&world.terrain, cell, p));
            if goals.is_empty() { return; }
            if goals.contains(&stand) { taken.push(stand); }
        }
        if taken.is_empty() { return; }
        //只有狭窄的小构件确实没有其他落脚点时，才允许共享工位。
        let rules = world.resources.construction_rules();
        let height = rules.height[world.city_tier(self.owner).clamp(1, 3) as usize - 1];
        if self.plan.work_band(idx, height).1 >= rules.permits.reserve_stand_at || goals.iter().any(|p| !taken.contains(p)) {
            goals.retain(|p| !taken.contains(p));
        }
    }

    //薄墙和立柱沿同一列自下向上砌，楼板从选定格向周围铺开。
    fn batch(&self, idx: usize, height: i32, radius: i32, limit: usize, occupied: impl Fn(IVec3) -> bool) -> Vec<usize> {
        let mut out = vec![idx];
        let origin = self.voxels[idx].world_cell;
        let (lo, hi) = self.plan.bounds(idx);
        let available = |i: usize| {
            let v = &self.voxels[i];
            !v.placed && v.reserved_by.is_none() && self.plan.can_close(i) && !occupied(v.world_cell)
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
                        nearby.push((dist, !self.plan.is_core(i), i));
                    }
                }
            }
            nearby.sort_unstable();
            out.extend(nearby.into_iter().take(limit - 1).map(|(_, _, i)| i));
        }
        out
    }
}

impl GameWorld {
    //同一轮派工逐个落定预约。首选位置被占时，在已确认可达的候选里就近另选。
    pub(crate) fn claim_build_stand(&self, kind: BuildWorkKind, start: IVec3, goals: &mut Vec<IVec3>,
        preferred: Option<IVec3>) -> Option<IVec3> {
        if let BuildWorkKind::BuildVoxel { site_id, idx } = kind {
            let site = self.building(site_id)?;
            site.filter_stands(self, idx, goals);
        }
        preferred.filter(|p| goals.contains(p)).or_else(|| goals.iter().copied().min_by_key(|p| (*p - start).length_squared()))
    }
}

//砌墙或封顶前按寻路的实际净空避开居民和已预约的施工点。
fn blocks(terrain: &crate::VoxelWorld, cell: IVec3, feet: IVec3) -> bool {
    cell.x == feet.x && cell.z == feet.z && (0..terrain.stand_clearance(feet)).contains(&(cell.y - feet.y))
}

//选下一锤和实际落锤共用居民身体与施工站位的净空要求。
fn obstructs_worker(terrain: &crate::VoxelWorld, citizens: &[Citizen], cell: IVec3) -> bool {
    citizens.iter().any(|c| blocks(terrain, cell, c.cell_pos())
        || c.build_stand().is_some_and(|(_, p)| blocks(terrain, cell, p)))
}

//沿墙换列时不能占用别人往返取料时预留的工位，也不能在别人的目标上落脚。
fn wall_target(world: &GameWorld, index: usize, previous: usize, stand: IVec3, height: i32) -> Option<usize> {
    let site = &world.buildings[index];
    let plan = &site.plan;
    if plan.protected(stand) || plan.protected(stand + IVec3::Y)
        || site.claims(world).any(|(idx, p)| idx != previous
            && (p == stand || blocks(&world.terrain, site.voxels[idx].world_cell, stand))) { return None; }
    let last = &site.voxels[previous];
    //把工位偏移反过来枚举，最多查脚边能挥锤的 65 格，优先砌完当前高度段。
    super::hammer_stands(IVec3::ZERO).filter_map(|offset| {
        let cell = stand - offset;
        let idx = plan.work_at(cell)?;
        let v = &site.voxels[idx];
        if v.placed || v.reserved_by.is_some() || v.skip_until > world.sim_time || v.mat != last.mat
            || !matches!(v.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column)
            || !plan.can_close(idx) || !plan.retreat.avoids_closure(cell, stand)
            || !super::structural_support(&world.terrain, cell, v.kind) { return None; }
        let kind = BuildWorkKind::BuildVoxel { site_id: site.id, idx };
        super::stations::contact(world, index, kind, stand)?;
        (!obstructs_worker(&world.terrain, &world.citizens, cell)).then_some(idx)
    }).min_by_key(|&idx| {
        let cell = site.voxels[idx].world_cell;
        (cell.y > plan.work_band(idx, height).0, !plan.ready(idx), cell.y, (cell - last.world_cell).length_squared(), idx)
    })
}

//原位无墙格可砌时，只在寻路预算内试走一步。上下梯和台阶都按正常通行规则判断。
fn continue_wall(world: &GameWorld, index: usize, idx: usize, worker: usize, height: i32, budget: &mut usize)
    -> Option<(usize, IVec3)> {
    let c = &world.citizens[worker];
    if world.buildings[index].leaving_site(&world.terrain, c) || !c.backpack.is_empty()
        || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
        || !crate::ai::JobCapabilities::for_citizen(world, c).build { return None; }
    let start = c.cell_pos();
    let target = |p| wall_target(world, index, idx, p, height);
    if let Some(next) = target(start) { return Some((next, start)); }
    if *budget == 0 { return None; }
    *budget -= 1;
    let path = crate::pathfinder::nearby_path(&world.terrain, start, |from, _| from == start,
        |p| p != start && target(p).is_some())?;
    let stand = *path.last()?;
    Some((target(stand)?, stand))
}

//空闲居民挡住最后一个砌块时，请他离开墙线，正在工作的居民仍按自己的任务移动。
fn clear_stand(world: &mut GameWorld, index: usize, target: IVec3, budget: &mut usize) {
    let site = &world.buildings[index];
    let Some(other) = world.citizens.iter().enumerate().position(|(i, c)|
        blocks(&world.terrain, target, c.cell_pos()) && world.may_step_aside(i, site.owner)) else { return; };
    let start = world.citizens[other].cell_pos();
    let mut goals = super::stations::voxel_stands(&world.terrain, target);
    goals.retain(|&p| world.topology.are_connected(start, p)
        && !world.citizens.iter().any(|c| c.cell_pos() == p || c.build_stand().is_some_and(|(_, q)| p == q)));
    super::stations::prefer_clear(site, &mut goals);
    if !goals.is_empty() { world.step_aside(other, &goals, budget); }
}

//一轮只结算实际砌好的格子，仍能在原处继续挥锤时不重新排队寻路。
pub(super) fn finish(world: &mut GameWorld, site_id: u32, idx: usize, worker: usize, budget: &mut usize) -> bool {
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::finish"));
    let Some(index) = world.building_index(site_id) else { return false; };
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
    if !site.plan.can_close(idx) { return false; }
    let occupied = |cell| obstructs_worker(&world.terrain, &world.citizens, cell);
    if occupied(origin) {
        site.voxels[idx].skip_until = world.sim_time + 0.5;
        if *budget > 0 { clear_stand(world, index, origin, budget); }
        return false;
    }
    if !super::hammer_path(&world.terrain, stand, origin)
        || !super::structural_support(&world.terrain, origin, kind) {
        site.voxels[idx].skip_until = world.sim_time + 0.5;
        return false;
    }

    //只用本人的一件材料，最后一锤不足一批时只砌能支付的格数。
    let capacity = if site.free_build { rate } else {
        world.citizens[worker].build_capacity(world.resources.building_resource(mat).stacks) as usize
    };
    if capacity == 0 { return false; }
    //从备用工作面接入时仅砌有实支撑的这一格，其余砌块仍按原工序逐步解锁。
    let batch = if site.plan.ready(idx) {
        site.batch(idx, rules.height[tier], rules.distance, rate.saturating_add(1), occupied)
    } else { vec![idx] };
    //成批砌墙也不能一起封掉两条出口。整批有风险时仅尝试本工单的第一格。
    let mut cells: Vec<_> = batch.iter().take(rate.min(capacity)).map(|&i| site.voxels[i].world_cell).collect();
    if cells.len() > 1 && !site.safe_change(&world.terrain, &world.citizens, super::retreat::Change::Close(&cells), None) {
        cells.truncate(1);
    }
    if cells.len() == 1 && !site.safe_change(&world.terrain, &world.citizens, super::retreat::Change::Close(&cells), Some(origin)) {
        site.voxels[idx].skip_until = world.sim_time + 0.5;
        return false;
    }
    let count = cells.len();
    let structure = site.voxels[idx].structure;
    world.spatial.buildings.built(site, structure, count as u32, &world.resources);
    for &i in &batch[..count] {
        site.voxels[i].placed = true;
        site.plan.placed(i, &site.voxels);
    }
    if !site.free_build {
        let c = &mut world.citizens[worker];
        if c.carrying_voxels == 0 {
            let id = c.carrying.expect("砌筑整料需要工人持有建材");
            world.ledger.spend_material(c.hand_owner(), &world.resources, id, c.carrying_quality);
        }
        //一件最多 65536 格。本轮已砌至少一格，剩余格数可由余料字段保存。
        c.carrying_voxels = (capacity - count) as u16;
        if c.carrying_voxels == 0 {
            c.carrying = None;
            c.carrying_maker = None;
            c.carrying_component = None;
            c.carrying_quality = crate::storage::ItemQuality::Normal;
            c.carrying_food = Default::default();
        }
    }
    if !site.mesh_dirty {
        for p in &cells {
            if !site.changed_rows.contains(&p.y) { site.changed_rows.push(p.y); }
        }
    }
    site.missing_reason = None;
    for &p in &cells {
        if !world.terrain.get(p.x, p.y, p.z).is_air() {
            world.set_terrain_voxel(p, VoxelMaterial::Air);
        }
        world.terrain.add_built_solid(p);
        if kind == BuildVoxelKind::Road { world.terrain.set_road_cell(p + IVec3::Y, true); }
    }
    for p in cells {
        world.buildings[index].attach_stand(&world.terrain, p + IVec3::Y);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.encounter_subject(worker, crate::survival::TalkSubject::Building);

    let site = &world.buildings[index];
    if !site.free_build && world.citizens[worker].carrying.is_none() { return false; }
    let same_batch = batch.get(rate).copied().filter(|&i| {
        let v = &site.voxels[i];
        count == rate && super::hammer_path(&world.terrain, stand, v.world_cell)
            && super::structural_support(&world.terrain, v.world_cell, v.kind)
    });
    let (next, next_stand) = if let Some(next) = same_batch {
        (next, stand)
    } else if matches!(kind, BuildVoxelKind::Wall | BuildVoxelKind::Column) {
        let height = world.resources.construction_rules().height[tier];
        let Some(work) = continue_wall(world, index, idx, worker, height, budget) else { return false; };
        work
    } else { return false; };
    let v = &mut world.buildings[index].voxels[next];
    v.reserved_by = Some(who);
    let c = &mut world.citizens[worker];
    if next_stand != stand {
        c.path.push_back(next_stand);
        c.held_tool = None;
    }
    c.task = CitizenTask::BuildWork {
        stand: next_stand,
        kind: BuildWorkKind::BuildVoxel { site_id, idx: next },
        target_pos: v.world_cell.as_vec3() + Vec3::splat(0.5),
        remaining: duration,
        swing_timer: 0.0,
    };
    true
}
