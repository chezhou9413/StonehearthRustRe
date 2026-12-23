use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet};

use glam::IVec3;
use sh_assets::defs::ResourceId;

use crate::entity::{AnimState, PropKind};
use crate::storage::ItemQuality;
use crate::{GameWorld, KingdomKind};

//从中心向外逐圈检查，先看四个轴向，再展开侧边和角落。
fn camp_offsets(radius: i32, step: i32) -> impl Iterator<Item = (i32, i32)> {
    let rings = (step..=radius).step_by(step as usize).flat_map(move |d| {
        let axes = [(d, 0), (-d, 0), (0, d), (0, -d)];
        let sides = (step..d).step_by(step as usize).flat_map(move |t| [
            (d, t), (d, -t), (-d, t), (-d, -t), (t, d), (-t, d), (t, -d), (-t, -d),
        ]);
        axes.into_iter().chain(sides).chain([(d, d), (d, -d), (-d, d), (-d, -d)])
    });
    std::iter::once((0, 0)).chain(rings)
}

impl GameWorld {
    //旗帜在地面时以旗帜为准，移动期间仍以玩家的营地中心收货。
    fn landing_origin(&self, owner: u8) -> IVec3 {
        self.props.iter().find(|p| p.owner == owner && p.kind == PropKind::CampStandard)
            .map(|p| p.pos).unwrap_or_else(|| self.player_camp(owner)).floor().as_ivec3()
    }

    //站位和货物均落在可行走的干燥地表，避开营地设施和采集物。
    fn landing_ground(&self, x: i32, z: i32) -> Option<IVec3> {
        let y = self.terrain.surface_y(x, z)? + 1;
        let cell = IVec3::new(x, y, z);
        (self.terrain.is_dry_ground(x, z) && self.terrain.is_walkable(x, y, z)
            && !self.is_plot_blocked_by_obstacle(cell)).then_some(cell)
    }

    //开局视角和独立服务端共用落点搜索，避免停在水域或虚空上方。
    pub fn initial_camp_cell(&self) -> Result<IVec3, &'static str> {
        let (cx, cz) = (self.terrain.size_x() / 2, self.terrain.size_z() / 2);
        camp_offsets(cx.max(cz), 1).find_map(|(dx, dz)| {
            let (x, z) = (cx + dx, cz + dz);
            let cell = IVec3::new(x, self.terrain.surface_y(x, z)? + 1, z);
            self.camp_hearth_cell(cell, 0).ok().map(|_| cell)
        }).ok_or(lang::tr("sim.embark.land_flags_fires_selected_area"))
    }

    //玩家请求推荐时，从选定地块中心向外找可达木材和能摆下开局小屋的平地。
    pub fn recommended_camp(&self, cabin: &sh_assets::gameplay::StarterCabin, turns: u8) -> Option<IVec3> {
        let rules = &self.resources.vanilla.as_ref()?.embark;
        let origin = self.camp_center.floor().as_ivec3();
        let search = (rules.citizen_radius[1] * 4).min(self.terrain.size_x().max(self.terrain.size_z()));
        let reach = self.resources.harvesting.radius_squared(false);
        //同类采集物只核对一次产物，进入候选营地的采集范围后再计算站位。
        let mut kinds = HashMap::new();
        let mut wood: Vec<_> = self.nearby_harvest_nodes(origin.as_vec3(), search as f32 + reach.sqrt())
            .filter(|node| node.can_harvest(&self.resources)
            && *kinds.entry(node.kind).or_insert_with(|| node.kind.harvest_products(&self.resources, self.biome)
                .any(|id| self.tutorial_wood(id))))
            .map(|node| (node, None)).collect();
        if wood.is_empty() { return None; }
        for (dx, dz) in camp_offsets(search, 2) {
            let Some(cell) = self.landing_ground(origin.x + dx, origin.z + dz) else { continue };
            let region = self.topology.region_of(cell);
            if region == 0 { continue; }
            //在物资投放圈外留出整块平地，营旗和炉火之间留出通路。
            let rotation = sh_assets::building_template::GridTransform::new(i32::from(turns), cell);
            let left = -cabin.width / 2;
            let back = -rules.pack_radius[1] - cabin.depth;
            let clear = |x, z| {
                let p = rotation.point(IVec3::new(x, 0, z));
                self.landing_ground(p.x, p.z) == Some(p) && self.topology.region_of(p) == region
            };
            if !(back..0).all(|z| (left..left + cabin.width).all(|x| clear(x, z))) { continue; }
            let Ok(hearth) = self.camp_hearth_cell(cell, turns) else { continue };
            if self.topology.region_of(hearth) != region || rotation.source(hearth).z < 2 { continue; }
            if wood.iter_mut().any(|(node, goals)| node.pos.distance_squared(cell.as_vec3()) < reach
                && self.topology.any_connected(cell, goals.get_or_insert_with(||
                    crate::scheduler::collect_adjacent_cells_for_node(&self.terrain, node)))) {
                return Some(cell);
            }
        }
        None
    }

    //落旗预览和实际落营共同确认至少留有一处居民能站立的空地。
    pub(crate) fn has_camp_entry(&self, banner: IVec3, hearth: IVec3) -> bool {
        let Some(data) = &self.resources.vanilla else { return false };
        let radius = data.embark.citizen_radius[1];
        (-radius..=radius).any(|dz| (-radius..=radius).any(|dx| {
            let (x, z) = (banner.x + dx, banner.z + dz);
            (dx != 0 || dz != 0) && (x - hearth.x).abs().max((z - hearth.z).abs()) > 1
                && self.landing_ground(x, z).is_some()
        }))
    }

    //先给所有名册成员保留原定站位，再安置被地形挡住的成员与扩编队员。
    pub(crate) fn embark_positions(&mut self, banner: IVec3, count: usize) -> Vec<IVec3> {
        let data = self.resources.vanilla.clone().unwrap();
        let [near, far] = data.embark.citizen_radius;
        self.topology.ensure_fresh(&mut self.terrain);
        let mut cells = Vec::new();
        let mut sizes = HashMap::new();
        for p in self.placement_cells(banner, 1, far) {
            let Some(cell) = self.landing_ground(p.x, p.z) else { continue };
            let region = self.topology.region_of(cell);
            *sizes.entry(region).or_insert(0usize) += 1;
            cells.push((cell, region));
        }
        //以营地附近连片面积最大的地面为准，避免把同队成员分到悬崖两边。
        let region = cells.iter().max_by_key(|(_, id)| sizes[id]).expect_text("sim.embark.keeps_residence_time_location").1;
        let mut ground: Vec<_> = cells.into_iter().filter_map(|(p, id)| (id == region).then_some(p)).collect();
        let mut positions = vec![None; count];
        //已有居民占用的格子先记入已占集合，避免联机落营时与在场居民重叠。
        let mut taken: HashSet<_> = self.citizens.iter().map(|c| c.cell_pos()).collect();
        for (slot, [dx, dz]) in positions.iter_mut().zip(&data.embark.citizen_offsets) {
            if let Some(&cell) = ground.iter().find(|p| p.x == banner.x + dx && p.z == banner.z + dz)
                && taken.insert(cell) {
                *slot = Some(cell);
            }
        }
        ground.sort_by_key(|p| (taken.contains(p), (p.x - banner.x).abs().max((p.z - banner.z).abs()) < near));
        let mut vacant = ground.into_iter().cycle();
        positions.into_iter().map(|p| p.unwrap_or_else(|| vacant.next().unwrap())).collect()
    }

    //开局物资、商队和城镇间交易都优先选择收货方居民能抵达的空地。
    pub(crate) fn landing_cells(&mut self, owner: u8, [near, far]: [i32; 2]) -> Vec<IVec3> {
        let banner = self.landing_origin(owner);
        self.topology.ensure_fresh(&mut self.terrain);
        let regions: HashSet<_> = self.citizens.iter().filter(|c| c.owner == owner)
            .map(|c| self.topology.region_of(c.cell_pos())).filter(|r| *r != 0).collect();
        let standing: HashSet<_> = self.citizens.iter().map(|c| c.cell_pos()).collect();
        let occupied: HashSet<_> = self.dropped_items.iter().map(|d| d.cell).collect();
        let mut cells = Vec::new();
        for p in self.placement_cells(banner, near, far) {
            let Some(cell) = self.landing_ground(p.x, p.z) else { continue };
            if !regions.is_empty() && !regions.contains(&self.topology.region_of(cell)) { continue; }
            cells.push(cell);
        }
        cells.sort_by_key(|p| (self.stockpile_lookup.contains_key(p), standing.contains(p), occupied.contains(p)));
        if cells.is_empty() {
            //旗帜周围已完全封闭时，在离旗帜最近的本城居民脚边交接。
            let stand = self.citizens.iter().filter(|c| c.owner == owner).map(|c| c.cell_pos())
                .filter(|p| self.terrain.is_walkable(p.x, p.y, p.z)).min_by_key(|p| (*p - banner).length_squared());
            cells.push(stand.unwrap_or(banner));
        }
        cells
    }

    //同一批物资共用可达区域和空地列表，优先分散，拥挤时允许同格放置。
    pub(crate) fn land_supplies(&mut self, owner: u8, radius: [i32; 2],
        lots: &[(ResourceId, usize, ItemQuality)]) {
        if lots.is_empty() { return; }
        let mut spots = self.landing_cells(owner, radius).into_iter().cycle();
        for &(kind, amount, quality) in lots {
            for _ in 0..amount {
                let cell = spots.next().unwrap();
                let i = crate::scheduler::place_owned_resource(self, kind, cell, None, Some(owner));
                self.dropped_items[i].quality = quality;
            }
            if self.resources.get(kind).meta.equipment.is_some() { self.equipment_dirty = true; }
        }
    }

    //开局原料由名册前几位一人携带一件，后续交给现有的回库和放下流程。
    fn hand_out_starting_material(&mut self, first: usize, kind: ResourceId, amount: usize) -> usize {
        let handed = amount.min(self.citizens.len() - first);
        for i in first..first + handed {
            let food = crate::scheduler::fresh_food(self, kind);
            let c = &mut self.citizens[i];
            c.carrying = Some(kind);
            c.carrying_food = food;
            c.set_anim(AnimState::CarryIdle, true);
        }
        handed
    }

    //物资包和王国自带的信物都是实物，金币只记入对应玩家的账户。
    pub(crate) fn seed_starting_pack_for_town(&mut self, owner: u8, kingdom: KingdomKind, key: &str, first: usize,
        supplies: Option<&super::Supplies>) {
        let data = self.resources.vanilla.clone().expect_text("sim.embark.camping_needs_kingdom_package_catalogue");
        let start = &data.ecology.kingdoms[kingdom as usize];
        let slot = self.players.iter().find(|p| p.player_id == owner).unwrap().kingdom_profile;
        let profile = slot.map(|i| &data.kingdoms[i as usize]);
        let pack = data.loadouts(kingdom as u8, slot).iter()
            .find(|p| p.key == key).expect_text("sim.embark.material_packages_checked_site_selection");
        let mut items = Vec::new();
        //独立物资包已包含起始工具和原料，不再附送基础王国的信物。
        if !profile.is_some_and(|p| p.loadouts.is_some()) {
            let talisman = start.starting_talisman.expect_text("sim.embark.professional_tokens_checked_loading");
            let material = start.starting_resource.expect_text("sim.embark.time_loading_kingdom_s_basic");
            let amount = data.embark.starting_resource_count;
            let carried = self.hand_out_starting_material(first, material, amount);
            items.push((talisman, 1, ItemQuality::Normal));
            if amount > carried { items.push((material, amount - carried, ItemQuality::Normal)); }
        }
        let gold = if let Some(custom) = supplies {
            for (key, &amount) in &custom.items {
                let id = self.resources.find(key).expect_text("sim.embark.material_packages_checked_site_selection");
                items.push((id, amount as usize, ItemQuality::Normal));
            }
            custom.gold
        } else {
            for entry in &pack.items {
                if let Some(id) = entry.resource {
                    items.push((id, entry.amount, ItemQuality::Normal));
                }
            }
            pack.starting_gold()
        };
        if let Some(profile) = profile {
            items.extend(profile.supplies.iter().map(|&(id, n)| (id, n as usize, ItemQuality::Normal)));
        }
        self.land_supplies(owner, data.embark.pack_radius, &items);
        self.set_player_gold(owner, gold);
        self.ledger.mark_dirty();
    }

    //再出发的随行货物在起始物资之后落地，保留每批品质和原有解锁项。
    pub(crate) fn land_reembark_cargo(&mut self, crew: crate::reembark::ReEmbarkCrew) {
        let mut lots = Vec::new();
        for item in crew.items {
            if item.key == crate::reembark::GOLD_BAG {
                let gold = item.count.saturating_mul(crate::reembark::GOLD_PER_BAG);
                self.set_player_gold(0, self.gold.saturating_add(gold));
            } else if let Some(job) = crate::reembark::cargo_talisman(&self.resources, &item.key) {
                if let Some(id) = self.physical_talisman_res(0, job) {
                    lots.push((id, item.count as usize, item.quality));
                } else {
                    log::error!("{}", lang::trf("sim.embark.expedition_s_definition_item_token", &[format_args!("{}", job.label())]));
                }
            } else if let Some(id) = self.resources.find(&item.key) {
                lots.push((id, item.count as usize, item.quality));
            } else {
                *self.crafted_items.entry(item.key).or_insert(0) += item.count;
            }
        }
        let radius = self.resources.vanilla.as_ref().unwrap().embark.pack_radius;
        self.land_supplies(0, radius, &lots);
        self.unlock_recipes_for(0, crew.unlocked_recipes);
        for key in crew.unlocked_crops {
            if self.crops.find(&key).is_some() || self.crops.planters.as_ref().is_some_and(|p| p.crops.iter().any(|c| c.key == key)) {
                self.unlock_crop_for(0, &key);
            }
        }
    }
}
