use super::Upgrade;
use crate::storage::ItemQuality;
use crate::{Citizen, CitizenRace, CitizenTask, GameWorld, GearSlot, ResourceId};

//同款合并成一行，显示可领取数量和最高品质。已穿戴和已预约的实物不重复计数。
#[derive(Clone)]
pub struct GearOption {
    pub kind: ResourceId,
    pub count: u32,
    pub quality: ItemQuality,
    pub conflict: Option<GearSlot>,
}

impl Upgrade {
    //副手和头部不能抢占主装备，自动挑选主装备时也要保护已指定的配件。
    pub(super) fn conflict(&self, world: &GameWorld, c: &Citizen) -> Option<GearSlot> {
        let gear = &c.gear;
        let selected = |slot: GearSlot| gear.selected[slot as usize]
            .and_then(|kind| world.resources.get(kind).meta.equipment.as_ref());
        match self.slot {
            GearSlot::Pavise if selected(GearSlot::Accessory).is_some_and(|eq| eq.attachments.quiver)
                => Some(GearSlot::Accessory),
            GearSlot::Accessory if world.resources.get(self.kind).meta.equipment.as_ref().unwrap().attachments.quiver
                && (selected(GearSlot::Pavise).is_some() || gear.slot(GearSlot::Pavise).is_some()
                    && gear.selected[GearSlot::Accessory as usize] != Some(self.kind)) => Some(GearSlot::Pavise),
            GearSlot::LeftArm if gear.offhand_locked() || selected(GearSlot::MainHand).is_some_and(|eq| eq.blocks_offhand)
                => Some(GearSlot::MainHand),
            GearSlot::Helmet if gear.helmet_locked() || selected(GearSlot::Torso).is_some_and(|eq| eq.blocks_helmet)
                => Some(GearSlot::Torso),
            GearSlot::MainHand if gear.selected[GearSlot::LeftArm as usize].is_some()
                && world.resources.get(self.kind).meta.equipment.as_ref().unwrap().blocks_offhand => Some(GearSlot::LeftArm),
            GearSlot::Torso if gear.selected[GearSlot::Helmet as usize].is_some()
                && world.resources.get(self.kind).meta.equipment.as_ref().unwrap().blocks_helmet => Some(GearSlot::Helmet),
            _ => None,
        }
    }
}

impl GameWorld {
    //档案只列本职业可用的款式。待升级的装备允许提前指定，派工时仍会复核等级。
    pub fn gear_options(&self, c: &Citizen, slot: GearSlot) -> Vec<GearOption> {
        let worn = c.gear.slot(slot);
        let pinned = c.gear.selected[slot as usize];
        let pending = match c.task { CitizenTask::CollectGear(trip) => Some(trip), _ => None };
        let stock = self.fixture_stock_by_quality(c.owner);
        let mut options = Vec::new();
        for u in self.job_work(c).gear.iter().filter(|u| u.slot == slot) {
            let mut counts = stock[u.kind.0 as usize];
            counts[0] += self.reserve_count(c.owner, &self.resources.get(u.kind).key);
            let current = worn.filter(|item| item.resource == u.kind);
            let trip = pending.filter(|trip| trip.kind == u.kind);
            let count = counts.iter().sum();
            if count == 0 && current.is_none() && trip.is_none() && pinned != Some(u.kind) { continue; }
            let quality = counts.iter().rposition(|n| *n > 0).map(|i| ItemQuality::from_u8(i as u8 + 1))
                .into_iter().chain(current.map(|item| item.quality)).chain(trip.map(|trip| trip.grade))
                .max().unwrap_or_default();
            options.push(GearOption { kind: u.kind, count, quality, conflict: u.conflict(self, c) });
        }
        //季节修正可能产生负分，按与自动换装一致的实际分值排列。
        let rank = |row: &GearOption| {
            let u = self.gear_candidate(c, row.kind).unwrap();
            (row.conflict.is_none(), c.job_level >= u.minimum, self.gear_priority(c, row.kind),
                u.value(self, c) + self.gear_quality_value(row.quality))
        };
        options.sort_by(|a, b| {
            let (ready_a, level_a, priority_a, score_a) = rank(a);
            let (ready_b, level_b, priority_b, score_b) = rank(b);
            (ready_b, level_b, priority_b).cmp(&(ready_a, level_a, priority_a)).then_with(|| score_b.total_cmp(&score_a))
        });
        options
    }

    //命令只改变本人的选择，不凭空发放物品，也不打断战斗或其他作业。
    pub(crate) fn select_gear(&mut self, owner: u8, id: u32, slot: GearSlot, kind: Option<ResourceId>) {
        let Some(i) = self.citizens.iter().position(|c| c.owner == owner && c.id == id) else { return };
        let c = &self.citizens[i];
        if c.race == CitizenRace::Construct || c.gear.selected[slot as usize] == kind { return; }
        if let Some(id) = kind {
            let Some(u) = self.gear_candidate(c, id) else { return };
            if u.slot != slot || u.conflict(self, c).is_some() || c.gear.slot(slot).is_some_and(|old| old.ilevel < 0.0) { return; }
        }
        self.citizens[i].gear.selected[slot as usize] = kind;
        let c = &self.citizens[i];
        if let CitizenTask::CollectGear(trip) = c.task && self.upgrade_for(c, trip.kind, trip.grade).is_none() {
            crate::scheduler::interrupt_citizen_task(self, i, false);
        }
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
