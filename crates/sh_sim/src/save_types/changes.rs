use sh_assets::i18n as lang;
use super::*;
mod progress;
mod occupancy;
mod workshops;
use workshops::WorkshopChanges;
use progress::{MiningProgress, SiteProgress};

//列表在模拟中会交换删除，传递最终长度与变化的数组位置，保持货位、农田和施工任务的下标。
#[derive(Debug, Clone, Serialize, Deserialize)]
struct ListChanges<T> {
    len: usize,
    rows: Vec<(usize, T)>,
}

impl<T: Clone + PartialEq> ListChanges<T> {
    //基准只保存上一批已发送的数据。未变化的条目不再复制，也不参与序列化。
    fn collect(sent: &mut Vec<T>, current: &[T], copy: fn(&T) -> T) -> Option<Self> {
        Self::collect_by(sent, current, copy, |_, old, new| old == new)
    }

    //只复制需要传给客机的变化行。
    fn collect_by(sent: &mut Vec<T>, current: &[T], copy: fn(&T) -> T,
        mut synced: impl FnMut(usize, &mut T, &T) -> bool) -> Option<Self> {
        let mut rows = Vec::new();
        for (i, entry) in current.iter().enumerate() {
            if sent.get_mut(i).is_some_and(|old| synced(i, old, entry)) { continue; }
            let item = copy(entry);
            if i < sent.len() { sent[i].clone_from(&item); } else { sent.push(item.clone()); }
            rows.push((i, item));
        }
        if rows.is_empty() && sent.len() == current.len() { return None; }
        sent.truncate(current.len());
        Some(Self { len: current.len(), rows })
    }

    //移除或替换影响通行的实体时才需要重建占格。
    fn changes_cells<K: PartialEq>(&self, current: &[T], shape: impl Fn(&T) -> K) -> bool {
        current.len() != self.len || self.rows.iter().any(|(i, value)| {
            current.get(*i).is_none_or(|old| shape(old) != shape(value))
        })
    }

    //TCP 保序传输，新增行必须紧接列表末尾，拒绝跳号写入。
    fn apply(self, target: &mut Vec<T>) -> Result<(), String> {
        target.truncate(self.len);
        for (i, item) in self.rows {
            if i >= self.len || i > target.len() {
                return Err(lang::trf("sim.save_types.town_walk_beyond_list", &[format_args!("{i}"), format_args!("{}", target.len())]));
            }
            if i == target.len() { target.push(item); } else { target[i] = item; }
        }
        if target.len() != self.len { return Err(lang::tr("sim.save_types.town_sync_missing_new_entries").into()); }
        Ok(())
    }
}

//移动中的居民、家畜等由姿态帧同步。这里仅传经营数据，不附带整张地形。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldDomainDelta {
    props: Option<ListChanges<WorldProp>>,
    harvest_nodes: Option<ListChanges<HarvestNode>>,
    regrowth: Vec<(usize, f32)>,
    dropped_items: Option<ListChanges<DroppedItem>>,
    stockpile_zones: Option<ListChanges<StockpileZone>>,
    stockpile_slots: Option<ListChanges<StockpileSlot>>,
    farm_zones: Option<ListChanges<FarmZone>>,
    farm_plots: Option<ListChanges<FarmPlotCell>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    growing_saplings: Option<ListChanges<crate::town::GrowingSapling>>,
    mining_zones: Option<ListChanges<MiningZone>>,
    mining_progress: Vec<MiningProgress>,
    standalone_ladders: Option<ListChanges<StandaloneLadder>>,
    trapping_zones: Option<ListChanges<TrappingZone>>,
    buildings: Option<ListChanges<ConstructionSite>>,
    site_progress: Vec<SiteProgress>,
    furniture: Option<ListChanges<PlacedFurniture>>,
    pasture_zones: Option<ListChanges<PastureZone>>,
    terrain_visibility: Option<ListChanges<[u32; 2]>>,
    new_ores: Vec<u32>,
    workshops: Vec<WorkshopChanges>,
    mod_counters: Option<HashMap<String, i64>>,
    labels: Option<Vec<crate::mod_labels::Label>>,
    mod_components: crate::mod_components::Updates,
    mod_needs: Vec<(u32, Option<Vec<u32>>)>,
    work_cooldowns: Option<std::collections::BTreeMap<u32, std::collections::BTreeMap<usize, u64>>>,
    mod_battle: Vec<(u64, Option<crate::mod_combat::Entry>)>,
    mod_text: Option<std::collections::BTreeMap<String, String>>,
    crafted_items: Option<std::collections::BTreeMap<String, u32>>,
    maker_names: Option<Vec<crate::storage::ItemAuthor>>,
}

impl WorldDomainSnapshot {
    //客机落后时只分离比对需要的数据，避免在房主主线程复制整座城的竣工体素。
    pub fn change_baseline(&mut self) -> Self {
        let sites = std::mem::take(&mut self.buildings);
        let mut baseline = self.clone();
        self.buildings = sites;
        baseline.buildings = self.buildings.iter().map(ConstructionSite::change_baseline).collect();
        baseline
    }

    //每个服务器只对比一次，所有已入房的客机共享同一批更新。
    pub fn take_changes(&mut self, world: &GameWorld) -> Option<WorldDomainDelta> {
        let workshops = self.workshops.iter_mut().zip(&world.workshops).enumerate()
            .filter_map(|(i, (old, queue))| WorkshopChanges::collect(i, old, queue)).collect();
        let maker_names = (self.maker_names != world.maker_names).then(|| {
            self.maker_names.clone_from(&world.maker_names);
            self.maker_names.clone()
        });
        let crafted_items = (self.crafted_items != world.crafted_items).then(|| {
            self.crafted_items.clone_from(&world.crafted_items);
            self.crafted_items.clone()
        });
        //已发现矿床只追加，常态按长度判断，无需扫描历史地形。
        let ores = &world.terrain.known_ores[self.known_ores.len()..];
        self.known_ores.extend_from_slice(ores);
        let mut mining_progress = Vec::new();
        let mut site_progress = Vec::new();
        let mut regrowth = Vec::new();
        let delta = WorldDomainDelta {
            new_ores: ores.to_vec(),
            mod_battle: self.mod_battle.changes(&world.mod_state.battle),
            mod_components: self.mod_components.changes(&world.mod_state.components),
            mod_needs: self.mod_needs.changes(&world.mod_state.needs),
            mod_counters: (self.mod_counters != world.mod_counters).then(|| {
                self.mod_counters.clone_from(&world.mod_counters);
                self.mod_counters.clone()
            }),
            work_cooldowns: (self.work_cooldowns != world.mod_state.work_cooldowns).then(|| {
                self.work_cooldowns.clone_from(&world.mod_state.work_cooldowns);
                self.work_cooldowns.clone()
            }),
            labels: (self.labels != world.mod_state.labels).then(|| {
                self.labels.clone_from(&world.mod_state.labels);
                self.labels.clone()
            }),
            mod_text: (self.mod_text != world.mod_state.text).then(|| {
                self.mod_text.clone_from(&world.mod_state.text);
                self.mod_text.clone()
            }),
            props: ListChanges::collect(&mut self.props, &world.props, Clone::clone),
            //再生倒计时连续变化，只在再生开始、结束或实体变化时重发整株。
            harvest_nodes: ListChanges::collect_by(&mut self.harvest_nodes, &world.harvest_nodes, Clone::clone,
                |i, old, node| {
                    if old.regrow_timer == node.regrow_timer { return old == node; }
                    if old.regrow_timer <= 0.0 || node.regrow_timer <= 0.0 { return false; }
                    old.regrow_timer = node.regrow_timer;
                    if old != node { return false; }
                    regrowth.push((i, node.regrow_timer));
                    true
                }),
            regrowth,
            dropped_items: ListChanges::collect(&mut self.dropped_items, &world.dropped_items, Clone::clone),
            stockpile_zones: ListChanges::collect(&mut self.stockpile_zones, &world.stockpile_zones, Clone::clone),
            stockpile_slots: ListChanges::collect(&mut self.stockpile_slots, &world.stockpile_slots, Clone::clone),
            farm_zones: ListChanges::collect(&mut self.farm_zones, &world.farm_zones, Clone::clone),
            farm_plots: ListChanges::collect(&mut self.farm_plots, &world.farm_plots, Clone::clone),
            growing_saplings: ListChanges::collect(&mut self.growing_saplings, &world.growing_saplings, Clone::clone),
            mining_zones: ListChanges::collect_by(&mut self.mining_zones, &world.mining_zones, MiningZone::snapshot,
                |i, old, zone| MiningProgress::collect(i, old, zone, &mut mining_progress)),
            mining_progress,
            standalone_ladders: ListChanges::collect(&mut self.standalone_ladders, &world.standalone_ladders, Clone::clone),
            trapping_zones: ListChanges::collect(&mut self.trapping_zones, &world.trapping_zones, Clone::clone),
            buildings: ListChanges::collect_by(&mut self.buildings, &world.buildings, ConstructionSite::snapshot,
                |i, old, site| SiteProgress::collect(i, old, site, &mut site_progress)),
            site_progress,
            furniture: ListChanges::collect(&mut self.furniture, &world.furniture, Clone::clone),
            pasture_zones: ListChanges::collect(&mut self.pasture_zones, &world.pasture_zones, Clone::clone),
            terrain_visibility: ListChanges::collect(&mut self.terrain_visibility, &world.terrain_visibility, Clone::clone),
            workshops,
            crafted_items,
            maker_names,
        };
        let any = !delta.new_ores.is_empty() || !delta.mod_battle.is_empty() || delta.work_cooldowns.is_some()
            || !delta.mod_components.is_empty() || !delta.mod_needs.is_empty() || delta.mod_counters.is_some() || delta.mod_text.is_some() || delta.labels.is_some()
            || !delta.workshops.is_empty() || delta.maker_names.is_some() || delta.crafted_items.is_some()
            || delta.props.is_some() || delta.harvest_nodes.is_some() || !delta.regrowth.is_empty()
            || delta.dropped_items.is_some() || delta.stockpile_zones.is_some()
            || delta.stockpile_slots.is_some() || delta.farm_zones.is_some()
            || delta.farm_plots.is_some() || delta.growing_saplings.is_some() || delta.mining_zones.is_some()
            || delta.standalone_ladders.is_some() || delta.trapping_zones.is_some()
            || delta.buildings.is_some() || !delta.site_progress.is_empty() || !delta.mining_progress.is_empty()
            || delta.furniture.is_some()
            || delta.pasture_zones.is_some() || delta.terrain_visibility.is_some();
        any.then_some(delta)
    }
}

impl GameWorld {
    //货物、农作物和工单的变化不触发全图碰撞重建。整栋建筑只在有变化时送入网格更新。
    pub fn apply_domain_changes(&mut self, mut delta: WorldDomainDelta) -> Result<(), String> {
        if delta.mod_components.honors.iter().any(|(id, r)| r.as_ref().is_some_and(|r| !self.valid_title_record(*id, r))) {
            return Err(lang::tr("sim.save_types.invalid_update_residential_equipment_title").into());
        }
        if delta.furniture.as_ref().is_some_and(|d| d.rows.iter().any(|(_, f)| !f.valid_pipe(self))) {
            return Err(lang::tr("sim.save_types.ineffective_pipe_water_storage_upgraded").into());
        }
        if delta.furniture.as_ref().is_some_and(|d| d.rows.iter().any(|(_, f)| !f.valid_extensions(self))) {
            return Err(lang::tr("sim.save_types.invalid_extension_direction_length_facility").into());
        }
        if delta.furniture.as_ref().is_some_and(|d| d.rows.iter()
            .any(|(_, f)| !f.valid_planter(self) || !f.valid_activity(self) || !f.valid_storage(self))) {
            return Err(lang::tr("sim.save_types.ineffective_plant_stockpile_upgraded_facility").into());
        }
        if delta.farm_zones.as_ref().is_some_and(|d| d.rows.iter().any(|(_, z)| !z.valid_bounds(self))) {
            return Err(lang::tr("sim.save_types.farmer_update_refers_invalid_layout").into());
        }
        for &id in &delta.new_ores { self.reveal_ore(id)?; }
        //网络会交换删除并在同一批次插入新实体，不能只比较数组长度。
        delta.sync_occupancy(self)?;
        let layout = &mut self.spatial.layout;
        let nodes_replaced = delta.harvest_nodes.as_ref().is_some_and(|d| d.changes_cells(
            &self.harvest_nodes, |n| (n.id, n.kind, n.cell, n.pos, n.scale, n.yaw),
        ));
        if nodes_replaced { layout.nodes += 1; }
        if delta.dropped_items.as_ref().is_some_and(|d| d.changes_cells(
            &self.dropped_items, |i| (i.kind, i.pos, i.loot_requested_by, i.clear_requested_by, i.haul_paused),
        )) {
            layout.items += 1;
        }
        if delta.furniture.as_ref().is_some_and(|d| d.changes_cells(&self.furniture,
            |f| (f.id, f.pos, f.yaw, f.built, f.should_restock, f.opening_pile()))) {
            layout.furniture += 1;
        }
        let slots = delta.stockpile_slots.as_ref().is_some_and(|d| d.changes_cells(&self.stockpile_slots, |s| (s.cell, s.zone_id)));
        let plots = delta.farm_plots.as_ref().is_some_and(|d| d.changes_cells(&self.farm_plots, |p| (p.cell, p.zone_id)));
        if plots { layout.plots += 1; }
        if let Some(zones) = &mut delta.mining_zones {
            for (_, zone) in &mut zones.rows { zone.refresh_frontier(&self.terrain); }
        }
        if let Some(d) = delta.props { d.apply(&mut self.props)?; }
        if let Some(d) = delta.harvest_nodes {
            for (i, node) in &d.rows {
                if self.harvest_nodes.get(*i).is_none_or(|old| old.id != node.id || old.cell != node.cell
                    || old.harvest_owner != node.harvest_owner || old.depleted != node.depleted
                    || (old.regrow_timer > 0.0) != (node.regrow_timer > 0.0)) {
                    self.harvest_index.sync_activity(node);
                }
            }
            d.apply(&mut self.harvest_nodes)?;
        }
        for (i, timer) in delta.regrowth {
            let node = self.harvest_nodes.get_mut(i).filter(|n| n.regrow_timer > 0.0 && timer > 0.0)
                .ok_or(lang::tr("sim.save_types.invalid_regrowth"))?;
            node.regrow_timer = timer;
        }
        if let Some(d) = delta.dropped_items {
            self.spatial.cargo.take();
            self.dropped_items.patch(d.len, d.rows)?;
        }
        if let Some(d) = delta.stockpile_zones { d.apply(&mut self.stockpile_zones)?; }
        if let Some(d) = delta.stockpile_slots { d.apply(&mut self.stockpile_slots)?; }
        if let Some(d) = delta.farm_zones { d.apply(&mut self.farm_zones)?; }
        if let Some(d) = delta.farm_plots {
            if !plots {
                for (i, plot) in &d.rows {
                    let old = &self.farm_plots[*i];
                    if old.owner != plot.owner { self.crop_growth.invalidate_rates(); }
                    self.crop_growth.replace(*i, old.state, plot.state);
                }
            }
            d.apply(&mut self.farm_plots)?;
            if plots { self.crop_growth.rebuild(&self.farm_plots); }
        }
        if let Some(d) = delta.growing_saplings { d.apply(&mut self.growing_saplings)?; }
        if let Some(d) = delta.mining_zones { d.apply(&mut self.mining_zones)?; }
        for change in delta.mining_progress { change.apply(self)?; }
        if let Some(d) = delta.standalone_ladders { d.apply(&mut self.standalone_ladders)?; }
        if let Some(d) = delta.trapping_zones { d.apply(&mut self.trapping_zones)?; }
        if let Some(mut d) = delta.buildings {
            let layout_changed = d.changes_cells(&self.buildings, |s| {
                (s.id, s.origin, s.size, s.owner, s.phase == crate::ConstructionPhase::Completed, s.remodels)
            });
            for (i, site) in &mut d.rows {
                let old = self.buildings.get(*i);
                //普通砌筑只改变放置标记，接收进度时保留蓝图的水平占地。
                if let Some(prev) = old && prev.id == site.id && prev.origin == site.origin && prev.remodels == site.remodels
                    && prev.phase != crate::ConstructionPhase::Designing && prev.voxels.len() == site.voxels.len() {
                    site.territory = prev.territory.clone();
                }
                site.recount_structure(&self.resources);
                if !layout_changed { self.spatial.buildings.replace_value(&self.buildings[*i], site); }
                if site.work_phase() == crate::ConstructionPhase::Clearing { site.reserve_clearing_cells(&self.resources); }
                let geometry = old.is_none_or(|prev| prev.id != site.id || prev.origin != site.origin || prev.size != site.size
                    || prev.voxels.len() != site.voxels.len()
                    || prev.voxels.iter().zip(&site.voxels).any(|(a, b)| a.placed != b.placed
                        || a.world_cell != b.world_cell || a.kind != b.kind || a.color != b.color || a.wall != b.wall));
                site.mesh_dirty = geometry || old.is_some_and(|prev| prev.mesh_dirty || !prev.changed_rows.is_empty());
            }
            self.buildings.patch(d.len, d.rows)?;
            if layout_changed { self.rebuild_building_index(); }
        }
        for change in delta.site_progress { change.apply(self)?; }
        if let Some(d) = delta.furniture {
            //同一批次可能互换床位，先撤回所有旧占用，再登记变化行。
            let users = &mut self.spatial.occupied_fixtures;
            for old in self.furniture.iter().skip(d.len).chain(d.rows.iter().filter_map(|(i, _)| self.furniture.get(*i))) {
                if let Some(id) = old.occupant_citizen { users.remove(&id); }
            }
            for (i, f) in &d.rows {
                if let Some(id) = f.occupant_citizen { users.insert(id, *i); }
            }
            d.apply(&mut self.furniture)?;
        }
        if let Some(d) = delta.pasture_zones { d.apply(&mut self.pasture_zones)?; }
        if let Some(d) = delta.terrain_visibility {
            d.apply(&mut self.terrain_visibility)?;
            self.spatial.layout.sight += 1;
        }
        for change in delta.workshops { change.apply(self)?; }
        if !delta.mod_components.is_empty() { self.mod_state.components.apply(delta.mod_components); }
        self.mod_state.needs.apply(delta.mod_needs);
        if let Some(values) = delta.mod_counters { self.mod_counters = values; }
        self.mod_state.battle.apply(delta.mod_battle);
        if let Some(timers) = delta.work_cooldowns { self.mod_state.work_cooldowns = timers; }
        if let Some(labels) = delta.labels { self.mod_state.labels = labels; }
        if let Some(text) = delta.mod_text { self.mod_state.text = text; }
        if let Some(items) = delta.crafted_items { self.crafted_items = items; }
        if let Some(names) = delta.maker_names { self.maker_names = names; }
        if slots {
            self.rebuild_stockpile_lookup();
        }
        if plots {
            self.rebuild_farm_lookup();
        }
        self.ledger.mark_dirty();
        Ok(())
    }
}
