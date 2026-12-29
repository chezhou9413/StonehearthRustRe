use sh_assets::i18n as lang;
mod changes;
mod geometry;

pub use changes::WorldDomainDelta;
pub use geometry::CompletedVoxels;

use std::collections::HashMap;

use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::building_template::BuildVoxelKind;

use crate::building::{ConstructionSite, PlacedFurniture};
use crate::crafting::WorkshopQueue;
use crate::ecology::{LivestockAnimal, PastureZone};
use crate::entity::WorldProp;
use crate::farming::{FarmPlotCell, FarmZone};
use crate::mining::{MiningZone, StandaloneLadder, TrappingZone};
use crate::resources::{DroppedItem, HarvestNode, StockpileSlot, StockpileZone};
use crate::world::GameWorld;

//读档和联机握手都先核对物品、作物的编号顺序。直接保存实物和预约，避免转换时丢失中间状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldDomainSnapshot {
    mod_counters: HashMap<String, i64>,
    #[serde(default)]
    labels: Vec<crate::mod_labels::Label>,
    mod_components: crate::mod_components::Store,
    mod_needs: crate::mod_needs::State,
    mod_battle: crate::mod_combat::State,
    work_cooldowns: std::collections::BTreeMap<u32, std::collections::BTreeMap<usize, u64>>,
    pub(crate) mod_text: std::collections::BTreeMap<String, String>,
    crafted_items: std::collections::BTreeMap<String, u32>,
    maker_names: Vec<crate::storage::ItemAuthor>,
    props: Vec<WorldProp>,
    harvest_nodes: Vec<HarvestNode>,
    dropped_items: Vec<DroppedItem>,
    stockpile_zones: Vec<StockpileZone>,
    stockpile_slots: Vec<StockpileSlot>,
    farm_zones: Vec<FarmZone>,
    farm_plots: Vec<FarmPlotCell>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    growing_saplings: Vec<crate::town::GrowingSapling>,
    mining_zones: Vec<MiningZone>,
    standalone_ladders: Vec<StandaloneLadder>,
    trapping_zones: Vec<TrappingZone>,
    buildings: Vec<ConstructionSite>,
    furniture: Vec<PlacedFurniture>,
    workshops: Vec<WorkshopQueue>,
    pasture_zones: Vec<PastureZone>,
    livestock: Vec<LivestockAnimal>,
    terrain_visibility: Vec<[u32; 2]>,
    //客户端与房主按完全相同的地层规则重建基础地形。
    pub(crate) rock_layers: crate::voxel_world::RockLayers,
    pub(crate) known_ores: Vec<u32>,
}

impl GameWorld {
    //保留任务引用的所有列表顺序，尤其不能压缩地基中已完工的格子。
    pub fn capture_domain_snapshot(&self) -> WorldDomainSnapshot {
        WorldDomainSnapshot {
            mod_counters: self.mod_counters.clone(),
            labels: self.mod_state.labels.clone(),
            mod_components: self.mod_state.components.clone(),
            mod_needs: self.mod_state.needs.clone(),
            mod_battle: self.mod_state.battle.clone(),
            work_cooldowns: self.mod_state.work_cooldowns.clone(),
            mod_text: self.mod_state.text.clone(),
            crafted_items: self.crafted_items.clone(),
            maker_names: self.maker_names.clone(),
            props: self.props.clone(),
            harvest_nodes: self.harvest_nodes.clone(),
            dropped_items: self.dropped_items.to_vec(),
            stockpile_zones: self.stockpile_zones.clone(),
            stockpile_slots: self.stockpile_slots.clone(),
            farm_zones: self.farm_zones.clone(),
            farm_plots: self.farm_plots.clone(),
            growing_saplings: self.growing_saplings.clone(),
            mining_zones: self.mining_zones.iter().map(MiningZone::snapshot).collect(),
            standalone_ladders: self.standalone_ladders.clone(),
            trapping_zones: self.trapping_zones.clone(),
            buildings: self.buildings.iter().map(ConstructionSite::snapshot).collect(),
            furniture: self.furniture.clone(),
            workshops: self.workshops.clone(),
            pasture_zones: self.pasture_zones.clone(),
            livestock: self.livestock.clone(),
            terrain_visibility: self.terrain_visibility.clone(),
            rock_layers: self.terrain.rock_layers,
            known_ores: self.terrain.known_ores.clone(),
        }
    }

    //一次接管完整实体列表，只重建可由地图和实体推导的索引。
    pub fn apply_domain_snapshot(&mut self, snap: WorldDomainSnapshot) -> Result<(), &'static str> {
        if snap.mod_components.honors.iter().any(|(&id, r)| !self.valid_title_record(id, r)) {
            return Err(lang::tr("sim.save_types.hearthlings_equipment_titles_do_match"));
        }
        if snap.furniture.iter().any(|f| !f.valid_pipe(self)) { return Err(lang::tr("sim.save_types.ineffective_pipe_water_storage_facility")); }
        if snap.furniture.iter().any(|f| !f.valid_extensions(self)) { return Err(lang::tr("sim.save_types.invalidation_direction_length_facility_snapshots")); }
        if snap.furniture.iter().any(|f| !f.valid_planter(self) || !f.valid_activity(self) || !f.valid_storage(self)) {
            return Err(lang::tr("sim.save_types.ineffective_plant_inventory_work_schedule"));
        }
        if snap.farm_zones.iter().any(|z| !z.valid_bounds(self)) {
            return Err(lang::tr("sim.save_types.agricultural_snapshots_cite_invalid_layouts"));
        }
        let slots = self.resources.building_materials().len();
        if snap.buildings.iter().any(|s| s.voxels.iter().any(|v| v.mat.slot() >= slots)
            || s.design.as_ref().is_some_and(|d| !d.valid_materials(slots))) {
            return Err(lang::tr("sim.save_types.building_snapshot_quotes_unregistered_building"));
        }
        for id in snap.known_ores { self.reveal_ore(id)?; }
        self.water_work = Default::default();
        self.spatial.layout.nodes += 1;
        self.spatial.layout.sight += 1;
        self.spatial.layout.items += 1;
        self.spatial.layout.plots += 1;
        self.spatial.layout.furniture += 1;
        self.mod_counters = snap.mod_counters;
        self.mod_state.labels = snap.labels;
        self.mod_state.components = snap.mod_components;
        self.mod_state.needs = snap.mod_needs;
        self.mod_state.battle = snap.mod_battle;
        self.mod_state.work_cooldowns = snap.work_cooldowns;
        self.mod_state.text = snap.mod_text;
        self.crafted_items = snap.crafted_items;
        self.maker_names = snap.maker_names;
        self.props = snap.props;
        self.harvest_nodes = snap.harvest_nodes;
        self.rebuild_harvest_index();
        self.dropped_items = ironvoxel::ecs::Dense::from_rows(snap.dropped_items).map_err(|_| lang::tr("sim.save_types.duplicate_entity"))?;
        self.stockpile_zones = snap.stockpile_zones;
        self.stockpile_slots = snap.stockpile_slots;
        self.farm_zones = snap.farm_zones;
        self.farm_plots = snap.farm_plots;
        self.growing_saplings = snap.growing_saplings;
        self.restore_plant_timers();
        self.mining_zones = snap.mining_zones;
        self.standalone_ladders = snap.standalone_ladders;
        self.trapping_zones = snap.trapping_zones;
        self.buildings = ironvoxel::ecs::Dense::from_rows(snap.buildings).map_err(|_| lang::tr("sim.save_types.duplicate_entity"))?;
        for site in &mut self.buildings {
            site.recount_structure(&self.resources);
            site.mesh_dirty = true;
        }
        self.rebuild_building_index();
        self.furniture = snap.furniture;
        self.rebuild_fixture_occupants();
        self.workshops = snap.workshops;
        self.pasture_zones = snap.pasture_zones;
        self.livestock = snap.livestock;
        self.terrain_visibility = snap.terrain_visibility;
        self.rebuild_zone_indexes();
        self.rebuild_map_occupancy();
        self.ledger.mark_dirty();
        Ok(())
    }

    //格子的实际预约已经随数组恢复，索引只登记位置。
    fn rebuild_zone_indexes(&mut self) {
        self.rebuild_stockpile_lookup();
        self.rebuild_farm_lookup();
        for zone in &mut self.mining_zones {
            zone.refresh_frontier(&self.terrain);
        }
    }

    //按实体当前阶段建立碰撞、道路、脚手架和可攀爬格，不重新生成或移动实体。
    fn rebuild_map_occupancy(&mut self) {
        let terrain = &mut self.terrain;
        terrain.reset_structure_and_entity_nav_flags();
        for prop in &self.props {
            let (min, end) = prop.kind.bounds(prop.pos.floor().as_ivec3());
            terrain.add_collision_box(min, end);
        }
        //可再生植物暂时枯竭时仍占地，岩堆按实际体积登记。
        for node in &self.harvest_nodes {
            let (lo, hi) = node.occupied_bounds();
            terrain.update_harvest_space(lo, hi, true);
            if let Some((min, max)) = node.collision_bounds() {
                terrain.add_collision_box(min, max);
            }
        }
        for trap in self.trapping_zones.iter().flat_map(|z| &z.traps) {
            trap.sync_occupancy(terrain, &self.resources, true);
        }
        for ladder in &self.standalone_ladders {
            for (dy, &built) in ladder.built.iter().enumerate() {
                let c = ladder.base + IVec3::Y * dy as i32;
                if built && terrain.in_bounds(c.x, c.y, c.z) && !terrain.get(c.x, c.y, c.z).is_solid() {
                    terrain.add_built_ladder(c);
                }
            }
        }
        for site in &mut self.buildings {
            //清障中的工地还没有砌筑依赖图，读档或接收联机快照时只重建占地。
            if !site.plan.has_footprint() && site.work_phase() == crate::ConstructionPhase::Clearing {
                site.reserve_clearing_cells(&self.resources);
            }
            for voxel in site.voxels.iter().filter(|v| v.placed) {
                terrain.add_built_solid(voxel.world_cell);
                if voxel.kind == BuildVoxelKind::Road {
                    terrain.set_road_cell(voxel.world_cell + IVec3::Y, true);
                }
            }
            for s in site.scaffolds.iter().filter(|s| s.built && !s.removed) {
                terrain.add_built_scaffold(s.cell);
            }
            for l in site.ladders.iter().filter(|l| l.built && !l.removed) {
                terrain.add_built_ladder(l.cell);
            }
        }
        terrain.door_cells.clear();
        terrain.pasture_barriers.clear();
        terrain.window_cells.clear();
        for g in self.towns.iter().filter_map(|t| t.story.visits.dragon_gate()) {
            g.set_gate(terrain, true);
        }
        for f in self.furniture.iter().filter(|f| f.built) {
            f.sync_occupancy(terrain, &self.resources, true);
        }
        self.sync_all_camp_layouts(true);
    }
}
