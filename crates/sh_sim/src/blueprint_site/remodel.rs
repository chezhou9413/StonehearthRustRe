use std::collections::{HashMap, HashSet};

use glam::IVec3;
use sh_assets::{building_template::CompiledBlueprint, i18n as lang, vanilla::fixtures::wall_normal};

use super::{TemplateFootprint, overlap::Area};
use crate::{ConstructionPhase, ConstructionSite, GameWorld, SiteFixture};

impl ConstructionSite {
    //暂停会先释放工人与材料预约，之后才能安全替换图纸。
    pub fn editable(&self) -> bool {
        self.design.is_some() && matches!(self.phase, ConstructionPhase::Designing | ConstructionPhase::Paused | ConstructionPhase::Completed)
    }
}

impl GameWorld {
    //已搬走的家具不再写回图纸，也不让施工队重新生产一件。
    pub fn installed_fixtures<'a>(&self, site: &'a ConstructionSite) -> Vec<&'a SiteFixture> {
        let installed: HashSet<_> = self.furniture.iter().filter(|f| f.built && f.building_id == Some(site.id))
            .map(|f| (f.cell, f.uri.as_str())).collect();
        site.fixtures.iter().filter(|f| f.placed && installed.contains(&(f.cell, f.uri.as_str()))).collect()
    }

    //保留原件的库存、使用者和运行状态。需要拆换的配件由玩家先收起。
    fn keep_installed(&self, original: &ConstructionSite, site: &mut ConstructionSite) -> Result<(), &'static str> {
        let mut slots: HashMap<_, _> = self.installed_fixtures(original).into_iter()
            .map(|f| ((f.cell, f.uri.as_str()), f)).collect();
        for f in &mut site.fixtures {
            let uri = self.fixture_group(&f.uri);
            if uri != f.uri { f.uri = uri.to_owned(); }
            if let Some(old) = slots.remove(&(f.cell, f.uri.as_str())) {
                if old.wall_mounted != f.wall_mounted || old.quality != f.quality
                    || (old.yaw.to_degrees().round() as i32 - f.yaw.to_degrees().round() as i32).rem_euclid(360) != 0 {
                    return Err(lang::tr("sim.blueprint_site.remodel_fixture"));
                }
                f.placed = true;
                f.yaw = old.yaw;
            }
        }
        if !slots.is_empty() { return Err(lang::tr("sim.blueprint_site.remodel_fixture")); }
        self.check_fixture_slots(site.owner, site.fixtures.iter().filter(|f| !f.placed).map(|f| f.uri.as_str()))
    }

    //家具、分区、梯子和站在楼板上的居民不能随局部拆墙一起失去支撑。
    pub(crate) fn check_removal(&self, removed: &HashSet<IVec3>) -> Result<(), &'static str> {
        if removed.is_empty() { return Ok(()); }
        self.check_supports(Self::removal_area(removed), |p| removed.contains(&p))
    }

    //爆炸遇到受保护的支点时只排除相应格子，一轮扫描处理全部候选格。
    pub(crate) fn protect_blast_supports(&self, cells: &mut HashSet<IVec3>) {
        if cells.is_empty() { return; }
        let _ = self.check_supports(Self::removal_area(cells), |p| {
            cells.remove(&p);
            false
        });
    }

    //分区检查只遍历拆除包围盒内的地面。
    fn removal_area(cells: &HashSet<IVec3>) -> Area {
        let min = cells.iter().copied().reduce(IVec3::min).unwrap();
        let max = cells.iter().copied().reduce(IVec3::max).unwrap();
        Area { min: glam::IVec2::new(min.x, min.z), max: glam::IVec2::new(max.x, max.z) }
    }

    //改建在首个冲突处停止，爆破则遍历全部支点。
    fn check_supports(&self, area: Area, mut blocked: impl FnMut(IVec3) -> bool) -> Result<(), &'static str> {
        if let Some(error) = self.zone_placement_error(area, true, None, |p| blocked(p - IVec3::Y)) {
            return Err(error);
        }
        if self.citizens.iter().any(|c| blocked(c.cell_pos() - IVec3::Y))
            || self.standalone_ladders.iter().any(|l| blocked(l.base - IVec3::Y)) {
            return Err(lang::tr("sim.blueprint_site.remodel_occupied"));
        }
        for f in &self.furniture {
            let angle = (f.yaw.to_degrees().round() as i32).rem_euclid(360);
            let loses_support = if let Some(spec) = f.shape(&self.resources) {
                let mut affected = |normal| spec.fixture_support(angle, normal).any(|d| blocked(f.cell + d));
                spec.placeable_on_ground && affected(IVec3::Y)
                    || spec.placeable_on_walls && spec.portal_cut.is_none() && affected(wall_normal(angle))
            } else { blocked(f.cell - IVec3::Y) };
            if loses_support { return Err(lang::tr("sim.blueprint_site.remodel_fixture")); }
        }
        Ok(())
    }

    //先核对原址和完整设计，再一次性切换到剩余工程，失败时原房不动。
    pub(super) fn remodel_building(&mut self, owner: u8, id: u32, revision: u32, bp: &CompiledBlueprint,
        origin: IVec3, auto_queue: bool) -> Result<u32, &'static str> {
        let i = self.building_index(id).filter(|&i| self.buildings[i].owner == owner)
            .ok_or(lang::tr("sim.blueprint_site.i_didn_t_find_my"))?;
        let original = &self.buildings[i];
        if original.phase == ConstructionPhase::Designing || !original.editable() || original.remodels != revision
            || self.ceremony_in_building(id) || bp.design.is_none() {
            return Err(lang::tr("sim.blueprint_site.remodel_stale"));
        }
        let shape = TemplateFootprint::new(self, bp)?;
        if !shape.fits(self, origin) { return Err(lang::tr("sim.blueprint_site.construction_beyond_map_boundaries")); }
        let mut site = ConstructionSite::from_blueprint(id, bp, origin);
        site.owner = owner;
        site.remodels = revision.wrapping_add(1);
        site.free_build = original.free_build;
        let mut remaining: HashMap<_, _> = original.voxels.iter().filter(|v| v.placed).map(|v| (v.world_cell, v)).collect();
        let old: HashSet<_> = remaining.keys().copied().collect();
        let mut changed = original.phase == ConstructionPhase::Paused;
        for v in &mut site.voxels {
            if let Some(prev) = remaining.get(&v.world_cell) && prev.mat == v.mat && prev.kind == v.kind {
                changed |= prev.color != v.color || prev.wall != v.wall;
                v.placed = true;
                remaining.remove(&v.world_cell);
            }
        }
        if !old.is_empty() && !site.voxels.iter().any(|v| old.contains(&v.world_cell)) {
            return Err(lang::tr("sim.blueprint_site.remodel_origin"));
        }
        self.keep_installed(original, &mut site)?;
        let work = original.has_supports() || site.voxels.iter().any(|v| !v.placed) || site.fixtures.iter().any(|f| !f.placed);
        if !changed && !work && remaining.is_empty() && site.name == original.name {
            return Err(lang::tr("sim.blueprint_site.remodel_unchanged"));
        }
        let removed = remaining.into_keys().collect();
        self.check_removal(&removed)?;
        shape.check_remodel(self, bp, &site, &old)?;
        self.remove_remodel_cells(i, removed);
        //保留已搭设的临时通道供工人撤离，新的施工计划负责最终拆除。
        site.scaffolds = std::mem::take(&mut self.buildings[i].scaffolds);
        site.scaffolds.retain(|s| s.built && !s.removed);
        site.ladders = std::mem::take(&mut self.buildings[i].ladders);
        site.ladders.retain(|l| l.built && !l.removed);
        site.original_ground = std::mem::take(&mut self.buildings[i].original_ground);
        if !work { site.phase = ConstructionPhase::Completed; }
        site.recount_structure(&self.resources);
        self.buildings[i] = site;
        self.rebuild_building_index();
        if work { self.begin_construction(i, auto_queue); }
        else { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        Ok(id)
    }
}
