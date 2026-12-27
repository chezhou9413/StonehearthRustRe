use sh_assets::i18n::ExpectText as _;
use glam::{IVec3, Vec3};
use sh_assets::building_template::BuildVoxelKind;

use crate::building::{BuildWorkKind, ConstructionSite};
use crate::entity::{Citizen, CitizenTask};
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

    //从落锤点沿同一层向外砌筑。只接相邻的同一构件，不能跨过洞口、预约或未填的墙芯。
    fn batch(&self, idx: usize, radius: i32, limit: usize, now: f32, occupied: impl Fn(IVec3) -> bool) -> Vec<usize> {
        let mut out = vec![idx];
        let origin = self.voxels[idx].world_cell;
        let mut cursor = 0;
        while cursor < out.len() && out.len() < limit {
            let p = self.voxels[out[cursor]].world_cell;
            cursor += 1;
            for d in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                let q = p + d;
                if (q - origin).length_squared() > radius * radius { continue; }
                let Some(i) = self.plan.neighbor(idx, q) else { continue; };
                let v = &self.voxels[i];
                if v.placed || v.reserved_by.is_some() || v.skip_until > now || out.contains(&i)
                    || !self.plan.can_close(i) || occupied(q) { continue; }
                out.push(i);
                if out.len() == limit { break; }
            }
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

//沿本层续砌时避开其他工人的工位和目标。最低层收口后才能直接转入上一层。
fn next_target(world: &GameWorld, index: usize, previous: usize, stand: IVec3) -> Option<usize> {
    let site = &world.buildings[index];
    let plan = &site.plan;
    if plan.protected(stand) || plan.protected(stand + IVec3::Y)
        || site.claims(world).any(|(idx, p)| idx != previous
            && (p == stand || blocks(&world.terrain, site.voxels[idx].world_cell, stand))) { return None; }
    let last = &site.voxels[previous];
    let top = plan.lowest_layer()?.max(last.world_cell.y);
    super::hammer::stands(IVec3::ZERO, plan.reach).filter_map(|offset| {
        let cell = stand - offset;
        if cell.y > top { return None; }
        let idx = plan.work_at(cell)?;
        let v = &site.voxels[idx];
        if v.placed || v.reserved_by.is_some() || v.skip_until > world.sim_time || v.mat != last.mat
            || !plan.can_close(idx) || !plan.retreat.avoids_closure(cell, stand)
            || !super::structural_support(&world.terrain, cell, v.kind) { return None; }
        let kind = BuildWorkKind::BuildVoxel { site_id: site.id, idx };
        super::stations::contact(world, index, kind, stand)?;
        (!obstructs_worker(&world.terrain, &world.citizens, cell)).then_some(idx)
    }).min_by_key(|&idx| {
        let cell = site.voxels[idx].world_cell;
        (cell.y, !plan.ready(idx), (cell - last.world_cell).length_squared(), idx)
    })
}

//原位没有下一格时，在一段锤距内沿实际通路续砌，避免隔墙的直线近点把工人引到楼外。
fn continue_build(world: &GameWorld, index: usize, idx: usize, worker: usize, budget: &mut usize)
    -> Option<(usize, Vec<IVec3>)> {
    let c = &world.citizens[worker];
    if world.buildings[index].leaving_site(&world.terrain, c) || !c.backpack.is_empty()
        || world.town(c.owner).town_alert || world.current_order(c).0 != crate::PartyOrder::None
        || !crate::ai::JobCapabilities::for_citizen(world, c).build { return None; }
    let start = c.cell_pos();
    let target = |p| next_target(world, index, idx, p);
    if let Some(next) = target(start) { return Some((next, Vec::new())); }
    if *budget == 0 { return None; }
    *budget -= 1;
    let radius = world.buildings[index].plan.reach.radius;
    let path = crate::pathfinder::nearby_path(&world.terrain, start, |_, to| (to - start).length_squared() <= radius * radius,
        |p| p != start && target(p).is_some())?;
    let stand = *path.last()?;
    Some((target(stand)?, path))
}

//空闲居民挡住最后一个砌块时，请他离开墙线，正在工作的居民仍按自己的任务移动。
fn clear_stand(world: &mut GameWorld, index: usize, target: IVec3, budget: &mut usize) {
    let site = &world.buildings[index];
    let Some(other) = world.citizens.iter().enumerate().position(|(i, c)|
        blocks(&world.terrain, target, c.cell_pos()) && world.may_step_aside(i, site.owner)) else { return; };
    let start = world.citizens[other].cell_pos();
    let mut goals = super::stations::voxel_stands(&world.terrain, target, site.plan.reach);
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
    if !super::hammer::allows(&world.terrain, stand, origin, site.plan.reach)
        || !super::structural_support(&world.terrain, origin, kind) {
        site.voxels[idx].skip_until = world.sim_time + 0.5;
        return false;
    }

    //只用本人的一件材料，最后一锤不足一批时只砌能支付的格数。
    let capacity = if site.free_build { rate } else {
        world.citizens[worker].build_capacity(world.resources.building_resource(mat).stacks) as usize
    };
    if capacity == 0 { return false; }
    //第一格已核实有永久支撑，后续格由同一批的相邻砌块承托。
    let batch = site.batch(idx, rules.distance, rate.min(capacity), world.sim_time, occupied);
    //成批砌墙也不能一起封掉两条出口。整批有风险时仅尝试本工单的第一格。
    let mut cells: Vec<_> = batch.iter().map(|&i| site.voxels[i].world_cell).collect();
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
            let id = c.carrying.expect_text("sim.build_scheduler.takes_workers_hold_building_materials");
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
        world.excavate_building_cell(index, p, worker);
        world.terrain.add_built_solid(p);
        if kind == BuildVoxelKind::Road { world.terrain.set_road_cell(p + IVec3::Y, true); }
    }
    for p in cells {
        world.buildings[index].attach_stand(&world.terrain, p + IVec3::Y);
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    world.encounter_subject(worker, crate::survival::TalkSubject::Building);
    world.record_stat(worker, "performed_actions/build", count as u32);

    let site = &world.buildings[index];
    if !site.free_build && world.citizens[worker].carrying.is_none() { return false; }
    let Some((next, path)) = continue_build(world, index, idx, worker, budget) else { return false; };
    let next_stand = path.last().copied().unwrap_or(stand);
    let v = &mut world.buildings[index].voxels[next];
    v.reserved_by = Some(who);
    let c = &mut world.citizens[worker];
    if !path.is_empty() {
        c.path = path.into();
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
