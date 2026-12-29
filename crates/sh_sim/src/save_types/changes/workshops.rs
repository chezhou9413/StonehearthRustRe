use super::*;
use crate::CraftOrder;

//同一职业的工单按行同步，连续生产时只下发工单编号和进度。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct WorkshopChanges {
    job: usize,
    paused: Vec<u8>,
    paused_groups: [Vec<u8>; 2],
    len: usize,
    rows: Vec<(usize, CraftOrder)>,
    progress: Vec<(u32, f32)>,
}

impl WorkshopChanges {
    //增删或换序时重建房主的比较基准，正常生产只更新变化的行。
    pub(super) fn collect(job: usize, old: &mut WorkshopQueue, queue: &WorkshopQueue) -> Option<Self> {
        let mut rows = Vec::new();
        let mut progress = Vec::new();
        let len = queue.orders.len();
        let mut reordered = old.orders.len() != len;
        for (i, order) in queue.orders.iter().enumerate() {
            if let Some(prev) = old.orders.get_mut(i).filter(|p| p.id == order.id) {
                let advanced = prev.progress != order.progress;
                prev.progress = order.progress;
                if prev == order {
                    if advanced { progress.push((order.id, order.progress)); }
                    continue;
                }
                if !reordered { prev.clone_from(order); }
            } else {
                reordered = true;
            }
            rows.push((i, order.clone()));
        }
        if !reordered && rows.is_empty() && progress.is_empty()
            && old.paused_owners == queue.paused_owners && old.paused_groups == queue.paused_groups {
            return None;
        }
        if reordered { old.orders.clone_from(&queue.orders); }
        old.paused_owners.clone_from(&queue.paused_owners);
        old.paused_groups.clone_from(&queue.paused_groups);
        Some(Self { job, paused: queue.paused_owners.clone(), paused_groups: queue.paused_groups.clone(), len, rows, progress })
    }

    //队列变更先更新编号索引，再定位没有换位的生产批次。
    pub(super) fn apply(self, world: &mut GameWorld) -> Result<(), String> {
        let invalid = lang::tr("sim.save_types.workshop_number_town_sync_invalid");
        let queue = world.workshops.get_mut(self.job).ok_or(invalid)?;
        if !self.rows.is_empty() || self.len != queue.orders.len() {
            queue.orders.patch(self.len, self.rows)?;
        }
        queue.paused_owners = self.paused;
        queue.paused_groups = self.paused_groups;
        for (id, value) in self.progress {
            queue.orders.by_id_mut(id).ok_or(invalid)?.progress = value;
        }
        Ok(())
    }
}
