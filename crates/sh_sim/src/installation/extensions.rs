use sh_assets::i18n as lang;
use glam::{IVec3, Quat, Vec3};
use sh_assets::{defs::ResourceCatalog, fixtures::{Extension, ExtensionAxis, ExtensionKind}};
use crate::{GameWorld, PlacedFurniture, VoxelWorld, campaigns_visitors::VisitorPose};

//轴的末端齿轮箱占用最后一段之外的一格。
fn extent(rule: &Extension, len: u8) -> u8 {
    len + u8::from(len != 0 && rule.kind == ExtensionKind::Axle && rule.end.is_some())
}

//方向和宽度在局部坐标下展开，侧墙、桥面和垂直绳梯使用同一套整格旋转。
fn section(f: &PlacedFurniture, axis: &ExtensionAxis, n: u8) -> impl Iterator<Item = IVec3> {
    let origin = IVec3::from_array(axis.direction.map(i32::from)) * i32::from(n);
    let [x, y, z] = axis.lo.map(i32::from);
    let [u, v, w] = axis.hi.map(i32::from);
    (x..=u).flat_map(move |i| (y..=v).flat_map(move |j| (z..=w).map(move |k|
        f.cell + f.rotate_offset(origin + IVec3::new(i, j, k)))))
}

impl PlacedFurniture {
    //只有目录中可伸缩的设备接受长度指令。
    pub fn extension_rule<'a>(&self, catalog: &'a ResourceCatalog) -> Option<&'a Extension> {
        catalog.fixtures.rules.get(&catalog.find(&self.uri)?)?.extension.as_ref()
    }

    //联机增量与完整存档按同一份定义检查每个方向。
    pub(crate) fn valid_extensions(&self, world: &GameWorld) -> bool {
        if self.extensions == [0; 6] { return true; }
        let Some(rule) = self.extension_rule(&world.resources) else { return false };
        self.built && rule.kind != ExtensionKind::Pipe && self.extensions.iter().enumerate().all(|(i, &len)| {
            if len == 0 { return true; }
            len <= rule.max_length && rule.axes.get(i).is_some_and(|axis|
                section(self, axis, extent(rule, len)).all(|p| world.terrain.in_bounds(p.x, p.y, p.z)))
        })
    }

    //门口的起始桥板和挂绳头部也要能落脚。读档、拆除和调整长度都按同一范围更新导航。
    pub(super) fn sync_extensions(&self, terrain: &mut VoxelWorld, resources: &ResourceCatalog, present: bool) {
        let Some(rule) = self.extension_rule(resources) else { return };
        if !matches!(rule.kind, ExtensionKind::Bridge | ExtensionKind::Ladder) { return; }
        for (axis, &len) in rule.axes.iter().zip(&self.extensions) {
            for cell in (0..=len).flat_map(|n| section(self, axis, n)) {
                if !terrain.in_bounds(cell.x, cell.y, cell.z) { continue; }
                if rule.kind == ExtensionKind::Bridge {
                    if present { terrain.add_built_solid(cell); } else { terrain.remove_built_solid(cell); }
                } else if present { terrain.add_built_ladder(cell); }
                else { terrain.remove_built_ladder(cell); }
            }
        }
    }

    //管节的位置、容量与方向由水泵持有，其余段落跟随所属设施收起。
    pub(super) fn extension_covers(&self, resources: &ResourceCatalog, p: IVec3) -> bool {
        if self.extensions == [0; 6] { return false; }
        let Some(rule) = self.extension_rule(resources) else { return false };
        rule.axes.iter().zip(&self.extensions).any(|(axis, &len)| {
            if len == 0 { return false; }
            let delta = IVec3::from_array(axis.direction.map(i32::from));
            let start = self.rotate_offset(IVec3::from_array(axis.lo.map(i32::from)) + delta);
            let end = self.rotate_offset(IVec3::from_array(axis.hi.map(i32::from)) + delta * i32::from(extent(rule, len)));
            let offset = p - self.cell;
            offset.cmpge(start.min(end)).all() && offset.cmple(start.max(end)).all()
        })
    }

    //一台齿轮箱可以同时在几个方向接出短轴，末端与根部共享同一传动网。
    pub(crate) fn mechanical_cells(&self, resources: &ResourceCatalog) -> impl Iterator<Item = IVec3> {
        let axle = (self.extensions != [0; 6]).then(|| self.extension_rule(resources)).flatten()
            .filter(|r| r.kind == ExtensionKind::Axle);
        std::iter::once(self.cell).chain(axle.into_iter().flat_map(move |rule| {
            rule.axes.iter().zip(self.extensions).filter(|(_, n)| *n != 0)
                .flat_map(move |(axis, n)| section(self, axis, extent(rule, n)))
        }))
    }
}

impl GameWorld {
    //缩短时保护桥上和梯中的居民。伸长只检查新接部分，避开其他设施、梯子和实体地形。
    pub fn extension_problem(&self, owner: u8, f: &PlacedFurniture, axis: u8, length: u8) -> Option<&'static str> {
        if !f.built || f.owner != owner || f.should_restock || self.dismantling_fixture(f) || self.fixture_relocating(f.id) {
            return Some(lang::tr("sim.installation.facilities_available_do_belong_city"));
        }
        let Some(rule) = f.extension_rule(&self.resources) else { return Some(lang::tr("sim.installation.facility_stretching_component")) };
        if rule.kind == ExtensionKind::Pipe { return Some(lang::tr("sim.installation.please_use_pump_take_over")); }
        let Some(spec) = rule.axes.get(usize::from(axis)) else { return Some(lang::tr("sim.installation.selected_direction_available")) };
        let old = f.extensions[usize::from(axis)];
        if length == old || length > rule.max_length { return Some(lang::tr("sim.installation.length_limited")); }
        if length < old {
            if matches!(rule.kind, ExtensionKind::Bridge | ExtensionKind::Ladder)
                && self.citizens.iter().any(|c| {
                    let p = c.cell_pos() - if rule.kind == ExtensionKind::Bridge { IVec3::Y } else { IVec3::ZERO };
                    (length + 1..=old).any(|n| section(f, spec, n).any(|cell| cell == p))
                }) { return Some(lang::tr("sim.installation.still_hearthlings_passing_through")); }
            return None;
        }
        for p in (extent(rule, old) + 1..=extent(rule, length)).flat_map(|n| section(f, spec, n)) {
            if !self.terrain.in_bounds(p.x, p.y, p.z) || self.terrain.is_blocked(p.x, p.y, p.z)
                || self.terrain.is_ladder(p.x, p.y, p.z) || self.terrain.is_solid_support(p.x, p.y, p.z)
                || self.furniture.iter().any(|other| other.id != f.id && other.covers_cell(&self.resources, p)) {
                return Some(lang::tr("sim.installation.impediments_stretch_beyond_map"));
            }
            if rule.kind == ExtensionKind::Bridge && (self.citizens.iter().any(|c| c.cell_pos() == p)
                || (1..=2).any(|dy| self.terrain.is_blocked(p.x, p.y + dy, p.z))) {
                return Some(lang::tr("sim.installation.we_ll_need_two_passages"));
            }
        }
        None
    }

    //只有权威端能改变通行和传动长度。
    pub(crate) fn extend_fixture(&mut self, owner: u8, id: u32, axis: u8, length: u8) {
        let Some(i) = self.furniture.iter().position(|f| f.id == id) else { return };
        if self.extension_problem(owner, &self.furniture[i], axis, length).is_some() { return; }
        let f = &mut self.furniture[i];
        f.sync_extensions(&mut self.terrain, &self.resources, false);
        f.extensions[usize::from(axis)] = length;
        f.sync_extensions(&mut self.terrain, &self.resources, true);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //漂浮物保持原始锚点，水位在同一格内变化时也使用水体的实际质量。
    pub fn floating_height(&self, f: &PlacedFurniture) -> Option<f32> {
        let offset = self.resources.fixtures.rules.get(&self.resources.find(&f.uri)?)?.floating_mm?;
        let mut p = f.cell;
        if !self.terrain.get(p.x, p.y, p.z).is_water() { p.y -= 1; }
        if !self.terrain.get(p.x, p.y, p.z).is_water() { return None; }
        while self.terrain.get(p.x, p.y + 1, p.z).is_water() { p.y += 1; }
        let height = f32::from(crate::hydrology::stored_mass(self, p)) / f32::from(crate::hydrology::MAX_WATER_MASS);
        Some(p.y as f32 + height + f32::from(offset) * 0.001)
    }

    //绳索交替、烟囱错色由设施编号和段号决定，读档或切换客户端不会重新抽样。
    pub fn extension_poses<'a>(&'a self, f: &'a PlacedFurniture) -> impl Iterator<Item = VisitorPose<'a>> {
        let root = self.resources.fixture_position(&f.uri, f.pos, f.yaw);
        let rotation = Quat::from_rotation_y(f.yaw);
        f.extension_rule(&self.resources).into_iter().flat_map(move |rule| {
            rule.axes.iter().zip(f.extensions).filter(|(_, n)| *n > 0).flat_map(move |(axis, len)| {
                let direction = rotation * Vec3::from_array(axis.direction.map(f32::from));
                let yaw = f.yaw + f32::from(axis.turn).to_radians();
                let origin = root + rotation * Vec3::from_array(axis.origin.map(f32::from)) * 0.001;
                let pos = origin + Quat::from_rotation_y(yaw) * Vec3::from_array(axis.offset.map(f32::from)) * 0.001;
                let parts = (0..len).map(move |n| {
                    let index = if rule.random { (f.id ^ u32::from(n)).wrapping_mul(2654435761) >> 12 } else { u32::from(n) };
                    let model = &axis.model[index as usize % axis.model.len()];
                    let mut p = VisitorPose::standing(model, (pos + direction * f32::from(n)).to_array(), f32::from(axis.scale.get()) * 0.0001);
                    p.yaw = Some(yaw);
                    p
                });
                let end = rule.end.as_ref().map(move |model| {
                    let mut p = VisitorPose::standing(model, (root + direction * f32::from(extent(rule, len))).to_array(), 0.1);
                    p.yaw = Some(yaw);
                    p
                });
                parts.chain(end)
            })
        })
    }
}
