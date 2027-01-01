use sh_assets::i18n as lang;
use std::collections::{BTreeMap, HashSet};
use glam::IVec3;
use sh_assets::building_template::{BuildMaterial, CompiledBlueprint};

use crate::building::{ConstructionPhase, SiteFixture};
use crate::crafting::ResolvedRecipe;
use crate::storage::ItemQuality;
use crate::{CitizenTask, GameWorld, ResourceId};

//安装时普通品质和未指定品质都能用任意成品。精良、优秀、大师仍需同级实物。
impl SiteFixture {
    //实物和营地领出的成品都只占用一个安装位置。
    pub fn delivered_to_site(&self) -> bool {
        self.delivered.is_some() || self.delivered_reserve.is_some()
    }

    //保留原始品质供另存，分单和预约按真正限制安装的品质分组。
    pub fn requested_quality(&self) -> Option<ItemQuality> {
        self.quality.filter(|q| *q != ItemQuality::Normal)
    }
}

//实际库存与高品质工地的未领需求分开统计，搬运中的实物已经从可领库存扣除。
pub struct FixtureSupply {
    specific: BTreeMap<ResourceId, [u32; 4]>,
    stock: Vec<[u32; 4]>,
}

impl FixtureSupply {
    //配件目录直接展示实物数量，按图纸分配时再核对指定品质的需求。
    pub fn counts(&self) -> &[[u32; 4]] { &self.stock }

    //普通和未指定品质共用零号栏，其他品质分别按实物核对。
    pub fn quality_slot(quality: Option<u8>) -> usize {
        match quality.map(ItemQuality::from_u8) {
            Some(q) if q != ItemQuality::Normal => q as usize,
            _ => 0,
        }
    }

    //新图纸先给在建工地留出指定品质，再从本图纸指定品质用完后的余量中满足普通需求。
    pub fn for_design(&self, id: ResourceId, needs: &[u32; 5]) -> [u32; 5] {
        let mut supply = [0; 5];
        for (i, amount) in self.available(id, None).into_iter().enumerate() {
            supply[i + 1] = amount;
            supply[0] += amount.saturating_sub(needs[i + 1]);
        }
        supply
    }

    //先满足指定品质，再按不限品质的需求统计总缺口。
    pub fn design_shortage(&self, id: ResourceId, needs: &[u32; 5]) -> u32 {
        needs.iter().zip(self.for_design(id, needs)).map(|(&need, have)| need.saturating_sub(have)).sum()
    }

    //先保留各工地指定品质的需求，再用其余实物满足不限品质的格子。
    pub(crate) fn for_restock(&self, id: ResourceId, needs: &[u32; 5], moving: [u32; 4]) -> [u32; 5] {
        let mut supply = [0; 5];
        let other = self.specific.get(&id).copied().unwrap_or_default();
        for i in 0..4 {
            let amount = self.stock[id.0 as usize][i] + moving[i];
            supply[i + 1] = amount;
            supply[0] += amount.saturating_sub(other[i] + needs[i + 1]);
        }
        supply
    }

    //合并补单时所有在建工地的指定品质已计入同一份需求。
    pub(crate) fn for_town(world: &GameWorld, owner: u8) -> Self {
        Self { specific: BTreeMap::new(), stock: world.available_fixture_counts(owner) }
    }

    //普通项目要给本图纸的指定品质配件留足库存，其他工地的预约由 available 处理。
    pub fn unrestricted(&self, id: ResourceId, needs: &[u32; 5]) -> u32 {
        self.available(id, None).into_iter().zip(&needs[1..])
            .map(|(n, &reserved)| n.saturating_sub(reserved)).sum()
    }

    //真正规定了品质的取件只能用这一栏，普通需求要给其他工地的指定品质留足库存。
    pub fn available(&self, id: ResourceId, required: Option<ItemQuality>) -> [u32; 4] {
        let stock = self.stock[id.0 as usize];
        if let Some(q) = required.filter(|q| *q != ItemQuality::Normal) {
            let mut selected = [0; 4];
            let i = q as usize - 1;
            selected[i] = stock[i];
            return selected;
        }
        let Some(needs) = self.specific.get(&id) else { return stock };
        std::array::from_fn(|i| stock[i].saturating_sub(needs[i]))
    }
}

impl GameWorld {
    //配件可跨蓝图和旧楼板安装。将被开挖的地形及临时脚手架不计作永久支撑。
    pub(crate) fn fixture_plan_error(&self, bp: &CompiledBlueprint, origin: IVec3,
        structure: &HashSet<IVec3>, excavation: &HashSet<IVec3>) -> Option<&'static str> {
        let mut external_regions = Vec::new();
        for (index, f) in bp.fixtures.iter().enumerate() {
            let pos = origin + f.local_pos;
            let Some(id) = self.resources.find(&f.uri) else { return Some(lang::tr("sim.blueprint_fixtures.blueprint_refers_unregistered_accessories")); };
            if let Some(error) = self.fixture_requirement_error(id, pos, f.rotation_deg, |p| {
                (structure.contains(&(p - origin)), excavation.contains(&(p - origin)))
            }) {
                return Some(error);
            }
            let Some(spec) = self.resources.get(id).meta.furniture.as_ref() else {
                //施工计划按单格摆件处理没有家具区域的随房物品，依赖正下方的楼板。
                if !structure.contains(&(f.local_pos - IVec3::Y)) { return Some(lang::tr("sim.blueprint_fixtures.tablets_need_supported_blueprint")); }
                continue;
            };
            if f.wall_mounted && spec.portal_cut.is_some() {
                if structure.is_empty() { return Some(lang::tr("sim.blueprint_fixtures.opening_doors_windows_need_installed")); }
                continue;
            }
            let mut external = false;
            for d in spec.fixture_support(f.rotation_deg, f.support_normal()) {
                let p = f.local_pos + d;
                if structure.contains(&p) || spec.placeable_on_windows && bp.fixtures.iter()
                    .filter_map(|frame| frame.window_frame(&self.resources))
                    .any(|w| w.axis == f.support_normal().abs() && w.contains(p)) { continue; }
                external = true;
                if !self.terrain.supports_fixture(origin + p, f.support_normal(), spec) || excavation.contains(&p) {
                    return Some(if f.wall_mounted { lang::tr("sim.blueprint_fixtures.s_complete_wall_behind_fittings") } else { lang::tr("sim.blueprint_fixtures.lack_continuous_ground_floors_bottom") });
                }
            }
            //随楼面安装的实体家具同样要避开结构，贴墙装饰和地毯允许与饰面共格。
            if !external && (f.wall_mounted || !spec.blocks_walk) { continue; }
            if external && ((f.wall_mounted && !spec.placeable_on_walls) || (!f.wall_mounted && !spec.placeable_on_ground)) {
                return Some(lang::tr("sim.blueprint_fixtures.parts_t_installed_surface_direction"));
            }
            for d in spec.fixture_cells(f.rotation_deg) {
                let cell = pos + d;
                if structure.contains(&(f.local_pos + d)) || (external && self.terrain.is_blocked(cell.x, cell.y, cell.z)) {
                    return Some(lang::tr("sim.blueprint_fixtures.parts_intersect_terrain_existing_objects"));
                }
            }
            if external {
                let base = f.local_pos.as_vec3();
                external_regions.extend(spec.exact_regions(f.rotation_deg)
                    .map(|(a, b)| (base + a, base + b, index, spec, f.local_pos.y)));
            }
        }
        //外部落地配件沿用原始碰撞盒判重，贴边围栏和压在地毯上的家具不再误报重叠。
        external_regions.sort_unstable_by(|a, b| a.0.x.total_cmp(&b.0.x));
        for (idx, &(lo, hi, i, spec, y)) in external_regions.iter().enumerate() {
            for &(a, b, j, other, other_y) in &external_regions[idx + 1..] {
                if a.x >= hi.x { break; }
                if i != j && !(y == other_y && spec.shares_floor(other)) && a.cmplt(hi).all() && b.cmpgt(lo).all() {
                    return Some(lang::tr("sim.blueprint_fixtures.overlapping_items_spare_parts_portfolio"));
                }
            }
        }
        None
    }

    //领料和安装时复查现场，原来的楼板可能已被拆掉。
    pub(crate) fn fixture_supported(&self, f: &SiteFixture) -> bool {
        let Some(id) = self.resources.find(&f.uri) else { return false; };
        let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
        if self.fixture_requirement_error(id, f.cell, angle, |_| (false, false)).is_some() { return false; }
        let Some(spec) = self.resources.get(id).meta.furniture.as_ref() else {
            return self.terrain.fixture_support_at(f.cell - IVec3::Y);
        };
        if f.wall_mounted && spec.portal_cut.is_some() { return true; }
        let normal = if f.wall_mounted { sh_assets::vanilla::fixtures::wall_normal(angle) } else { IVec3::Y };
        spec.fixture_support(angle, normal).all(|d| self.terrain.supports_fixture(f.cell + d, normal, spec))
    }

    //只有携带本工序预约的工人可作为在途配件的定位目标。
    pub fn fixture_carrier(&self, site_id: u32, idx: usize, fixture: &SiteFixture) -> Option<&crate::entity::Citizen> {
        let who = fixture.reserved_by?;
        self.citizens.by_id(who).filter(|c| matches!(c.task, CitizenTask::WorkSupply(trip)
            if trip.fixture_job() == Some((site_id, idx))))
    }

    //工人已预约了货源或正把配件送往工地时，这一件不再占用其他可领库存。
    pub fn fixture_on_way(&self, site_id: u32, idx: usize, fixture: &SiteFixture) -> bool {
        self.fixture_carrier(site_id, idx, fixture).is_some()
    }

    //短键和完整标识指向同一件配件时只分配一次库存，未登记的标识保留原文供玩家排查。
    pub fn fixture_group<'a>(&'a self, uri: &'a str) -> &'a str {
        self.resources.find(uri).map_or(uri, |id| self.resources.get(id).uri.as_str())
    }

    //只计尚未有人领取的配件，收起明细时无需按品种和品质分组。
    pub fn pending_fixtures<'a>(&'a self, site: &'a crate::ConstructionSite,
        mut grouped: Option<&mut BTreeMap<&'a str, [u32; 5]>>) -> u32 {
        if site.phase == ConstructionPhase::Demolishing { return 0; }
        let mut count = 0;
        for (idx, f) in site.fixtures.iter().enumerate() {
            if f.placed || f.delivered_to_site()
                || self.fixture_on_way(site.id, idx, f) { continue; }
            count += 1;
            if let Some(rows) = grouped.as_deref_mut() {
                rows.entry(self.fixture_group(&f.uri)).or_default()[f.requested_quality().map_or(0, |q| q as usize)] += 1;
            }
        }
        count
    }

    //造价栏会单独分配选中图纸的需求，排除该工地避免重复扣减。派工时检查全城。
    pub fn fixture_supply(&self, owner: u8, exclude: Option<u32>) -> FixtureSupply {
        let mut specific = BTreeMap::<ResourceId, [u32; 4]>::new();
        for site in self.unfinished_buildings().filter(|s| s.owner == owner && Some(s.id) != exclude && !s.free_build
            && matches!(s.phase, ConstructionPhase::Clearing | ConstructionPhase::Building | ConstructionPhase::PlacingFixtures)) {
            for (idx, f) in site.fixtures.iter().enumerate() {
                let Some(quality) = f.requested_quality() else { continue };
                if f.placed || f.delivered_to_site()
                    || self.fixture_on_way(site.id, idx, f) { continue; }
                if let Some(id) = self.resources.find(&f.uri) {
                    specific.entry(id).or_default()[quality as usize - 1] += 1;
                }
            }
        }
        FixtureSupply { specific, stock: self.available_fixture_counts(owner) }
    }

    //自动下单和造价栏只使用建材定义指定的工坊。
    pub fn building_crafter(&self, mat: BuildMaterial) -> Option<crate::JobId> {
        let alias = self.resources.building_resource(mat).auto_job.as_deref()?;
        crate::JobId::by_alias(&self.resources, alias)
    }

    //多份配方优先选择本城能立即接手的工匠。缺少人手或等级不足时仍可提前排单。
    pub fn blueprint_recipe(&self, owner: u8, rid: ResourceId, crafter: Option<crate::JobId>) -> Option<&ResolvedRecipe> {
        let jobs = crate::JobId::crafters(&self.resources).filter(|&job| crafter.is_none_or(|required| job == required));
        jobs.flat_map(|job| self.workshop_recipes(owner, job))
            .filter(|r| !r.ignore_recycling && r.primary_item() == rid)
            .min_by_key(|rec| {
                let active = self.available_crafter_level(owner, rec.job).is_some_and(|n| n >= rec.min_level);
                (self.workshops[rec.job.index()].paused_for(owner, false), !active, rec.min_level)
            })
    }

    //只订购本次开工增加的配件缺口，避免多座在建房屋重复抵扣同一件库存。
    fn fixture_shortages(&self, site: &crate::ConstructionSite) -> Vec<(ResourceId, u32)> {
        if site.fixtures.is_empty() { return Vec::new(); }
        let stock = FixtureSupply::for_town(self, site.owner);
        let mut previous = BTreeMap::new();
        for other in self.unfinished_buildings().filter(|s| s.owner == site.owner && s.id != site.id
            && s.phase != ConstructionPhase::Paused && s.can_restock()) {
            self.pending_fixtures(other, Some(&mut previous));
        }
        let mut current = BTreeMap::new();
        self.pending_fixtures(site, Some(&mut current));
        current.into_iter().filter_map(|(uri, needs)| {
            let id = self.resources.find(uri)?;
            let old = previous.get(uri).copied().unwrap_or_default();
            let total = std::array::from_fn(|i| old[i] + needs[i]);
            let count = stock.design_shortage(id, &total) - stock.design_shortage(id, &old);
            (count > 0).then_some((id, count))
        }).collect()
    }

    //开工时建材按图纸订购，门窗和家具先按品质分配已有实物。
    pub(crate) fn order_blueprint_fixtures(&mut self, index: usize) -> Vec<(crate::JobId, u32)> {
        let site = &self.buildings[index];
        let owner = site.owner;
        let units = self.resources.building_costs(&site.remaining_voxels(&self.resources));
        let items = self.fixture_shortages(site);
        //按工坊累计未能排入的批数，供上层缺单提示。
        let mut skipped = vec![0u32; self.workshops.len()];
        //先按建材每件能铺的格数向上取整，只有原料定义指定了职业才向该工坊下单。
        for mat in self.resources.building_materials() {
            let n = units[mat.slot()];
            if n == 0 { continue; }
            let rule = self.resources.building_resource(mat);
            let Some(alias) = &rule.auto_job else { continue };
            let Some(job) = self.building_crafter(mat) else {
                log::warn!("{}", lang::trf("sim.blueprint_fixtures.building_materials_designated_occupation_unregis", &[format_args!("{}", rule.tag), format_args!("{alias}")]));
                continue;
            };
            let rid = rule.id;
            if let Some((recipe_id, batches)) = self.blueprint_recipe(owner, rid, Some(job))
                .map(|r| (r.id.clone(), r.batches_for(rid, n)))
            {
                let queued = self.enqueue_building_batches(owner, job, &recipe_id, batches);
                skipped[job.index()] += batches - queued;
            }
        }
        //同一配方合并缺件数后按批量取整，产出品质由工匠决定。
        for (id, n) in items {
            if let Some((job, recipe_id, batches)) = self.blueprint_recipe(owner, id, None)
                .map(|r| (r.job, r.id.clone(), r.batches_for(id, n)))
            {
                let queued = self.enqueue_building_batches(owner, job, &recipe_id, batches);
                skipped[job.index()] += batches - queued;
            }
        }
        crate::JobId::crafters(&self.resources).filter_map(|job| {
            let count = skipped[job.index()];
            (count > 0).then_some((job, count))
        }).collect()
    }
}
