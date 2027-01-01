use glam::IVec3;

use crate::resources::SimEvent;
use super::{Delivery, ItemSource, PlacementError, PlacementReceipt, PlacementResult};
use crate::{GameWorld, building::PlacedFurniture, scheduler::adjacent_or_self_cells, storage::CarriedItem};

impl GameWorld {
    //可移动的野生植株必须有可重新栽种的实物，且未被其他工作认领。
    pub fn movable_plant(&self, owner: u8, id: u32) -> Option<crate::ResourceId> {
        let node = self.harvest_node(id)?;
        if node.harvest_owner.is_some() || node.reserved_by.is_some() { return None; }
        let item = node.transplant_item(&self.resources, self.biome, owner)?;
        let spec = self.resources.get(item).meta.furniture.as_ref()?;
        if spec.hide_move_ui || spec.hide_placement_ui { return None; }
        self.sapling_species(item).map(|_| item)
    }

    //通过落点校验才同时预约原株和目的地，取件后沿用实物安装流程。
    pub fn move_plant(&mut self, owner: u8, node: u32, cell: IVec3, yaw: f32) -> PlacementResult {
        let item = self.movable_plant(owner, node).ok_or(PlacementError::MoveUnavailable)?;
        if !self.installation_cell_allowed(item, cell, yaw, None, None) {
            return Err(PlacementError::InvalidLocation);
        }
        let def = self.resources.get(item);
        let blocks = def.meta.furniture.as_ref().unwrap().blocks_walk;
        let id = self.place_furniture_blueprint(owner, def.uri.clone(), cell, yaw, blocks);
        self.furniture.last_mut().unwrap().delivery = Delivery::AwaitingPlant(node);
        self.request_uproot(owner, node, Some(id));
        Ok(PlacementReceipt { furniture_id: Some(id), more_items: false })
    }

    //使用中、已预约或绑定事件的家具不能搬迁。
    pub fn can_move_furniture(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.owner == owner && f.built && !f.should_restock && !f.gizmo_in_action() && !f.opening_pile() && f.reserved_by.is_none()
            && f.occupant_citizen.is_none() && f.treasure.is_none() && !self.traveler_has_bed(f.id) && self.drinks_on(f).next().is_none()
            && !self.device_locked(f) && !self.nest_locked(f.id) && !self.ceremony_monument(f.id) && !self.summoner_locked(f.id) && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f)
            && self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
                .is_some_and(|spec| !spec.hide_placement_ui && !spec.hide_move_ui)
            && !self.furniture.iter().any(|g| !g.built && g.delivery == Delivery::Relocating(f.id))
    }

    //先放下目标蓝图。工人抵达前保留原件的通行阻挡、箱中物品和个人归属。
    pub fn move_furniture(&mut self, owner: u8, furn_id: u32, dest_cell: IVec3, yaw: f32) -> PlacementResult {
        let f = self.furniture.iter().find(|f| f.id == furn_id && self.can_move_furniture(owner, f))
            .ok_or(PlacementError::MoveUnavailable)?;
        let rid = self.resources.find(&f.uri).ok_or(PlacementError::MoveUnavailable)?;
        if !self.installation_cell_allowed(rid, dest_cell, yaw, Some(furn_id), None)
            || self.tabletop_drink(&f.uri) && self.serving_table(dest_cell - IVec3::Y).is_some_and(|t| t.owner != owner) {
            return Err(PlacementError::InvalidLocation);
        }
        let (quality, maker) = (f.quality, f.maker);
        let id = self.place_furniture_blueprint(owner, f.uri.clone(), dest_cell, yaw, f.blocks_walk);
        let target = self.furniture.last_mut().unwrap();
        target.delivery = Delivery::Relocating(furn_id);
        target.quality = quality;
        target.maker = maker;
        target.refresh_quality(&self.resources);
        //搬迁单成立后原台已不可接单，暂停中的工单也要立即退料或换台。
        crate::work_supplies::release_workbench(self, furn_id);
        crate::hauling::filter_changed(self, furn_id);
        crate::survival_tasks::redirect_furniture_users(self, |target| target == furn_id);
        Ok(PlacementReceipt { furniture_id: Some(id), more_items: false })
    }

    //地面货物走到邻格，箱柜和搬迁的原件按整个家具的外围找落脚点。
    pub(crate) fn installation_pickup(&self, delivery: Delivery) -> Vec<IVec3> {
        let id = match delivery {
            Delivery::Waiting(source @ ItemSource::Ground(_)) => {
                return self.delivery_cell(source).map_or_else(Vec::new, |p| adjacent_or_self_cells(&self.terrain, p));
            }
            Delivery::Waiting(ItemSource::Container(id, ..)) => id,
            Delivery::Relocating(id) => {
                if self.traveler_has_bed(id) || self.summoner_locked(id) { return Vec::new(); }
                id
            }
            _ => return Vec::new(),
        };
        self.furniture.iter().find(|f| f.id == id && f.built
            && (!matches!(delivery, Delivery::Relocating(_))
                || (f.occupant_citizen.is_none() && !f.should_restock && !f.gizmo_in_action()
                    && f.reserved_by.is_none() && !self.dismantling_fixture(f))))
            .map_or_else(Vec::new, |f| self.installation_stands(f))
    }

    //送货与立即安装共用取件逻辑，搬迁时把原件和箱内预约整体移到新蓝图。
    pub(super) fn take_installation(&mut self, index: usize, worker: Option<u32>) -> Option<CarriedItem> {
        let bp = &self.furniture[index];
        if bp.built || bp.reserved_by != worker { return None; }
        let (id, owner) = (bp.id, bp.owner);
        let next = worker.map_or(Delivery::OnSite, Delivery::Carrying);
        match bp.delivery {
            Delivery::Waiting(source) => {
                let item = self.collect_installation_item(index, source)?;
                let target = &mut self.furniture[index];
                target.quality = item.quality;
                target.maker = item.maker;
                target.component_id = item.component_id;
                if worker.is_none() { target.place_portions(&self.resources, item.food); }
                target.delivery = next;
                self.furniture[index].refresh_quality(&self.resources);
                Some(item)
            }
            Delivery::Relocating(source) => {
                if self.traveler_has_bed(source) || self.summoner_locked(source) { return None; }
                let i = self.furniture.iter().position(|f| f.id == source && f.owner == owner && f.built
                    && !f.should_restock && !f.gizmo_in_action() && f.reserved_by.is_none() && f.occupant_citizen.is_none()
                    && f.treasure.is_none() && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f) && f.uri == bp.uri)?;
                let kind = self.resources.find(&bp.uri)?;
                //先解除搬迁关联，删除原件时才不会连带撤销本单。
                self.furniture[index].delivery = next;
                let mut old = self.remove_furniture_raw(i);
                let item = old.as_carried(kind, &self.resources);
                let target = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
                old.id = id;
                if old.fishery().is_some() { old.activity = None; }
                old.cell = target.cell;
                old.pos = target.pos;
                old.yaw = target.yaw;
                old.building_id = None;
                old.built = false;
                old.water_device = Default::default();
                old.extensions = [0; 6];
                if let Some(ward) = &mut old.titan_ward { ward.next_pulse = None; }
                old.fire.extinguish();
                old.reserved_by = worker;
                if let Some(st) = &mut old.storage { st.reserved_slots = 0; }
                old.delivery = next;
                *target = old;
                self.relocate_mod_furniture(source, id);
                for f in &mut self.furniture {
                    if let Delivery::Waiting(ItemSource::Container(container, ..)) = &mut f.delivery
                        && *container == source { *container = id; }
                }
                self.refresh_town_caps(owner);
                self.ledger.mark_dirty();
                Some(item)
            }
            _ => None,
        }
    }

    //安装落地后统一处理特殊物品、占地与城镇上限。
    pub(crate) fn finish_installation(&mut self, fidx: usize, worker: Option<usize>) -> bool {
        if self.furniture[fidx].built { return false; }
        let cast = self.furniture[fidx].requires_geomancer(&self.resources);
        let furn_id = self.furniture[fidx].id;
        let delivered = worker.and_then(|i| self.citizens[i].take_hand_cargo());
        if let Some(item) = &delivered {
            self.furniture[fidx].place_portions(&self.resources, item.food);
            self.furniture[fidx].quality = item.quality;
            self.furniture[fidx].maker = item.maker;
            self.furniture[fidx].component_id = item.component_id;
            self.furniture[fidx].delivery = crate::installation::Delivery::OnSite;
        }
        self.furniture[fidx].refresh_quality(&self.resources);
        let (owner, uri, cell, yaw, pos) = {
            let f = &mut self.furniture[fidx];
            f.reserved_by = None;
            (f.owner, f.uri.clone(), f.cell, f.yaw, f.pos)
        };
        if let Some(i) = worker && self.resources.find(&uri).is_some_and(|id| self.resources.get(id).meta.raw_category == "plants") {
            crate::world_gameplay::traits::plant_contact(self, i);
        }
        let mut installed = true;
        if self.place_bird_egg(owner, &uri, cell) {
            self.remove_furniture_raw(fidx);
        } else if let Some(rid) = self.resources.find(&uri) && let Some(species) = self.sapling_species(rid) {
            //运送途中地面可能已被挖空。保留退回实物所需的交付信息，验证通过才消耗蓝图。
            if self.installation_fits(rid, cell, yaw, None, None, Some(furn_id)) {
                let quality = self.furniture[fidx].quality;
                self.remove_furniture_raw(fidx);
                self.plant_sapling(owner, species, cell, yaw, quality);
            } else {
                installed = false;
                self.remove_furniture(furn_id);
                self.push_bulletin(crate::ecology::BulletinKind::Info, "i18n(sim.installation.seedlings_didn_t_plant_them)".into(),
                    "i18n(sim.installation.predefined_position_occupied_lost_seedlings)".into(), None, Vec::new());
                self.bulletins[0].recipient = Some(owner);
                self.bulletins[0].focus_pos = Some(pos.to_array());
            }
        } else {
            use crate::geomancy::InstallationEffect;
            match self.activate_geomancer_stone(owner, &uri, cell, yaw, Some(fidx)) {
                InstallationEffect::Consumed => { self.remove_furniture_raw(fidx); }
                InstallationEffect::Rejected => {
                    installed = false;
                    self.remove_furniture(furn_id);
                    self.push_bulletin(crate::ecology::BulletinKind::Info, "i18n(sim.installation.call_failed)".into(),
                        "i18n(sim.installation.terrain_terrain_inadequate_call_stone)".into(), None, Vec::new());
                    self.bulletins[0].recipient = Some(owner);
                    self.bulletins[0].focus_pos = Some(pos.to_array());
                }
                InstallationEffect::Installed => {
                    let f = &mut self.furniture[fidx];
                    f.built = true;
                    f.delivery = Delivery::OnSite;
                    self.spatial.layout.furniture += 1;
                    f.sync_occupancy(&mut self.terrain, &self.resources, true);
                    self.workshop_installed(owner, &uri);
                    self.cabinet_opened(fidx);
                    self.start_automatic_alteration(fidx);
                    if self.furniture[fidx].is_repairable() { self.request_repair(fidx); }
                }
            }
        }
        self.refresh_town_caps(owner);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.ledger.mark_dirty();
        if installed {
            if let Some(item) = delivered {
                self.workshop_item_used(owner, item.resource_id());
                self.events.push(SimEvent::ItemDelivered { pos, kind: item.resource_id(), animated: true });
            }
            if !cast {
                self.events.push(SimEvent::FurnitureBuilt { pos, owner, furniture_id: furn_id });
            } else if let Some(i) = worker {
                self.events.push(SimEvent::SummonStonePlaced { pos: self.citizens[i].pos });
            }
        }
        installed
    }

    //先收回在途实物，再按先箱柜后箱内货物的顺序结算。
    pub(crate) fn finish_pending_furniture(&mut self) -> usize {
        for i in 0..self.citizens.len() {
            if matches!(self.citizens[i].task, crate::CitizenTask::BuildWork {
                kind: crate::building::BuildWorkKind::BuildStandaloneFurniture { .. }, ..
            }) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
        let mut pending: Vec<_> = self.furniture.iter().filter(|f| !f.built)
            .map(|f| (matches!(f.delivery, Delivery::Waiting(ItemSource::Container(..))), f.id)).collect();
        pending.sort_by_key(|&(boxed, _)| boxed);
        let mut done = 0;
        for (_, id) in pending {
            let Some(index) = self.furniture.iter().position(|f| f.id == id && !f.built) else { continue; };
            let f = &self.furniture[index];
            let moving = if let Delivery::Relocating(source) = f.delivery { Some(source) } else { None };
            let Some(kind) = self.resources.find(&f.uri) else { continue; };
            if !self.installation_fits(kind, f.cell, f.yaw, moving, None, Some(id))
                || self.installation_plants(f).next().is_some()
                || self.installation_blocker(kind, f.cell, f.yaw).is_some() { continue; }
            if !matches!(f.delivery, Delivery::OnSite | Delivery::Construct) && self.take_installation(index, None).is_none() { continue; }
            //搬走原件会改变目标蓝图的下标。
            let at = self.furniture.iter().position(|f| f.id == id).unwrap();
            if self.finish_installation(at, None) { done += 1; }
        }
        done
    }
}
