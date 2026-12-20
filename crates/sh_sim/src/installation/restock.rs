use crate::building::PlacedFurniture;
use crate::entity::HaulSource;
use crate::scheduler::drop_carried_for;
use crate::storage::CarriedItem;
use crate::{GameWorld, ResourceId};

impl GameWorld {
    //收起命令可在取走前随时撤回。使用中的座位、宝箱、旅客床和正在搬迁的家具不能重复预约。
    pub fn can_undeploy(&self, owner: u8, f: &PlacedFurniture) -> bool {
        if !f.built || f.owner != owner || f.treasure.is_some() || f.open_servings(&self.resources) || f.opening_pile() { return false; }
        if f.should_restock { return true; }
        !f.gizmo_in_action() && f.reserved_by.is_none() && f.occupant_citizen.is_none() && !self.traveler_has_bed(f.id)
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
        self.furniture[idx].should_restock = mark;
        if mark {
            self.request_hauling(owner);
            if self.furniture[idx].storage.is_some() { crate::hauling::filter_changed(self, id); }
            crate::work_supplies::release_workbench(self, id);
            crate::survival_tasks::redirect_furniture_users(self, |target| target == id);
        } else if let Some(cid) = self.furniture[idx].reserved_by {
            if let Some(i) = self.citizens.iter().position(|c| c.id == cid && c.haul_sources()
                .any(|s| matches!(s, HaulSource::Deployed { id: target, .. } if target == id)))
                && let Some(&mut slot) = self.citizens[i].task.haul_slot_mut() {
                crate::hauling::recheck(self, i, slot);
            }
            //清除已失效的收起预约，避免取消收起后家具永久锁死。
            if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id && f.reserved_by == Some(cid)) {
                f.reserved_by = None;
            }
        }
        if !mark { self.cabinet_opened(idx); }
        self.spatial.layout.furniture += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //收起箱柜时清空内容，已经用于其他安装任务的物品按原蓝图续领。
    pub(crate) fn empty_removed_storage(&mut self, f: PlacedFurniture) {
        let Some(storage) = f.storage else { return; };
        for (id, item) in storage.installation_claims {
            let source = super::ItemSource::Container(f.id, item.quality, item.maker);
            self.drop_installation_item(id, item, f.cell, f.owner, super::Delivery::Waiting(source));
        }
        for item in storage.items.into_iter().chain(storage.fuel.into_iter().flat_map(|bin| bin.items)) {
            drop_carried_for(self, f.cell, item, Some(f.owner));
        }
    }

    //交接时把原件直接交给搬运者，避免在地面同时出现另一件成品。
    pub(crate) fn pick_up_deployed(&mut self, id: u32, cid: u32, kind: ResourceId) -> Option<CarriedItem> {
        if self.traveler_has_bed(id) || self.summoner_locked(id) { return None; }
        let owner = self.citizens.iter().find(|c| c.id == cid)?.work_player();
        let idx = self.furniture.iter().position(|f| {
            f.id == id && f.owner == owner && f.built && f.should_restock && f.reserved_by == Some(cid)
                && f.occupant_citizen.is_none() && f.treasure.is_none()
                && !f.is_patch_stone(&self.resources) && !self.dismantling_fixture(f)
                && self.resources.find(&f.uri) == Some(kind)
        })?;
        self.furniture[idx].reserved_by = None;
        let f = self.remove_furniture_raw(idx);
        let mut item = CarriedItem { component_id: f.component_id, maker: f.maker, ..CarriedItem::new(kind, f.quality, 1) };
        if let Some(mut food) = f.servings() {
            food.portions = self.resources.get(kind).meta.food.as_ref().map_or(0, |d| d.servings);
            item.food = food;
        }
        self.empty_removed_storage(f);
        self.refresh_town_caps(owner);
        self.ledger.mark_dirty();
        Some(item)
    }
}
