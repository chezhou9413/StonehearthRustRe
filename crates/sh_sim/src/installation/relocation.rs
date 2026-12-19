use glam::IVec3;

use crate::resources::SimEvent;
use super::{Delivery, ItemSource, PlacementError, PlacementReceipt, PlacementResult};
use crate::{GameWorld, building::PlacedFurniture, scheduler::adjacent_preferred_cells, storage::CarriedItem};

impl GameWorld {
    //使用中、已预约或绑定事件的家具不能搬迁。
    pub fn can_move_furniture(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.owner == owner && f.built && !f.should_restock && !f.gizmo_in_action() && f.reserved_by.is_none()
            && f.occupant_citizen.is_none() && f.treasure.is_none() && !self.traveler_has_bed(f.id)
            && !self.ceremony_monument(f.id) && !self.summoner_locked(f.id) && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f)
            && self.resources.find(&f.uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
                .is_some_and(|spec| !spec.hide_placement_ui && !spec.hide_move_ui)
            && !self.furniture.iter().any(|g| !g.built && g.delivery == Delivery::Relocating(f.id))
    }

    //先放下目标蓝图。工人抵达前保留原件的通行阻挡、箱中物品和个人归属。
    pub fn move_furniture(&mut self, owner: u8, furn_id: u32, dest_cell: IVec3, yaw: f32) -> PlacementResult {
        let f = self.furniture.iter().find(|f| f.id == furn_id && self.can_move_furniture(owner, f))
            .ok_or(PlacementError::MoveUnavailable)?;
        let rid = self.resources.find(&f.uri).ok_or(PlacementError::MoveUnavailable)?;
        if !self.installation_cell_allowed(rid, dest_cell, yaw, Some(furn_id), None) {
            return Err(PlacementError::InvalidLocation);
        }
        let (quality, maker) = (f.quality, f.maker);
        let id = self.place_furniture_blueprint(owner, f.uri.clone(), dest_cell, yaw, f.blocks_walk);
        let target = self.furniture.last_mut().unwrap();
        target.delivery = Delivery::Relocating(furn_id);
        target.quality = quality;
        target.maker = maker;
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
                return self.delivery_cell(source).map_or_else(Vec::new, |p| adjacent_preferred_cells(&self.terrain, p));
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
                target.delivery = next;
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
                let item = CarriedItem { component_id: old.component_id, maker: old.maker, ..CarriedItem::new(kind, old.quality, 1) };
                let target = self.furniture.iter_mut().find(|f| f.id == id).unwrap();
                old.id = id;
                old.cell = target.cell;
                old.pos = target.pos;
                old.yaw = target.yaw;
                old.building_id = None;
                old.built = false;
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
            self.furniture[fidx].quality = item.quality;
            self.furniture[fidx].maker = item.maker;
            self.furniture[fidx].component_id = item.component_id;
            self.furniture[fidx].delivery = crate::installation::Delivery::OnSite;
        }
        let (owner, uri, cell, yaw, pos) = {
            let f = &mut self.furniture[fidx];
            f.reserved_by = None;
            (f.owner, f.uri.clone(), f.cell, f.yaw, f.pos)
        };
        if let Some(i) = worker && self.resources.find(&uri).is_some_and(|id| self.resources.get(id).meta.raw_category == "plants") {
            crate::world_gameplay::traits::plant_contact(self, i);
        }
        let mut installed = true;
        if uri == "stonehearth:poyo:egg" {
            self.place_poyo_egg(cell);
            self.remove_furniture_raw(fidx);
        } else if let Some(rid) = self.resources.find(&uri) && let Some(species) = self.sapling_species(rid) {
            //运送途中地面可能已被挖空。保留退回实物所需的交付信息，验证通过才消耗蓝图。
            if self.installation_fits(rid, cell, yaw, None, None, Some(furn_id)) {
                self.remove_furniture_raw(fidx);
                self.plant_sapling(owner, species, cell, yaw);
            } else {
                installed = false;
                self.remove_furniture(furn_id);
                self.push_bulletin(crate::ecology::BulletinKind::Info, "树苗未能栽下".into(),
                    "预定位置已被占用或失去支撑，树苗已退回。".into(), None, Vec::new());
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
                    self.push_bulletin(crate::ecology::BulletinKind::Info, "召唤未能生效".into(),
                        "地形或占地条件不满足，召唤石已退回到放置点。".into(), None, Vec::new());
                    self.bulletins[0].recipient = Some(owner);
                    self.bulletins[0].focus_pos = Some(pos.to_array());
                }
                InstallationEffect::Installed => {
                    let f = &mut self.furniture[fidx];
                    f.built = true;
                    self.spatial.layout.furniture += 1;
                    f.sync_occupancy(&mut self.terrain, &self.resources, true);
                    self.workshop_installed(owner, &uri);
                    self.cabinet_opened(fidx);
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
            if f.delivery != Delivery::OnSite && self.take_installation(index, None).is_none() { continue; }
            //搬走原件会改变目标蓝图的下标。
            let at = self.furniture.iter().position(|f| f.id == id).unwrap();
            if self.finish_installation(at, None) { done += 1; }
        }
        done
    }
}
