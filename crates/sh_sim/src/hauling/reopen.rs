use crate::nav::FailureCooldowns;
use crate::resources::StockpileFilter;
use crate::{AnimState, CitizenTask, GameWorld, ResourceId};

impl GameWorld {
    //出现匹配的新仓位后，撤销无处交货的等待，不动其他城镇和已有预约。
    fn retry_matching_cargo(&mut self, owner: u8, allow_stored: bool,
        accepts: impl Fn(&GameWorld, ResourceId) -> bool) {
        self.request_hauling(owner);
        for idx in 0..self.dropped_items.len() {
            let item = &self.dropped_items[idx];
            if item.haul_retry_at <= self.sim_time || item.reserved_by.is_some()
                || self.haul_owner(item) != Some(owner)
                || !allow_stored && item.stored_slot.is_some_and(|s| self.stockpile_accepts(self.stockpile_slots[s].zone_id, item.kind))
                || !accepts(self, item.kind) { continue; }
            self.cooldowns.forget(FailureCooldowns::pack_id(2, item.id));
            self.dropped_items[idx].haul_retry_at = 0.0;
        }
        //尚在找地方放下的居民保留手中实物，下一轮与其他改送任务一起申请新仓位。
        for idx in 0..self.citizens.len() {
            let c = &self.citizens[idx];
            if !matches!(c.task, CitizenTask::HaulLoose { .. }) || c.work_player() != owner
                || !c.carrying.is_some_and(|kind| accepts(self, kind)) { continue; }
            let c = &mut self.citizens[idx];
            c.path.clear();
            c.task = CitizenTask::Idle;
            c.idle_timer = 0.0;
            c.set_anim(AnimState::CarryIdle, true);
        }
    }

    //堆场建成或放宽分类时，原有堆场内的已存货物无需重搬。
    pub(crate) fn stockpile_opened(&mut self, owner: u8, filter: StockpileFilter) {
        self.retry_matching_cargo(owner, false, |world, kind| filter.accepts(kind, &world.resources));
    }

    //新安装、结束搬迁和改筛选使用同一通知。输入箱允许从已入库物资补货。
    pub(crate) fn cabinet_opened(&mut self, index: usize) {
        let f = &self.furniture[index];
        let Some(st) = &f.storage else { return };
        if !f.built || f.should_restock || st.is_output_box || st.free_slots() == 0
            || !self.public_cabinet(f) || self.dismantling_fixture(f) || self.fixture_relocating(f.id) { return; }
        self.retry_matching_cargo(f.owner, st.is_input_bin, |world, kind|
            world.furniture[index].storage.as_ref().unwrap().accepts(kind, &world.resources));
    }
}
