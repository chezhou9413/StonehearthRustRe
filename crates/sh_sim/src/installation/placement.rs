use sh_assets::i18n as lang;
use glam::{IVec3, Vec3};
use sh_assets::{defs::ResourceCatalog, vanilla::{fixtures::wall_normal, items::FurnitureSpec}};

use crate::{GameWorld, ResourceId, VoxelWorld, building::PlacedFurniture};

//实体朝向以弧度保存，放置区域按最接近的九十度取整。
pub(super) fn degrees(yaw: f32) -> i32 {
    ((yaw / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4) * 90
}

impl PlacedFurniture {
    //从实体找回用于放置、通行和搬迁的区域。
    pub(crate) fn shape<'a>(&self, catalog: &'a ResourceCatalog) -> Option<&'a FurnitureSpec> {
        catalog.find(&self.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
    }

    //围栏、城门等领地标记使用旋转后的实体范围，不能只取模型中心格。
    pub(crate) fn territory_bounds(&self, catalog: &ResourceCatalog) -> Option<(IVec3, IVec3)> {
        let meta = &catalog.get(catalog.find(&self.uri)?).meta;
        if !meta.marks_territory { return None; }
        let bounds = meta.furniture.as_ref().and_then(|s| s.rotated_regions(degrees(self.yaw))
            .reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b))));
        let (lo, hi) = bounds.unwrap_or((IVec3::ZERO, IVec3::ONE));
        Some((self.cell + lo, self.cell + hi - IVec3::ONE))
    }

    //坐卧位置跟随家具实际渲染轴心和朝向，偶数宽度的床也能对齐格线。
    pub fn mounted_position(&self, catalog: &ResourceCatalog) -> Vec3 {
        let offset = self.shape(catalog).map_or(Vec3::ZERO, |spec| spec.mount_offset);
        catalog.fixture_position(&self.uri, self.pos, self.yaw) + glam::Quat::from_rotation_y(self.yaw) * offset
    }

    //按椅子定义判断可坐的家具，搬迁或已有使用者的座位不可预约。
    pub(crate) fn free_chair(&self, owner: u8, catalog: &ResourceCatalog) -> bool {
        self.built && self.owner == owner && !self.should_restock && self.reserved_by.is_none()
            && self.occupant_citizen.is_none() && self.shape(catalog).is_some_and(|s| s.is_chair)
    }

    //待安装蓝图和不阻挡行走的摆件也占用对应的地形格。
    pub(crate) fn covers_cell(&self, catalog: &ResourceCatalog, p: IVec3) -> bool {
        if self.extension_covers(catalog, p) { return true; }
        let Some(spec) = self.shape(catalog) else { return self.cell == p; };
        let d = p - self.cell;
        spec.rotated_regions(degrees(self.yaw)).any(|(lo, hi)| d.cmpge(lo).all() && d.cmplt(hi).all())
    }

    //双扇门和城门的每个开口格都随门锁一起切换。
    pub(crate) fn sync_door(&self, terrain: &mut VoxelWorld, catalog: &ResourceCatalog, present: bool) {
        if let Some(spec) = self.shape(catalog).filter(|s| s.door.is_some()) {
            for d in spec.fixture_cells(degrees(self.yaw)) {
                terrain.door_cell(self.cell + d, self.id, self.owner, self.locked, present);
                if let Some(closed) = self.gate_closed {
                    if closed && present { terrain.pasture_barriers.insert(self.cell + d); }
                    else { terrain.pasture_barriers.remove(&(self.cell + d)); }
                }
            }
        }
    }

    //安装和拆除按相同顺序登记所有碰撞盒。读档重建导航也使用这组形状。
    pub(crate) fn sync_occupancy(&self, terrain: &mut VoxelWorld, catalog: &ResourceCatalog, present: bool) {
        if !self.built { return; }
        self.sync_extensions(terrain, catalog, present);
        self.sync_barrier(terrain, catalog, present);
        let spec = self.shape(catalog);
        if let Some(s) = spec && let Some(frame) = s.window_frame(self.cell, degrees(self.yaw)) {
            for d in s.fixture_cells(degrees(self.yaw)) {
                if present { terrain.window_cells.insert(self.cell + d, frame); }
                else { terrain.window_cells.remove(&(self.cell + d)); }
            }
        } else if spec.is_some_and(|s| s.is_portal) {
            self.sync_door(terrain, catalog, present);
        } else if self.blocks_walk && spec.is_none_or(|s| s.blocks_walk) {
            let step = spec.and_then(|s| s.workshop.as_ref()).is_some_and(|w| w.step_over_rim);
            let mut apply = |lo, hi| terrain.update_collision_box(self.cell + lo, self.cell + hi, present, false, step);
            if let Some(s) = spec {
                for (lo, hi) in s.rotated_regions(degrees(self.yaw)) { apply(lo, hi); }
            } else {
                apply(IVec3::ZERO, IVec3::new(1, 2, 1));
            }
        }
    }

    //原位转向或短距离搬迁只扣除该实体已登记的阻挡次数。
    fn occupied_count(&self, spec: &FurnitureSpec, p: IVec3) -> usize {
        if !self.built || !(if spec.is_portal { spec.door.is_some() && self.locked } else { self.blocks_walk && spec.blocks_walk }) {
            return 0;
        }
        let q = p - self.cell;
        spec.rotated_regions(degrees(self.yaw))
            .filter(|&(lo, hi)| q.cmpge(lo).all() && q.cmplt(hi).all()).count()
    }
}

impl GameWorld {
    //实体障碍已经过放置检查，仍需清除的是能穿过的矮植株。
    pub(crate) fn installation_plants(&self, f: &PlacedFurniture) -> impl Iterator<Item = IVec3> + '_ {
        let angle = degrees(f.yaw);
        let cell = f.cell;
        f.shape(&self.resources).into_iter()
            .flat_map(move |s| s.fixture_cells(angle).map(move |d| cell + d))
            .filter(|&p| self.is_plot_blocked_by_obstacle(p))
    }

    //按旋转后的各段占地标记，同一列其他楼层和家具中间的空隙不受影响。
    pub(crate) fn clear_installation_plants(&mut self, f: &PlacedFurniture) {
        let cells: Vec<_> = self.installation_plants(f).collect();
        if !cells.is_empty() {
            self.clear_matching_harvest(f.owner, |node| cells.contains(&node.cell));
        }
    }

    //选中面板和服务端都要求本城的门已装好并且确有上锁命令。
    pub fn can_lock_door(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.built && f.owner == owner && f.shape(&self.resources).and_then(|s| s.door.as_ref())
            .is_some_and(|door| door.lockable)
    }

    //床位窗口与房主在提交时共用检查，正在赴床、治疗和留宿的预约不能被覆盖。
    pub fn bed_change_problem(&self, owner: u8, f: &PlacedFurniture) -> Option<&'static str> {
        if f.owner != owner || !f.is_bed { return Some(lang::tr("sim.installation.only_bed_town_assigned")); }
        if !f.built { return Some(lang::tr("sim.installation.bed_will_distributed_until_installation")); }
        if f.priority_care && self.resources.find(&f.uri).is_some_and(|kind|
            self.resources.get(kind).meta.furniture.as_ref().is_some_and(|spec| spec.priority_care)) {
            return Some(lang::tr("sim.installation.care_bed_reserved_sick_wounded"));
        }
        if f.should_restock { return Some(lang::tr("sim.installation.s_closing_up_we_t")); }
        if self.dismantling_fixture(f) { return Some(lang::tr("sim.installation.house_being_demolished")); }
        if self.fixture_relocating(f.id) { return Some(lang::tr("sim.installation.bed_being_relocated_will_redistributed")); }
        if self.traveler_has_bed(f.id) { return Some(lang::tr("sim.installation.passengers_booked_reassigned_until_they")); }
        if f.occupant_citizen.is_some() || f.reserved_by.is_some() { return Some(lang::tr("sim.installation.bed_occupied_booked_waiting_hearthlings")); }
        None
    }

    //随房安装的门沿用蓝图留下的洞口，普通摆放不能借用这项权限。
    pub(super) fn mounted_portal(&self, f: &PlacedFurniture) -> bool {
        f.building_id.and_then(|id| self.building(id)).is_some_and(|site| site.fixtures.iter()
            .any(|slot| slot.placed && slot.wall_mounted && slot.cell == f.cell && slot.yaw == f.yaw))
            && f.shape(&self.resources).is_some_and(|s| s.portal_cut.is_some())
    }

    //悬停与提交共用完整占地。服务器从朝向检查允许的安装面，客户端还须匹配鼠标命中的面。
    pub fn installation_cell_allowed(&self, kind: ResourceId, cell: IVec3, yaw: f32,
        moving: Option<u32>, face: Option<IVec3>) -> bool {
        self.installation_fits(kind, cell, yaw, moving, face, None)
    }

    //施法前场地可能已改变，只忽略这笔订单自身占用的区域。
    pub(crate) fn installation_fits(&self, kind: ResourceId, cell: IVec3, yaw: f32,
        moving: Option<u32>, face: Option<IVec3>, pending: Option<u32>) -> bool {
        self.installation_problem(kind, cell, yaw, moving, face, pending).is_none()
    }

    //水面拾取与安装支撑使用相同的浮水规则。
    pub fn floats_on_water(&self, kind: ResourceId) -> bool {
        self.resources.fixtures.rules.get(&kind).is_some_and(|rule| rule.floating_mm.is_some())
            || self.resources.activities.aquatic.iter().any(|s| s.captive == self.resources.get(kind).uri)
    }

    //预览需要具体原因。施工复核时忽略本单占地，搬迁时扣除旧位置自身的碰撞。
    pub fn installation_problem(&self, kind: ResourceId, cell: IVec3, yaw: f32,
        moving: Option<u32>, face: Option<IVec3>, pending: Option<u32>) -> Option<&'static str> {
        let meta = &self.resources.get(kind).meta;
        let Some(spec) = &meta.furniture else { return Some(lang::tr("sim.installation.object_cannot_installed")) };
        if !yaw.is_finite() { return Some(lang::tr("sim.installation.direction_valid")); }
        if !self.terrain.in_bounds(cell.x, cell.y, cell.z) { return Some(lang::tr("sim.installation.s_beyond_map")); }
        let angle = degrees(yaw);
        if let Some(problem) = self.fixture_requirement_error(kind, cell, angle, |_| (false, false)) { return Some(problem); }
        let source = if let Some(id) = moving {
            let Some(f) = self.furniture.iter().find(|f| f.id == id && f.built) else { return Some(lang::tr("sim.installation.original_furniture_longer_present")) };
            if f.uri == self.resources.get(kind).uri && f.cell == cell && degrees(f.yaw) == angle {
                return Some(lang::tr("sim.installation.please_move_position_adjust_direction"));
            }
            if f.occupant_citizen.is_some() || self.traveler_has_bed(id) { return Some(lang::tr("sim.installation.furniture_use")); }
            if self.device_locked(f) { return Some(lang::tr("sim.installation.equipment_use_temporarily_unable_move")); }
            if self.nest_locked(id) { return Some(lang::tr("sim.installation.hatchet_use_cannot_relocated_time")); }
            if self.summoner_locked(id) { return Some(lang::tr("sim.installation.call_progress_we_t_move")); }
            if self.ceremony_monument(id) { return Some(lang::tr("sim.installation.promotion_ceremony_progress_please_wait")); }
            let Some(previous) = f.shape(&self.resources) else { return Some(lang::tr("sim.installation.i_t_find_original_furniture")) };
            Some((f, previous))
        } else { None };
        let floating = self.floats_on_water(kind)
            && face.is_none_or(|n| n == IVec3::Y)
            && (self.terrain.get(cell.x, cell.y, cell.z).is_water() || self.terrain.get(cell.x, cell.y - 1, cell.z).is_water());
        let supported = |n| face.is_none_or(|normal| normal == n)
            && spec.fixture_support(angle, n).all(|d| self.terrain.supports_fixture(cell + d, n, spec));
        if meta.terrain_shape.is_some() {
            //地标以中心地格为锚点，允许跨越坑洼，地下画刷不参与地面碰撞。
            if !spec.placeable_on_ground || face.is_some_and(|n| n != IVec3::Y)
                || !self.terrain.get(cell.x, cell.y - 1, cell.z).is_solid() { return Some(lang::tr("sim.installation.please_direct_coordinates_solid_ground")); }
        } else if !(floating || spec.placeable_on_ground && (supported(IVec3::Y)
            || face.is_none_or(|n| n == IVec3::Y) && self.tabletop_drink(&self.resources.get(kind).uri)
                && self.serving_table(cell - IVec3::Y).is_some())
            || spec.portal_cut.is_some() && pending.is_some_and(|id| self.furniture.iter().any(|f| f.id == id && self.mounted_portal(f)))
            || spec.placeable_on_walls && supported(wall_normal(angle))) {
            return Some(if spec.placeable_on_walls && (!spec.placeable_on_ground || face.is_some_and(|n| n.y == 0)) {
                lang::tr("sim.installation.please_point_sufficiently_supported_wall")
            } else { lang::tr("sim.installation.needs_complete_flat_ground_support") });
        }
        let planting = self.sapling_species(kind).is_some();
        for d in spec.fixture_cells(angle) {
            let p = cell + d;
            if planting && self.is_plot_blocked_by_obstacle(p) { return Some(lang::tr("sim.installation.s_plant_here_please_select")); }
            //横栏和门柱可以在同一格相接。扣掉栏件的整格阻挡后，仍由下方的精确碰撞盒判定重叠。
            let blocked = if (spec.floor_decor || spec.fence.is_some()) && self.terrain.is_blocked(p.x, p.y, p.z) {
                let furniture = self.furniture.iter().filter(|f| f.built && f.cell.y == cell.y)
                    .filter_map(|f| f.shape(&self.resources).filter(|other| spec.floor_decor && spec.shares_floor(other)
                        || spec.fence.is_some() && other.fence.is_some())
                        .map(|other| f.occupied_count(other, p))).sum();
                self.terrain.blocked_for_move(p, furniture)
            } else if let Some((f, previous)) = source {
                self.terrain.blocked_for_move(p, f.occupied_count(previous, p))
            } else { self.terrain.is_blocked(p.x, p.y, p.z) };
            if blocked { return Some(lang::tr("sim.installation.barriers_land_occupancy_insufficient_space")); }
        }
        self.item_placement_error(spec, cell, angle, None, moving, pending)
    }

    //目的地蓝图已认领的家具不能再供居民入住或供访客使用。
    pub(crate) fn fixture_relocating(&self, id: u32) -> bool {
        self.furniture.iter().any(|bp| !bp.built && bp.delivery == super::Delivery::Relocating(id))
    }

    //从可站立的出口里优先选空格，距离相同时按坐标稳定选择。
    pub(crate) fn closest_exit(&self, i: usize, preferred: IVec3, cells: Vec<IVec3>) -> Option<IVec3> {
        cells.into_iter().min_by_key(|p| {
            let occupied = self.citizens.iter().enumerate().any(|(j, c)| j != i && c.cell_pos() == *p);
            (occupied, (*p - preferred).length_squared(), p.to_array())
        })
    }

    //地面抬高一格时站回顶面。家具或植株占住身体时先找一步可达的出口。
    pub(crate) fn blocked_stand_exit(&self, i: usize, feet: IVec3) -> Option<IVec3> {
        let t = &self.terrain;
        if t.fixture_support_at(feet) {
            let above = feet + IVec3::Y;
            return t.is_walkable(above.x, above.y, above.z).then_some(above);
        }
        let mut exits = crate::scheduler::adjacent_preferred_cells(t, feet);
        exits.retain(|&p| crate::nav::topology::can_step_between(t, feet, p));
        if !exits.is_empty() { return self.closest_exit(i, feet, exits); }

        //困在大件家具中心时只沿同一件家具直走到边缘，逐格检查地面、净空和其他阻挡。
        if !t.is_blocked(feet.x, feet.y, feet.z) || (self.tick_count + u64::from(self.citizens[i].id)) % 20 != 0 {
            return None;
        }
        let (f, spec) = self.furniture.iter().find_map(|f| {
            if !f.built || !f.blocks_walk { return None; }
            let spec = f.shape(&self.resources)?;
            (!spec.is_portal && f.occupied_count(spec, feet) > 0).then_some((f, spec))
        })?;
        for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let mut p = feet + dir;
            while f.occupied_count(spec, p) > 0 && t.is_solid_support(p.x, p.y - 1, p.z)
                && (0..t.stand_clearance(p)).all(|dy| {
                    let q = p + IVec3::Y * dy;
                    !t.blocked_for_move(q, f.occupied_count(spec, q))
                })
            {
                p += dir;
            }
            if t.is_walkable(p.x, p.y, p.z) { exits.push(p); }
        }
        self.closest_exit(i, feet, exits)
    }

    //起身和规划下一段路使用同一格。原路被封时沿整件床椅外围找最近的出口。
    pub(crate) fn departure_cell(&self, i: usize) -> Option<IVec3> {
        let c = &self.citizens[i];
        let Some((id, stand)) = c.task.mounted_at() else { return Some(c.cell_pos()); };
        if self.terrain.is_walkable(stand.x, stand.y, stand.z) { return Some(stand); }
        let cells = match self.furniture.iter().find(|f| f.id == id) {
            Some(f) => self.installation_stands(f),
            None => crate::scheduler::adjacent_or_self_cells(&self.terrain, c.cell_pos()),
        };
        self.closest_exit(i, stand, cells)
    }

    //先回到床椅旁的落脚点，再放下随身物品或转交下一项任务。
    pub(crate) fn leave_furniture(&mut self, i: usize) -> bool {
        let Some(cell) = self.departure_cell(i) else { return false; };
        self.citizens[i].pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        true
    }

    //从完整占地的外围卸货，避免家具安装后把工人困在床身或工作台里。
    pub(crate) fn installation_stands(&self, f: &PlacedFurniture) -> Vec<IVec3> {
        let Some(spec) = f.shape(&self.resources) else {
            return crate::scheduler::adjacent_preferred_cells(&self.terrain, f.cell);
        };
        let (lo, hi) = spec.fixture_bounds(degrees(f.yaw));
        let meta = self.resources.find(&f.uri).map(|id| &self.resources.get(id).meta);
        let landmark = meta.is_some_and(|m| m.terrain_shape.is_some());
        let (lo, hi) = (f.cell + lo, f.cell + hi);
        let mut stands = Vec::new();
        let mut add = |x, z| {
            let start = stands.len();
            let y = self.terrain.water_stand(IVec3::new(x, lo.y, z)).y;
            crate::scheduler::try_push_stand_cell(&self.terrain, x, z, y, &mut stands);
            if start == stands.len() && spec.placeable_on_walls {
                crate::scheduler::try_push_stand_cell(&self.terrain, x, z, lo.y - 2, &mut stands);
            }
        };
        for x in lo.x..hi.x { add(x, lo.z - 1); add(x, hi.z); }
        for z in lo.z..hi.z { add(lo.x - 1, z); add(hi.x, z); }
        //箱柜和桌上饮具可从露出的角落交接，手臂两侧都被挡住时不能隔墙取货。
        if landmark || meta.is_some_and(|m| m.storage.is_some()) || self.tabletop_drink(&f.uri) {
            for (x, edge_x) in [(lo.x - 1, lo.x), (hi.x, hi.x - 1)] {
                for (z, edge_z) in [(lo.z - 1, lo.z), (hi.z, hi.z - 1)] {
                    if landmark || !self.terrain.is_blocked(edge_x, lo.y + 1, z)
                        || !self.terrain.is_blocked(x, lo.y + 1, edge_z) {
                        add(x, z);
                    }
                }
            }
        }
        if landmark {
            for x in lo.x - 2..hi.x + 2 { add(x, lo.z - 2); add(x, hi.z + 1); }
            for z in lo.z - 1..hi.z + 1 { add(lo.x - 2, z); add(hi.x + 1, z); }
        }
        if stands.is_empty() && !spec.blocks_walk && !meta.is_some_and(|m| m.summon_stone || m.golem.is_some())
            && self.terrain.is_walkable(f.cell.x, f.cell.y, f.cell.z) { stands.push(f.cell); }
        stands
    }
}
