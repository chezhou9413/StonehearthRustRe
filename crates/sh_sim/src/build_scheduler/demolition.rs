mod debris;

use std::collections::{BTreeMap, HashSet};

use glam::IVec3;
use sh_assets::building_template::BuildVoxelKind;

use super::{ConstructionPhase, ConstructionSite, GameWorld, SimEvent};

//拆除前先叫醒或请离使用本建筑家具的居民，避免连同楼板一并拆空。
fn vacate_site_furniture(world: &mut GameWorld, site_id: u32) {
    let ids: HashSet<_> = world.furniture.iter()
        .filter(|f| f.building_id == Some(site_id))
        .map(|f| f.id)
        .collect();
    if !ids.is_empty() {
        crate::survival_tasks::redirect_furniture_users(world, |id| ids.contains(&id));
    }
}

impl GameWorld {
    //已进入拆除流程的建筑不再接受床位和座位预约。
    pub(crate) fn dismantling_fixture(&self, f: &crate::building::PlacedFurniture) -> bool {
        f.building_id.and_then(|id| self.building(id)).is_some_and(|site| site.phase == ConstructionPhase::Demolishing)
    }

    //玩家取消空蓝图时立即撤销，有实体的工程先清支架，再由上向下拆除。
    pub(crate) fn start_demolition(&mut self, id: u32) {
        let Some(index) = self.building_index(id) else { return; };
        if self.buildings[index].phase == ConstructionPhase::Demolishing { return; }
        super::cancel_site_jobs(self, id);
        //先标记整栋建筑，换座和重选食物时排除其中的全部家具。
        if self.buildings[index].phase == ConstructionPhase::Completed {
            let open = &mut self.spatial.buildings.open;
            open.insert(open.partition_point(|&i| i < index), index);
            self.spatial.layout.buildings += 1;
        }
        self.buildings[index].phase = ConstructionPhase::Demolishing;
        vacate_site_furniture(self, id);
        let site = &mut self.buildings[index];
        site.unveil = None;
        site.paused_resume_phase = None;
        site.missing_reason = None;
        site.unreachable_cells.clear();
        site.plan = Default::default();
        let before = site.voxels.len();
        site.voxels.retain(|v| v.placed);
        if site.voxels.len() != before { site.refresh_territory(); }
        site.mesh_dirty = true;
        if site.voxels.is_empty() && !site.has_supports() && !site.fixtures.iter().any(|f| f.placed) {
            dismantle(self, index, Removal::Immediate);
            return;
        }
        self.events.push(SimEvent::BuildingDemolished { pos: site.center_world() });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //城镇清除和剧情摧毁需要在当前操作内释放占地。
    pub fn remove_building(&mut self, id: u32) {
        self.start_demolition(id);
        if let Some(index) = self.building_index(id) { dismantle(self, index, Removal::Immediate); }
    }
}

impl ConstructionSite {
    //最后一批碎块仍在落地时保留工地，计时结束才正式销号。
    pub fn debris_settling(&self) -> bool {
        self.phase == ConstructionPhase::Demolishing && self.voxels.is_empty()
            && self.fixtures.is_empty() && !self.has_supports()
    }
}

//剧情立即清空整栋建筑，常规拆除逐层进行，出口封死时先拆挡路的实体。
enum Removal {
    Immediate,
    Layer,
    Remodel(HashSet<IVec3>),
    Burn(HashSet<IVec3>),
    OpenExit { feet: i32, protected: HashSet<IVec3> },
}

//在途路线或相邻工地预约工位仍经过本层楼面时，等居民离开再拆。
pub(super) fn layer_in_use(site: &ConstructionSite, citizens: &[crate::entity::Citizen]) -> bool {
    let mut transit = HashSet::new();
    let (lo, hi) = site.bounds_xz();
    let mut add = |p: IVec3| {
        if p.x >= lo.x && p.x <= hi.x && p.z >= lo.y && p.z <= hi.y {
            transit.insert(p - IVec3::Y);
        }
    };
    for c in citizens {
        if c.is_incapacitated() || !c.path.is_empty() {
            add(c.cell_pos());
            for &p in &c.path { add(p); }
        }
        if let Some((_, p)) = c.build_stand() { add(p); }
    }
    if transit.is_empty() { return false; }
    let mut mins = BTreeMap::<u32, i32>::new();
    for v in &site.voxels {
        mins.entry(v.structure).and_modify(|y| *y = (*y).min(v.world_cell.y)).or_insert(v.world_cell.y);
    }
    let Some(layer) = mins.values().copied().max() else { return false; };
    site.voxels.iter().any(|v| mins[&v.structure] == layer && transit.contains(&v.world_cell))
}

//只打开受困楼面上方的围挡。别的居民、在途路线、手动梯和相邻工地仍要使用的支点不能拆。
fn open_exit(world: &GameWorld, site: &ConstructionSite) -> Option<Removal> {
    let feet = site.unreachable_cells.iter().map(|p| p.y).min()?;
    if site.ladders.iter().any(|l| l.reserved_by.is_some()) { return None; }
    let mut protected = HashSet::new();
    let mut protect = |p: IVec3| {
        if p.y > feet { protected.insert(p - IVec3::Y); }
    };
    for c in &world.citizens {
        protect(c.cell_pos());
        if let Some((_, p)) = c.build_stand() { protect(p); }
        for &p in &c.path { protect(p); }
    }
    for b in world.unfinished_buildings() {
        for l in &b.ladders {
            if !l.removed && (l.built || l.reserved_by.is_some()) { protect(l.cell); }
        }
        for s in &b.scaffolds {
            if !s.removed && (s.built || s.reserved_by.is_some()) { protect(s.cell); }
        }
    }
    for l in &world.standalone_ladders {
        for dy in 0..l.height {
            protect(l.base + IVec3::Y * dy);
        }
    }
    let has_furniture = world.furniture.iter().any(|f| {
        f.building_id == Some(site.id) && f.treasure.is_none() && !world.summoner_locked(f.id)
    });
    let mode = Removal::OpenExit { feet, protected };
    (!site.fixtures.is_empty() || has_furniture || site.voxels.iter().any(|v| mode.opens(v))).then_some(mode)
}

impl Removal {
    //房间可能整间共用结构编号，拆出口不能按编号连同脚下的楼板一起拆掉。
    fn opens(&self, v: &crate::building::SiteVoxel) -> bool {
        matches!(self, Self::OpenExit { feet, protected } if v.world_cell.y >= *feet
            && matches!(v.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column | BuildVoxelKind::Roof | BuildVoxelKind::Block)
            && !protected.contains(&v.world_cell))
    }
}

//建筑拆除与竣工使用相同的现实时间间隔，最后保留碎块消散时间。
pub(super) fn advance(world: &mut GameWorld, index: usize) {
    let rules = &world.resources.construction_rules().completion;
    let site = &mut world.buildings[index];
    site.demolition_time += crate::calendar::FIXED_TICK_DT / world.time_scale.max(crate::calendar::FIXED_TICK_DT);
    if site.debris_settling() {
        if site.demolition_time >= rules.debris_seconds {
            world.buildings.remove(index);
            world.rebuild_building_index();
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
        return;
    }
    let interval = rules.support_interval();
    if site.demolition_time < interval { return; }
    site.demolition_time -= interval;
    if super::completion::clear_supports(world, index) {
        dismantle(world, index, Removal::Layer);
    } else if let Some(removal) = open_exit(world, &world.buildings[index]) {
        dismantle(world, index, removal);
    }
}

//解绑门窗和家具时保留原物品质、箱内物品和已送达的配件。
fn dismantle(world: &mut GameWorld, index: usize, mode: Removal) {
    let site = &mut world.buildings[index];
    let (id, owner) = (site.id, site.owner);
    let first_new = world.next_entity_id;
    let mut stands = HashSet::new();
    if matches!(mode, Removal::Immediate) {
        stands = site.temporary_stands();
        super::teardown::remove(&mut world.terrain, &mut world.events, site, usize::MAX);
    }
    for f in std::mem::take(&mut site.fixtures) {
        if let Some(key) = f.delivered_reserve { *world.reserve_entry(owner, &key) += 1; }
        if let Some(item) = f.delivered { crate::scheduler::drop_carried_for(world, f.cell, item, Some(owner)); }
    }
    let fixtures: Vec<_> = world.furniture.iter().filter(|f| f.building_id == Some(id)).map(|f| f.id).collect();
    for id in fixtures { world.remove_furniture(id); }
    remove_structures(world, index, &mode, &mut stands);
    if matches!(mode, Removal::Immediate) || world.buildings[index].debris_settling() {
        world.restore_building_ground(index);
    }
    super::teardown::settle_drops(world, &stands, first_new);
    if matches!(mode, Removal::Immediate) {
        world.buildings.remove(index);
        world.rebuild_building_index();
    } else {
        world.recount_building(index);
        let site = &mut world.buildings[index];
        if site.debris_settling() { site.demolition_time = 0.0; }
        site.mesh_dirty = true;
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

impl GameWorld {
    //局部拆墙沿用逐层拆除的返料、落物和水流处理，保留所有未动的物件。
    pub(crate) fn remove_remodel_cells(&mut self, index: usize, cells: HashSet<IVec3>) {
        if cells.is_empty() { return; }
        let first_new = self.next_entity_id;
        let mut stands = HashSet::new();
        remove_structures(self, index, &Removal::Remodel(cells), &mut stands);
        super::teardown::settle_drops(self, &stands, first_new);
    }

    //烧毁的构件只留下碎片，部分破坏与改建共用网格更新和落物处理。
    pub(crate) fn burn_structure(&mut self, index: usize, cells: HashSet<IVec3>) {
        let mut stands = HashSet::new();
        let first = self.next_entity_id;
        remove_structures(self, index, &Removal::Burn(cells), &mut stands);
        super::teardown::settle_drops(self, &stands, first);
        let site = &mut self.buildings[index];
        if site.voxels.is_empty() && site.fixtures.is_empty() {
            self.restore_building_ground(index);
            self.buildings.remove(index);
            self.rebuild_building_index();
        } else {
            site.remodels = site.remodels.wrapping_add(1);
            site.refresh_territory();
            site.mesh_dirty = true;
            self.recount_building(index);
            self.spatial.layout.buildings += 1;
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}

//每个构件单独结算回收比例，拆前与拆后的可回收量之差就是本轮实际返料。
struct Structure {
    min: IVec3,
    max: IVec3,
    before: Vec<usize>,
    removed: Vec<usize>,
}

//从底边最高的构件开始，一次只取同一标高的一批。
fn remove_structures(world: &mut GameWorld, index: usize, mode: &Removal, stands: &mut HashSet<IVec3>) {
    let site = &world.buildings[index];
    let (free, owner) = (site.free_build, site.owner);
    let rules = &world.resources.construction_rules().completion;
    let percent = usize::from(rules.refund_percent);
    let width = rules.debris_section_width;
    let slots = world.resources.building_materials().len();
    let mut groups = BTreeMap::new();
    for v in &site.voxels {
        let s = groups.entry(v.structure).or_insert_with(|| Structure {
            min: v.world_cell, max: v.world_cell, before: vec![0; slots], removed: vec![0; slots],
        });
        s.min = s.min.min(v.world_cell);
        s.max = s.max.max(v.world_cell);
        s.before[v.mat.slot()] += 1;
    }
    let Some(layer) = groups.values().map(|s| s.min.y).max() else { return; };
    let (lo, hi) = site.bounds_xz();
    let mut shared_solids = HashSet::new();
    let mut shared_roads = HashSet::new();
    for i in world.building_candidates(lo, hi) {
        if i == index { continue; }
        let other = &world.buildings[i];
        let (olo, ohi) = other.bounds_xz();
        if ohi.x < lo.x || olo.x > hi.x || ohi.y < lo.y || olo.y > hi.y { continue; }
        for v in other.voxels.iter().filter(|v| v.placed) {
            shared_solids.insert(v.world_cell);
            if v.kind == BuildVoxelKind::Road { shared_roads.insert(v.world_cell); }
        }
    }
    let mut sections = debris::Sections::default();
    //拆层期间保持建筑下标稳定，只暂时取出待筛选的体素。
    let mut voxels = std::mem::take(&mut world.buildings[index].voxels);
    voxels.retain(|v| {
        let s = groups.get_mut(&v.structure).unwrap();
        match mode {
            Removal::Layer if s.min.y != layer => return true,
            Removal::Remodel(cells) | Removal::Burn(cells) if !cells.contains(&v.world_cell) => return true,
            Removal::OpenExit { .. } if !mode.opens(v) => return true,
            _ => {}
        }
        let p = v.world_cell;
        s.removed[v.mat.slot()] += 1;
        if !shared_solids.contains(&p) {
            stands.insert(p + IVec3::Y);
            world.terrain.remove_built_solid(p);
            if shared_roads.contains(&(p - IVec3::Y)) { world.terrain.set_road_cell(p, true); }
            crate::hydrology::notify_air_opened(world, p);
        }
        if v.kind == BuildVoxelKind::Road && !shared_roads.contains(&p) {
            world.terrain.set_road_cell(p + IVec3::Y, false);
        }
        sections.add(v.structure, s.min, width, p, v.color);
        false
    });
    world.buildings[index].voxels = voxels;
    sections.emit(&mut world.events);
    if free || matches!(mode, Removal::Burn(_)) { return; }
    let mut refunds = BTreeMap::<i32, Vec<usize>>::new();
    for s in groups.values() {
        if s.removed.iter().all(|&n| n == 0) { continue; }
        let batch = refunds.entry(s.min.y).or_insert_with(|| vec![0; slots]);
        for i in 0..slots {
            batch[i] += s.before[i] * percent / 100 - (s.before[i] - s.removed[i]) * percent / 100;
        }
    }
    for (y, amounts) in refunds {
        for mat in world.resources.building_materials() {
            let i = mat.slot();
            if amounts[i] == 0 { continue; }
            let s = groups.values().find(|s| s.min.y == y && s.removed[i] != 0).unwrap();
            let mut at = s.min;
            at.x += (world.next_rand_u32() % (s.max.x - s.min.x + 1) as u32) as i32;
            at.z += (world.next_rand_u32() % (s.max.z - s.min.z + 1) as u32) as i32;
            let max_y = (world.terrain.size_y() - 1).min(s.max.y + 1);
            while at.y < max_y && world.terrain.is_solid_support(at.x, at.y, at.z) { at.y += 1; }
            at.y = world.terrain.landing_y(at);
            if at.y == 0 { continue; }
            world.drop_build_material(owner, at, mat, amounts[i]);
        }
    }
}
