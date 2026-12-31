use sh_assets::i18n as lang;
use glam::{IVec2, IVec3};
use sh_assets::{building_template::BlueprintFixture, vanilla::items::FurnitureSpec};

use crate::{ConstructionPhase, GameWorld};

//采用包含两端的地面范围做初筛，最终碰撞只看实际占用的格子。
#[derive(Clone, Copy)]
pub(crate) struct Area {
    pub min: IVec2,
    pub max: IVec2,
}

impl Area {
    //两个矩形只在共同范围内检查，避免枚举远处的牧场或猎场。
    fn intersect(self, min: IVec2, max: IVec2) -> Option<Self> {
        let area = Self { min: self.min.max(min), max: self.max.min(max) };
        area.min.cmple(area.max).all().then_some(area)
    }

    //分区占据地面上第一格，上层走廊或挑檐可以从它上方经过。
    fn blocked(self, y: i32, mut test: impl FnMut(IVec3) -> bool) -> bool {
        (self.min.y..=self.max.y).any(|z| (self.min.x..=self.max.x).any(|x| test(IVec3::new(x, y, z))))
    }
}

impl GameWorld {
    //清障和送货共享墙体、楼板、配件以及即将挖空的地面范围。
    pub(crate) fn site_occupies(&self, site: &crate::ConstructionSite, cell: IVec3) -> bool {
        if site.plan.has_footprint() { return site.plan.protected(cell); }
        let (lo, hi) = site.bounds_xz();
        let xz = IVec2::new(cell.x, cell.z);
        let inside = xz.cmpge(lo).all() && xz.cmple(hi).all();
        if inside && site.excavation.iter().any(|e| !e.done && e.cell + IVec3::Y == cell) { return true; }
        //正在砌筑的建筑在恢复派工前按真实结构和旋转后的配件占地检查。
        if inside && site.voxels.iter().any(|v| v.world_cell == cell) { return true; }
        site.fixtures.iter().any(|f| {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            !f.placed && self.fixture_cells(&f.uri, f.cell, angle).any(|p| p == cell)
        })
    }

    //送货只避开施工会占据的格子，室内未占用的地面和其他楼层仍可收货。
    pub(crate) fn construction_at(&self, cell: IVec3) -> bool {
        self.build_site_at(cell) || self.furniture.iter().any(|f| !f.built && f.covers_cell(&self.resources, cell))
    }

    //按工地批量排除预留格，独立家具、梯子与脚手架每轮只展开一次。
    pub(crate) fn receiving_slots(&self) -> Vec<bool> {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::receiving_slots"));
        let mut slots: Vec<_> = self.stockpile_slots.iter().map(|s| {
            s.is_available() && self.terrain.is_walkable(s.cell.x, s.cell.y, s.cell.z)
        }).collect();
        if !slots.contains(&true) { return slots; }
        let exclude = |slots: &mut [bool], cell: IVec3| {
            if let Some(&i) = self.stockpile_lookup.get(&cell) { slots[i] = false; }
        };
        for site in self.unfinished_buildings() {
            if !matches!(site.work_phase(), ConstructionPhase::Clearing | ConstructionPhase::Building
                | ConstructionPhase::PlacingFixtures) { continue; }
            let cells = site.plan.protected_cells();
            if cells.len() > 0 && cells.len() <= slots.len() {
                for cell in cells { exclude(&mut slots, cell); }
            } else {
                for (free, slot) in slots.iter_mut().zip(&self.stockpile_slots) {
                    if *free && self.site_occupies(site, slot.cell) { *free = false; }
                }
            }
            for s in &site.scaffolds {
                if !s.removed && s.reserved_by.is_some() { exclude(&mut slots, s.cell); }
            }
            for l in &site.ladders {
                if !l.removed && (l.built || l.reserved_by.is_some()) { exclude(&mut slots, l.cell); }
            }
        }
        for f in self.furniture.iter().filter(|f| !f.built) {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            for cell in self.fixture_cells(&f.uri, f.cell, angle) {
                exclude(&mut slots, cell);
            }
        }
        slots
    }

    //单格查询和批量派工共用工地、脚手架与梯子的占地规则。
    fn build_site_at(&self, cell: IVec3) -> bool {
        for site in self.unfinished_buildings() {
            if !matches!(site.work_phase(), ConstructionPhase::Clearing | ConstructionPhase::Building
                | ConstructionPhase::PlacingFixtures) { continue; }
            if self.site_occupies(site, cell) { return true; }
            if site.scaffolds.iter().any(|s| !s.removed && s.reserved_by.is_some() && s.cell == cell)
                || site.ladders.iter().any(|l| !l.removed && (l.built || l.reserved_by.is_some()) && l.cell == cell) {
                return true;
            }
        }
        false
    }

    //模板的结构与独立物品共用分区位置，按分区定义分别检查摆放权限。
    pub(crate) fn zone_placement_error(&self, area: Area, structure: bool, builder: Option<u8>,
        mut test: impl FnMut(IVec3) -> bool) -> Option<&'static str> {
        let rules = self.resources.construction_rules().placement;
        let mut overlaps = |p: IVec3| {
            let xz = IVec2::new(p.x, p.z);
            xz.cmpge(area.min).all() && xz.cmple(area.max).all() && test(p)
        };
        if (structure || !rules.stockpile_allows_items) && self.stockpile_slots.iter().any(|s| overlaps(s.cell)) {
            return Some(lang::tr("sim.blueprint_site.s_storage_yard_ground"));
        }
        if (structure || !rules.field_allows_items) && self.farm_plots.iter().any(|p| overlaps(p.cell)) {
            return Some(lang::tr("sim.blueprint_site.s_agricultural_land_land"));
        }
        if structure || !rules.pasture_allows_items {
            for zone in &self.pasture_zones {
                if builder == Some(zone.owner) { continue; }
                if let Some(a) = area.intersect(zone.min_xz.into(), zone.max_xz.into())
                    && a.blocked(zone.center.y, &mut test) { return Some(lang::tr("sim.blueprint_site.pastures_land")); }
            }
        }
        if structure || !rules.trapping_allows_items {
            for zone in &self.trapping_zones {
                if let Some(a) = area.intersect(zone.min_xz, zone.max_xz)
                    && a.blocked(zone.floor_y, &mut test) { return Some(lang::tr("sim.blueprint_site.s_hunting_grounds_land")); }
            }
        }
        None
    }

    //设计中的门窗可能伸出主体边界，支架和未安装的配件需在结构包围盒之外另查。
    pub(crate) fn site_placement_error(&self, area: Area, replacing: Option<u32>, moving_prop: Option<u32>,
        test: impl Fn(IVec3) -> bool) -> Option<&'static str> {
        let mut candidates = self.building_candidates(area.min, area.max);
        //未竣工的外挑配件和梯架可能越出主体占地。
        candidates.extend_from_slice(&self.spatial.buildings.open);
        candidates.sort_unstable();
        candidates.dedup();
        for i in candidates {
            let site = &self.buildings[i];
            if replacing == Some(site.id) { continue; }
            if site.scaffolds.iter().any(|s| !s.removed && (s.built || s.reserved_by.is_some()) && test(s.cell))
                || site.ladders.iter().any(|l| !l.removed && (l.built || l.reserved_by.is_some()) && test(l.cell)) {
                return Some(lang::tr("sim.blueprint_site.overlap_scaffolding_construction_ladders_use"));
            }
            let (lo, hi) = site.bounds_xz();
            if area.intersect(lo, hi).is_some() && site.voxels.iter().any(|v| test(v.world_cell)) {
                return Some(lang::tr("sim.blueprint_site.overlap_another_house_blueprint"));
            }
            for f in site.fixtures.iter().filter(|f| !f.placed) {
                let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                if self.fixture_cells(&f.uri, f.cell, angle).any(&test) {
                    return Some(lang::tr("sim.blueprint_site.overlap_spare_parts_reserved_site"));
                }
            }
        }
        for prop in &self.props {
            if Some(prop.id) == moving_prop { continue; }
            let (lo, hi) = prop.kind.bounds(prop.pos.floor().as_ivec3());
            if let Some(a) = area.intersect(IVec2::new(lo.x, lo.z), IVec2::new(hi.x - 1, hi.z - 1))
                && (lo.y..hi.y).any(|y| a.blocked(y, &test)) { return Some(lang::tr("sim.blueprint_site.camp_facilities_inside_land")); }
        }
        None
    }

    //树木长大时也要给预定的工地、未安装的家具和田垄留出空间。
    pub(crate) fn tree_growth_overlaps_plan(&self, min: IVec3, max: IVec3) -> bool {
        self.box_overlaps_plan(min, max, None)
    }

    //整块占地的设施与树木共用工地、家具和分区检查，短距离搬迁允许压住自己的原址。
    pub(crate) fn box_overlaps_plan(&self, min: IVec3, max: IVec3, moving_prop: Option<u32>) -> bool {
        let area = Area { min: IVec2::new(min.x, min.z), max: IVec2::new(max.x - 1, max.z - 1) };
        let contains = |p: IVec3| p.cmpge(min).all() && p.cmplt(max).all();
        self.zone_placement_error(area, moving_prop.is_some(), None, contains).is_some()
            || self.site_placement_error(area, None, moving_prop, contains).is_some()
            || self.furniture.iter().any(|f| {
                let Some(shape) = f.shape(&self.resources) else { return contains(f.cell) };
                let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                shape.rotated_regions(angle).any(|(lo, hi)| {
                    (f.cell + lo).cmplt(max).all() && (f.cell + hi).cmpgt(min).all()
                })
            })
    }

    //独立家具和手绘配件按旋转后的分段碰撞盒检查，搬迁时排除原物件与本次订单。
    pub(crate) fn item_placement_error(&self, spec: &FurnitureSpec, cell: IVec3, angle: i32,
        replacing: Option<u32>, moving: Option<u32>, pending: Option<u32>) -> Option<&'static str> {
        let (lo, hi) = spec.fixture_bounds(angle);
        let (min, max) = (cell + lo, cell + hi);
        let area = Area { min: IVec2::new(min.x, min.z), max: IVec2::new(max.x - 1, max.z - 1) };
        let contains = |p: IVec3| p.cmpge(min).all() && p.cmplt(max).all()
            && spec.rotated_regions(angle).any(|(a, b)| (p - cell).cmpge(a).all() && (p - cell).cmplt(b).all());
        if let Some(e) = self.zone_placement_error(area, false, None, contains) { return Some(e); }
        if let Some(e) = self.site_placement_error(area, replacing, None, contains) { return Some(e); }
        let (start, end) = spec.exact_bounds(angle);
        for f in self.furniture.iter().filter(|f| Some(f.id) != moving && Some(f.id) != pending) {
            let blocked = if let Some(other) = f.shape(&self.resources) {
                if cell.y == f.cell.y && spec.shares_floor(other) { continue; }
                let yaw = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                let delta = (f.cell - cell).as_vec3();
                other.exact_regions(yaw).any(|(a, b)| {
                    let (a, b) = (delta + a, delta + b);
                    a.cmplt(end).all() && b.cmpgt(start).all() && spec.exact_regions(angle)
                        .any(|(lo, hi)| a.cmplt(hi).all() && b.cmpgt(lo).all())
                })
            } else { contains(f.cell) };
            if blocked { return Some(lang::tr("sim.blueprint_site.overlap_existing_furniture_workstations")); }
        }
        None
    }

    //草图中的坐标已是世界坐标。原址改图时只忽略当前工地。
    pub fn draft_item_error(&self, f: &BlueprintFixture, replacing: Option<u32>,
        planned: impl Fn(IVec3) -> bool) -> Option<&'static str> {
        let id = self.resources.find(&f.uri)?;
        let spec = self.resources.get(id).meta.furniture.as_ref()?;
        if let Some(error) = self.fixture_requirement_error(id, f.local_pos, f.rotation_deg, |p| (planned(p), false)) {
            return Some(error);
        }
        self.item_placement_error(spec, f.local_pos, f.rotation_deg, replacing, None, None)
    }
}
