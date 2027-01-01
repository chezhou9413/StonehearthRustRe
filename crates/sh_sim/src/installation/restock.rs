use crate::building::PlacedFurniture;
use crate::entity::HaulSource;
use crate::scheduler::{drop_carried_for, drop_cells};
use crate::storage::CarriedItem;
use crate::{CitizenTask, GameWorld, ResourceId};
use glam::{IVec2, IVec3, Vec3};

impl PlacedFurniture {
    //连续自动加工的中间状态不能独立摆放，拆下时回收最终供餐定义指定的空容器。
    pub(crate) fn packed_kind(&self, catalog: &crate::ResourceCatalog) -> Option<ResourceId> {
        let rules = &catalog.activities;
        //已经取过餐的锅被直接拆除时也回收空锅，搬迁走独立流程保留余量。
        if self.open_servings(catalog) && let Some(empty) = &rules.service[&self.uri].empty {
            return catalog.find(empty);
        }
        let mut uri = &self.uri;
        for _ in 0..rules.refits.len() {
            let Some([stage]) = rules.refits.get(uri).map(Vec::as_slice) else { break };
            if !stage.auto { break; }
            uri = &stage.to;
            if let Some(empty) = rules.service.get(uri).and_then(|s| s.empty.as_deref()) {
                return catalog.find(empty);
            }
        }
        catalog.find(&self.uri)
    }

    //打包时保留原件身份和保质期。完整餐盘按背包中的计量单位折算份数。
    pub(crate) fn as_carried(&self, kind: ResourceId, catalog: &crate::ResourceCatalog) -> CarriedItem {
        let mut item = CarriedItem {
            component_id: self.component_id,
            maker: self.maker,
            ..CarriedItem::new(kind, self.quality, 1)
        };
        if catalog.get(kind).uri == self.uri && let Some(mut food) = self.servings() {
            if !self.open_servings(catalog) {
                food.portions = catalog.get(kind).meta.food.as_ref().map_or(0, |d| d.servings);
            }
            item.food = food;
        }
        item
    }
}

impl GameWorld {
    //家具按落地楼层筛选，植株按采集层筛选，重复框选不会撤销已有任务。
    pub(crate) fn pack_rect(&mut self, owner: u8, a: IVec2, b: IVec2, floor_y: i32, plants: bool) {
        if !(0..self.terrain.size_y()).contains(&floor_y) { return; }
        let (min, max) = (a.min(b), a.max(b));
        let inside = |cell: IVec3| (min.x..=max.x).contains(&cell.x) && (min.y..=max.y).contains(&cell.z);
        if plants {
            let layer = self.harvest_layer(floor_y);
            for i in 0..self.harvest_nodes.len() {
                let n = &self.harvest_nodes[i];
                if inside(n.cell) && layer.contains(&n.cell.y) && self.terrain_explored_for(owner, n.pos) {
                    self.request_uproot(owner, n.id, None);
                }
            }
        } else {
            for i in 0..self.furniture.len() {
                let f = &self.furniture[i];
                if f.cell.y == floor_y && inside(f.cell) && !f.should_restock && self.can_undeploy(owner, f) {
                    self.set_undeploy(i, true);
                }
            }
        }
    }

    //收起命令可在取走前随时撤回。使用中的座位、宝箱、旅客床和正在搬迁的家具不能重复预约。
    pub fn can_undeploy(&self, owner: u8, f: &PlacedFurniture) -> bool {
        if !f.built || f.owner != owner || f.treasure.is_some() || f.open_servings(&self.resources) || f.opening_pile() { return false; }
        if f.should_restock { return true; }
        !f.gizmo_in_action() && f.reserved_by.is_none() && f.occupant_citizen.is_none() && !self.traveler_has_bed(f.id)
            && self.drinks_on(f).next().is_none()
            && !self.device_locked(f) && !self.nest_locked(f.id) && !self.ceremony_monument(f.id) && !self.summoner_locked(f.id) && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f)
            && !self.furniture.iter().any(|g| !g.built && g.delivery == super::Delivery::Relocating(f.id))
            && self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
                .is_some_and(|s| !s.hide_placement_ui && !s.hide_undeploy_ui)
    }

    //按切换入库标记，居民真正拿起家具时才解除原位置的碰撞。
    pub fn undeploy_furniture(&mut self, owner: u8, id: u32) -> bool {
        let Some(idx) = self.furniture.iter().position(|f| f.id == id && self.can_undeploy(owner, f)) else {
            return false;
        };
        let mark = !self.furniture[idx].should_restock;
        self.set_undeploy(idx, mark);
        true
    }

    //单件和框选共用工位释放、货物转运与撤销预约。
    fn set_undeploy(&mut self, idx: usize, mark: bool) {
        let (owner, id) = (self.furniture[idx].owner, self.furniture[idx].id);
        if mark && self.furniture[idx].fishery().is_some() { self.furniture[idx].activity = None; }
        self.furniture[idx].should_restock = mark;
        if mark {
            self.request_hauling(owner);
            if self.furniture[idx].storage.is_some() { crate::hauling::filter_changed(self, id); }
            crate::work_supplies::release_workbench(self, id);
            crate::survival_tasks::redirect_furniture_users(self, |target| target == id);
        } else if let Some(cid) = self.furniture[idx].reserved_by {
            if let Some(i) = self.citizen_index_if(cid, |c| c.haul_sources()
                .any(|s| matches!(s, HaulSource::Deployed { id: target, .. } if target == id)))
                && let Some(&mut slot) = self.citizens[i].task.haul_slot_mut() {
                crate::hauling::recheck(self, i, slot);
            }
            //清除已失效的收起预约，避免取消收起后家具永久锁死。
            self.release_furniture(id, cid);
        }
        if !mark { self.cabinet_opened(idx); }
        self.spatial.layout.furniture += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //挂件拆下后先落到本层支撑面，正下方被占用时沿地面找空位。
    pub(crate) fn fixture_drop_cell(&self, cell: IVec3) -> IVec3 {
        let y = self.terrain.landing_y(cell);
        let floor = if y > 0 { cell.with_y(y) } else { cell };
        drop_cells(self, floor, 1, None).into_iter().next().unwrap_or(floor)
    }

    //读档时让悬空成品落地，保留实物编号和有效预约，正在取件的工人从当前位置重新选路。
    pub(crate) fn settle_loose_furniture(&mut self) {
        for i in 0..self.dropped_items.len() {
            let d = &self.dropped_items[i];
            let p = d.cell;
            if d.stored_slot.is_some() || self.terrain.is_solid_support(p.x, p.y - 1, p.z)
                || self.resources.get(d.kind).meta.furniture.is_none() { continue; }
            let cell = self.fixture_drop_cell(p);
            if cell == p { continue; }
            let d = &mut self.dropped_items[i];
            d.cell = cell;
            d.pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            d.haul_retry_at = 0.0;
            if let Some(cid) = d.reserved_by
                && let Some(c) = self.citizens.by_id_mut(cid)
                && let CitizenTask::HaulPickup { source, slot_idx } | CitizenTask::PickingUp { source, slot_idx, .. } = c.task
                && source == HaulSource::Ground(d.id) && c.carrying.is_none() {
                c.path.clear();
                c.task = CitizenTask::HaulPickup { source, slot_idx };
            }
            if !self.stock_ground_item(i) && let Some(owner) = self.haul_owner(&self.dropped_items[i]) {
                self.request_hauling(owner);
            }
            self.spatial.layout.items += 1;
            self.ledger.mark_dirty();
        }
    }

    //收起箱柜时清空内容，已经用于其他安装任务的物品按原蓝图续领。
    pub(crate) fn empty_removed_storage(&mut self, f: PlacedFurniture) {
        let Some(storage) = f.storage else { return; };
        if let Some(group) = storage.link_group { self.clear_lone_storage(f.owner, group); }
        self.release_storage(f.id, f.cell, f.owner, storage);
    }

    //读档时按当前物品定义移除误设的仓位，保留其中的实物和安装预约。
    pub(crate) fn restore_fixture_storage(&mut self) {
        for index in 0..self.furniture.len() {
            let f = &mut self.furniture[index];
            let Some(kind) = self.resources.find(&f.uri) else { continue };
            let meta = &self.resources.get(kind).meta;
            f.is_bed = meta.furniture.as_ref().is_some_and(|spec| spec.is_bed);
            if f.storage.is_none() || meta.storage.is_some() || self.resources.fuels.contains_key(&kind) { continue; }
            let (id, cell, owner) = (f.id, f.cell, f.owner);
            if let Some(storage) = f.storage.take() {
                self.release_storage(id, cell, owner, storage);
            }
        }
    }

    //容器消失后，已认领的物品继续交给原蓝图，其余物品留在原地。
    fn release_storage(&mut self, fixture: u32, cell: IVec3, owner: u8, storage: crate::storage::ContainerStorage) {
        let cell = self.fixture_drop_cell(cell);
        for (id, item) in storage.installation_claims {
            let source = super::ItemSource::Container(fixture, item.quality, item.maker);
            self.drop_installation_item(id, item, cell, owner, super::Delivery::Waiting(source));
        }
        for item in storage.items.into_iter().chain(storage.fuel.into_iter().flat_map(|bin| bin.items)) {
            drop_carried_for(self, cell, item, Some(owner));
        }
    }

    //交接时把原件直接交给搬运者，避免在地面同时出现另一件成品。
    pub(crate) fn pick_up_deployed(&mut self, id: u32, cid: u32, kind: ResourceId) -> Option<CarriedItem> {
        if self.traveler_has_bed(id) || self.summoner_locked(id) { return None; }
        let owner = self.citizens.by_id(cid)?.work_player();
        let idx = self.furniture.iter().position(|f| {
            f.id == id && f.owner == owner && f.built && f.should_restock && f.reserved_by == Some(cid)
                && f.occupant_citizen.is_none() && f.treasure.is_none()
                && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f)
                && f.packed_kind(&self.resources) == Some(kind)
        })?;
        self.furniture[idx].reserved_by = None;
        let f = self.remove_furniture_raw(idx);
        let item = f.as_carried(kind, &self.resources);
        self.empty_removed_storage(f);
        self.refresh_town_caps(owner);
        self.ledger.mark_dirty();
        Some(item)
    }
}
