use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3};
use sh_assets::building_template::CompiledBlueprint;

use super::{overlap::Area, support::SupportGroups};
use crate::GameWorld;

//结构和配件各自保留真实占格，贴边找位置时只平移查询坐标。
pub struct TemplateFootprint {
    structure: HashSet<IVec3>,
    fixtures: HashSet<IVec3>,
    removed: HashSet<IVec3>,
    groups: SupportGroups,
    bottom: HashMap<IVec2, i32>,
    min: IVec3,
    max: IVec3,
}

impl TemplateFootprint {
    //横向尺寸用于粗筛，柱、挑檐和空心家具的空隙由逐格检查保留。
    pub fn new(world: &GameWorld, bp: &CompiledBlueprint) -> Result<Self, &'static str> {
        let size = IVec3::new(world.terrain.size_x(), world.terrain.size_y(), world.terrain.size_z());
        if bp.voxels.is_empty() && bp.fixtures.is_empty() || bp.size.cmple(IVec3::ZERO).any() {
            return Err(lang::tr("sim.blueprint_site.blueprint_does_have_construction_structure"));
        }
        if bp.size.cmpgt(size).any() { return Err(lang::tr("sim.blueprint_site.construction_beyond_map_boundaries")); }
        let slots = world.resources.building_materials().len();
        if bp.design.as_ref().is_some_and(|d| !d.valid_materials(slots)) {
            return Err(lang::tr("sim.blueprint_site.architectural_design_refers_unregistered_buildin"));
        }
        let mut structure = HashSet::with_capacity(bp.voxels.len());
        let mut fixtures = HashSet::new();
        let mut bottom = HashMap::new();
        let (mut min, mut max) = (IVec3::ZERO, bp.size - IVec3::ONE);
        let mut include = |p: IVec3| {
            min = min.min(p);
            max = max.max(p);
            let y = bottom.entry(IVec2::new(p.x, p.z)).or_insert(p.y);
            *y = (*y).min(p.y);
        };
        for v in &bp.voxels {
            if v.mat.slot() >= slots { return Err(lang::tr("sim.blueprint_site.blueprint_refers_unregistered_building_materials")); }
            if v.local.cmple(-size).any() || v.local.cmpge(size).any() { return Err(lang::tr("sim.blueprint_site.construction_beyond_map_boundaries")); }
            if !structure.insert(v.local) { return Err(lang::tr("sim.blueprint_site.repetitive_building_blocks_same_location")); }
            include(v.local);
        }
        for f in &bp.fixtures {
            let Some(id) = world.resources.find(&f.uri) else { return Err(lang::tr("sim.blueprint_site.blueprint_refers_unregistered_accessories")); };
            let meta = &world.resources.get(id).meta;
            if meta.open_loot { return Err(lang::tr("sim.blueprint_site.scenery_treasure_t_built_house")); }
            if meta.golem.is_some() || meta.summon_stone { return Err(lang::tr("sim.blueprint_site.statues_calling_stones_need_deployed")); }
            if f.local_pos.cmple(-size).any() || f.local_pos.cmpge(size).any() { return Err(lang::tr("sim.blueprint_site.spare_parts_beyond_map_boundary")); }
            for p in world.fixture_cells(&f.uri, f.local_pos, f.rotation_deg) {
                fixtures.insert(p);
                include(p);
            }
        }
        for f in &bp.fixtures {
            min = min.min(f.local_pos);
            max = max.max(f.local_pos);
        }
        let mut removed = super::excavation_cells(bp.voxels.iter().map(|v| (v.local, v.kind)));
        removed.extend(&fixtures);
        let groups = SupportGroups::new(bp, &removed);
        Ok(Self { structure, fixtures, removed, groups, bottom, min, max })
    }

    //边界先于世界坐标加法检查，模板的部分挂件会突出主体尺寸。
    pub(super) fn fits(&self, world: &GameWorld, origin: IVec3) -> bool {
        let size = IVec3::new(world.terrain.size_x(), world.terrain.size_y(), world.terrain.size_z());
        origin.cmpge(IVec3::ZERO).all() && origin.cmplt(size).all()
            && self.min.cmpge(-origin).all() && self.max.cmplt(size - origin).all()
    }

    //原址改图只排除正在编辑的工地，其他城镇的蓝图仍然占地。
    fn obstruction(&self, world: &GameWorld, owner: u8, origin: IVec3, replacing: Option<u32>) -> Option<&'static str> {
        let (lo, hi) = (origin + self.min, origin + self.max);
        let area = Area { min: IVec2::new(lo.x, lo.z), max: IVec2::new(hi.x, hi.z) };
        //下沉地基也不能挖走分区下方的地面。
        if !self.structure.is_empty() && let Some(reason) = world.zone_placement_error(area, true, Some(owner), |p| {
            let below = p - IVec3::Y;
            self.structure.contains(&(p - origin)) || self.structure.contains(&(below - origin))
                || self.removed.contains(&(below - origin)) && world.terrain.get(below.x, below.y, below.z).is_solid()
        }) { return Some(reason); }
        if !self.fixtures.is_empty() && let Some(reason) = world.zone_placement_error(area, false, Some(owner),
            |p| self.fixtures.contains(&(p - origin))) { return Some(reason); }
        let occupied = |p: IVec3| p.cmpge(lo).all() && p.cmple(hi).all()
            && (self.structure.contains(&(p - origin)) || self.fixtures.contains(&(p - origin)));
        if let Some(reason) = world.site_placement_error(area, replacing, None, occupied) { return Some(reason); }
        for f in &world.furniture {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            if world.fixture_cells(&f.uri, f.cell, angle).any(occupied) { return Some(lang::tr("sim.blueprint_site.furniture_workstations_already_place")); }
        }
        None
    }

    //支撑按改建后的整栋房屋判断，占地只检查新砌部分和新增配件。
    pub(super) fn check_remodel(mut self, world: &GameWorld, bp: &CompiledBlueprint,
        site: &crate::ConstructionSite, old: &HashSet<IVec3>) -> Result<(), &'static str> {
        let origin = site.origin;
        //拆掉的旧墙也不能再给新挂件提供背板。
        self.removed.extend(old.iter().map(|p| *p - origin).filter(|p| !self.structure.contains(p)));
        self.support(world, bp, origin, |p| old.contains(&p))?;
        self.fixtures.clear();
        for (f, slot) in bp.fixtures.iter().zip(&site.fixtures) {
            if slot.placed { continue; }
            for p in world.fixture_cells(&f.uri, f.local_pos, f.rotation_deg) {
                if self.structure.contains(&p) {
                    return Err(lang::tr("sim.blueprint_fixtures.parts_intersect_terrain_existing_objects"));
                }
                self.fixtures.insert(p);
            }
        }
        for v in site.voxels.iter().filter(|v| v.placed) {
            self.structure.remove(&(v.world_cell - origin));
        }
        if let Some(reason) = self.obstruction(world, site.owner, origin, Some(site.id)) { return Err(reason); }
        Ok(())
    }

    //场地没有其他物件后再检查支撑。不可把将被工人挖去的地形算入支撑。
    fn support(&self, world: &GameWorld, bp: &CompiledBlueprint, origin: IVec3,
        excluded: impl Fn(IVec3) -> bool) -> Result<(), &'static str> {
        //地基开挖不能移除基岩，预览和真正开工都应在扣料前说明原因。
        if !bp.voxels.is_empty() && self.removed.iter().any(|p| {
            let q = origin + *p;
            q.y < world.terrain.size_y() && world.terrain.get(q.x, q.y, q.z) == crate::VoxelMaterial::Bedrock
        }) {
            return Err(lang::tr("sim.blueprint_site.foundation_needs_removed_rock_please"));
        }
        if !bp.fixtures.is_empty() && let Some(e) = world.fixture_plan_error(bp, origin, &self.structure, &self.removed) {
            return Err(e);
        }
        if self.bottom.iter().any(|(p, y)| world.terrain.get(origin.x + p.x, origin.y + y, origin.z + p.y).is_water()) {
            return Err(lang::tr("sim.blueprint_site.foundation_taking_over_water"));
        }
        if self.groups.unsupported(&world.terrain, origin, excluded).next().is_some() {
            return Err(lang::tr("sim.blueprint_site.s_stand_alone_structure_blueprint"));
        }
        Ok(())
    }
}

impl GameWorld {
    //本城牧场允许加盖。只对地面和下沉地基的实际占格显示提醒。
    pub fn building_in_pasture(&self, owner: u8, cells: impl Iterator<Item = IVec3> + Clone) -> bool {
        self.pasture_zones.iter().filter(|p| p.owner == owner).any(|p|
            cells.clone().any(|cell| p.contains(cell) || p.contains(cell + IVec3::Y)))
    }

    //服务端只在玩家指定的位置放置蓝图。
    pub(super) fn check_blueprint(&self, owner: u8, bp: &CompiledBlueprint, origin: IVec3, replacing: Option<u32>) -> Result<(), &'static str> {
        let shape = TemplateFootprint::new(self, bp)?;
        if !shape.fits(self, origin) { return Err(lang::tr("sim.blueprint_site.construction_beyond_map_boundaries")); }
        if let Some(reason) = shape.obstruction(self, owner, origin, replacing) { return Err(reason); }
        shape.support(self, bp, origin, |_| false)
    }

    //贴边放置只沿鼠标移动的主轴回找，另一轴和高度沿用上个落点。
    pub fn template_origin(&self, bp: &CompiledBlueprint, shape: &TemplateFootprint,
        origin: IVec3, previous: Option<IVec3>) -> Result<IVec3, &'static str> {
        if !shape.fits(self, origin) { return Err(lang::tr("sim.blueprint_site.construction_beyond_map_boundaries")); }
        let Some(reason) = shape.obstruction(self, self.viewer, origin, None) else {
            shape.support(self, bp, origin, |_| false)?;
            return Ok(origin);
        };
        let Some(last) = previous else { return Err(reason); };
        let delta = origin - last;
        let axis = if delta.x.abs() > delta.z.abs() { 0 } else { 2 };
        let mut candidate = last;
        candidate[axis] = origin[axis];
        let direction = delta[axis].signum();
        let valid = |p| shape.fits(self, p) && shape.obstruction(self, self.viewer, p, None).is_none() && shape.support(self, bp, p, |_| false).is_ok();
        for _ in 0..self.resources.construction_rules().placement.template_slide_checks {
            if candidate == last { break; }
            if candidate != origin && valid(candidate) { return Ok(candidate); }
            candidate[axis] -= direction;
        }
        //障碍太宽时保持上个可见落点。场地已变化则取消贴边，禁止提交失效的位置。
        if last != origin && valid(last) { Ok(last) } else { Err(reason) }
    }
}
