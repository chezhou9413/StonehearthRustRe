use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use glam::IVec3;
use sh_assets::building_template::{BuildVoxelKind, CompiledBlueprint};

use crate::building::ConstructionSite;
use crate::mining::MiningCell;
use crate::{BlueprintMode, GameWorld, SimEvent};

mod overlap;
mod placement;
mod remodel;
mod support;
pub use placement::TemplateFootprint;

//按加载后的配件占地计算世界格，未定义区域的摆件仅占锚点。
fn occupied_cells<'a>(resources: &'a sh_assets::defs::ResourceCatalog, uri: &str, cell: IVec3, angle: i32)
    -> impl Iterator<Item = IVec3> + use<'a> {
    let spec = resources.find(uri).and_then(|id| resources.get(id).meta.furniture.as_ref());
    spec.into_iter().flat_map(move |s| s.fixture_cells(angle).map(move |d| cell + d))
        .chain(spec.is_none().then_some(cell))
}

impl ConstructionSite {
    //墙体和家具占据实际体积。地基挖空前，地面散货也需要先搬离。
    pub(crate) fn reserve_clearing_cells(&mut self, resources: &sh_assets::defs::ResourceCatalog) {
        let fixtures = self.fixtures.iter().filter(|f| !f.placed).flat_map(|f| {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            occupied_cells(resources, &f.uri, f.cell, angle)
        });
        let ground = self.excavation.iter().filter(|e| !e.done).map(|e| e.cell + IVec3::Y);
        self.plan.reserve_footprint(&self.voxels, fixtures.chain(ground));
    }
}

impl GameWorld {
    //将配件的每段实体区域转到世界坐标，只有无区域数据的摆件保留单格位置。
    fn fixture_cells(&self, uri: &str, cell: IVec3, angle: i32) -> impl Iterator<Item = IVec3> + '_ {
        occupied_cells(&self.resources, uri, cell, angle)
    }

    //预览和开工均扣除结构与配件将挖走的地形，避免把悬空区域显示为有支撑。
    pub fn unsupported_cells(&self, bp: &CompiledBlueprint, origin: IVec3) -> Vec<IVec3> {
        let mut removed = excavation_cells(bp.voxels.iter().map(|v| (v.local, v.kind)));
        for f in &bp.fixtures {
            removed.extend(self.fixture_cells(&f.uri, f.local_pos, f.rotation_deg));
        }
        let groups = support::SupportGroups::new(bp, &removed);
        let mut cells: Vec<_> = groups.unsupported(&self.terrain, origin, |_| false).collect();
        cells.sort_unstable_by_key(|p| (p.y, p.z, p.x));
        cells
    }

    //只有所属城镇可以动工或覆盖设计，所有检查都在分配工人和派发订单之前完成。
    fn own_plan(&self, owner: u8, id: u32) -> Result<usize, &'static str> {
        let index = self.building_index(id).filter(|&i| self.buildings[i].owner == owner)
            .ok_or(lang::tr("sim.blueprint_site.i_didn_t_find_my"))?;
        if self.buildings[index].phase != crate::ConstructionPhase::Designing {
            return Err(lang::tr("sim.blueprint_site.construction_started_being_dismantled_cannot"));
        }
        Ok(index)
    }

    //放置后地形、家具和支撑可能改变。开工时排除原图自身，重新验证当前现场。
    pub fn start_building_construction(&mut self, owner: u8, id: u32, auto_queue: bool) -> Result<u32, &'static str> {
        let index = self.own_plan(owner, id)?;
        let site = &self.buildings[index];
        self.check_blueprint(owner, &site.to_blueprint(), site.origin, Some(id))?;
        self.check_fixture_slots(owner, site.fixtures.iter().map(|f| f.uri.as_str()))?;
        self.begin_construction(index, auto_queue);
        Ok(id)
    }

    //校验通过的工地才进入清障阶段。关闭自动下单不会删除已有工单。
    fn begin_construction(&mut self, index: usize, auto_queue: bool) {
        self.buildings[index].phase = crate::ConstructionPhase::Clearing;
        self.buildings[index].started_at = self.sim_time;
        self.prepare_blueprint_ground(index);
        if auto_queue && !self.buildings[index].free_build {
            let skipped = self.order_blueprint_fixtures(index);
            if !skipped.is_empty() {
                let site = &self.buildings[index];
                let owner = site.owner;
                let focus = site.center_world().to_array();
                let detail = skipped.into_iter().map(|(job, count)| lang::trf("sim.blueprint_site.batch", &[format_args!("{}", job.localized_label()), format_args!("{count}")]))
                    .collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                let title = lang::trf("sim.blueprint_site.some_work_orders_were_entered", &[format_args!("{}", site.name)]);
                let note = lang::trf("sim.blueprint_site.workshop_line_full_s_empty", &[format_args!("{detail}")]);
                self.push_bulletin(crate::BulletinKind::Info, title, note, None, Vec::new());
                let bulletin = &mut self.bulletins[0];
                bulletin.recipient = Some(owner);
                bulletin.focus_pos = Some(focus);
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //预设建筑只落图，保留之后确认开工的步骤。
    pub fn plan_blueprint(&mut self, owner: u8, bp: &CompiledBlueprint, origin: IVec3) -> Result<u32, &'static str> {
        self.submit_blueprint(owner, None, bp, origin, BlueprintMode::Plan)
    }

    //剧情战损保留原址与实际仍在使用的配件，拆出的成品和返料先抵扣重建费用。
    pub(crate) fn rebuild_destroyed_site(&mut self, id: u32) -> Result<(), String> {
        let Some(site) = self.building(id).filter(|s| s.phase == crate::ConstructionPhase::Completed) else { return Ok(()) };
        let (owner, origin) = (site.owner, site.origin);
        let mut bp = site.to_blueprint();
        let fixtures: std::collections::HashMap<_, _> = self.furniture.iter()
            .filter(|f| f.building_id == Some(id) && !f.should_restock && !self.fixture_relocating(f.id))
            .map(|f| (f.cell, &f.uri)).collect();
        bp.fixtures.retain_mut(|slot| {
            let Some(uri) = fixtures.get(&(origin + slot.local_pos)) else { return false };
            slot.uri.clone_from(uri);
            true
        });
        self.remove_building(id);
        let site_id = self.submit_blueprint(owner, None, &bp, origin, BlueprintMode::Start { auto_queue: false })?;
        let plan = self.craft_plan(owner, &crate::CraftRequest::Build { site_id, town: false })?;
        self.apply_craft_plan(owner, plan)
    }

    //放置、改图和直接开工共用一次校验与一次回执，失败时保留原设计。
    pub fn submit_blueprint(&mut self, owner: u8, replace: Option<u32>, bp: &CompiledBlueprint,
        origin: IVec3, mode: BlueprintMode) -> Result<u32, &'static str> {
        if let BlueprintMode::Remodel { revision, auto_queue } = mode {
            let id = replace.ok_or(lang::tr("sim.blueprint_site.i_didn_t_find_my"))?;
            return self.remodel_building(owner, id, revision, bp, origin, auto_queue);
        }
        if matches!(mode, BlueprintMode::Instant) && owner != 0 && !self.mp_settings.game_speed_anarchy {
            return Err(lang::tr("sim.blueprint_site.owner_did_allow_client_use"));
        }
        let index = replace.map(|id| self.own_plan(owner, id)).transpose()?;
        self.check_blueprint(owner, bp, origin, replace)?;
        if matches!(mode, BlueprintMode::Start { .. }) {
            self.check_fixture_slots(owner, bp.fixtures.iter().map(|f| f.uri.as_str()))?;
        }
        let id = replace.unwrap_or_else(|| self.alloc_entity_id());
        let mut site = ConstructionSite::from_blueprint(id, bp, origin);
        //模板允许物品短键，工地、渲染和安装保存同一份完整标识。
        for fixture in &mut site.fixtures {
            let uri = self.fixture_group(&fixture.uri);
            if uri != fixture.uri { fixture.uri = uri.to_owned(); }
        }
        site.owner = owner;
        let index = if let Some(i) = index {
            self.buildings[i] = site;
            self.rebuild_building_index();
            i
        } else {
            self.events.push(SimEvent::BuildingPlaced { site_id: id, pos: site.center_world(), owner: site.owner });
            let i = self.buildings.len();
            self.buildings.push(site);
            self.register_blueprint(i);
            i
        };
        match mode {
            BlueprintMode::Plan => self.rev_world_state = self.rev_world_state.wrapping_add(1),
            BlueprintMode::Start { auto_queue } => self.begin_construction(index, auto_queue),
            BlueprintMode::Instant => { self.dev_instant_finish_building(id); }
            BlueprintMode::Remodel { .. } => unreachable!(),
        }
        Ok(id)
    }

    //开工只标记结构和施工设施的真实占地。需要挖除的地块由工人逐格处理。
    pub(crate) fn prepare_blueprint_ground(&mut self, idx: usize) {
        let site = &self.buildings[idx];
        if site.voxels.is_empty() {
            self.buildings[idx].reserve_clearing_cells(&self.resources);
            return;
        }
        let mut space = excavation_cells(site.voxels.iter().filter(|v| !v.placed).map(|v| (v.world_cell, v.kind)));
        for f in site.fixtures.iter().filter(|f| !f.placed) {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            space.extend(self.fixture_cells(&f.uri, f.cell, angle));
        }
        let mut excavation: Vec<_> = space.iter().copied().filter(|p| {
            p.y < self.terrain.size_y() && self.terrain.get(p.x, p.y, p.z).is_solid()
        }).map(|cell| MiningCell { cell, done: false, reserved_by: None }).collect();
        excavation.sort_unstable_by_key(|v| (-v.cell.y, v.cell.z, v.cell.x));
        //只清除穿过工地的植株，挑檐下方没有相交的灌木可以保留。
        let owner = site.owner;
        let obstacles = self.clear_matching_harvest(owner, |n| {
            let (lo, hi) = n.occupied_bounds();
            (lo.z..hi.z).any(|z| (lo.x..hi.x).any(|x| (lo.y..hi.y).any(|y|
                space.contains(&IVec3::new(x, y, z)))))
        });
        self.buildings[idx].clear_nodes = obstacles;
        self.buildings[idx].excavation = excavation;
        self.buildings[idx].reserve_clearing_cells(&self.resources);
    }
}

//地板上方至少留两格，楼板和屋面下的室内空间一起挖通。挑檐、院落和独立立柱不扩大开挖范围。
fn excavation_cells(voxels: impl Iterator<Item = (IVec3, BuildVoxelKind)>) -> HashSet<IVec3> {
    let mut cells = HashSet::with_capacity(voxels.size_hint().0);
    let mut rooms = HashMap::new();
    for (p, kind) in voxels {
        cells.insert(p);
        if matches!(kind, BuildVoxelKind::Floor | BuildVoxelKind::Roof) {
            let (floor, top) = rooms.entry((p.x, p.z)).or_insert((i32::MAX, p.y));
            if kind == BuildVoxelKind::Floor {
                *floor = (*floor).min(p.y);
                *top = (*top).max(p.y + 2);
            } else {
                *top = (*top).max(p.y);
            }
        }
    }
    for ((x, z), (floor, top)) in rooms {
        cells.extend((floor..=top).map(|y| IVec3::new(x, y, z)));
    }
    cells
}
