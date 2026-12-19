use std::collections::HashSet;

use sh_assets::defs::ResourceCatalog;
use sh_assets::vanilla::jobs::VanillaJobDef;

use crate::combat::{GearSlot, GearSlotItem};
use crate::entity::{Citizen, CitizenRace, OutfitStyle};
use crate::storage::CarriedItem;
use crate::{GameWorld, ResourceId};

mod pickup;
pub use pickup::GearPickup;

//按王国和职业编译可领取的物品，保留资源编号顺序供查找使用。
pub(crate) struct Upgrade {
    pub kind: ResourceId,
    pub slot: GearSlot,
    pub minimum: u8,
    level: f32,
}

impl Upgrade {
    //自带装备、不能替换的附属件和没有职业标签的道具不会成为升级目标。
    pub fn compile(resources: &ResourceCatalog, job: &VanillaJobDef) -> Vec<Self> {
        let mut base = [0.0; GearSlot::COUNT];
        for item in &job.military_gear {
            if let Some(slot) = GearSlot::recognize(&item.slot) { base[slot as usize] = item.level; }
        }
        resources.ids().filter_map(|kind| {
            let meta = &resources.get(kind).meta;
            let eq = meta.equipment.as_ref()?;
            let slot = GearSlot::recognize(&eq.slot)?;
            let initial = base[slot as usize];
            if meta.talisman_job.is_some() || initial < 0.0 || eq.ilevel <= initial
                || !eq.roles.iter().any(|role| job.roles.contains(role)) { return None; }
            Some(Self { kind, slot, minimum: eq.required_job_level, level: eq.ilevel })
        }).collect()
    }

    //先核实职业等级和副手锁定，再比较同槽偏好与装等。相同装等不会因品质差异反复换装。
    fn improves(&self, world: &GameWorld, c: &Citizen) -> bool {
        c.job_level >= self.minimum && (self.slot != GearSlot::LeftArm || !c.gear.offhand_locked())
            && c.gear.slot(self.slot).is_none_or(|old| old.ilevel >= 0.0
                && (world.gear_priority(c, old.resource), old.ilevel) < (world.gear_priority(c, self.kind), self.level))
    }
}

impl Citizen {
    //穿戴后按游戏时钟结算，倒地和意志不足时不能借装备跳过救援流程。
    pub(crate) fn step_gear_recovery(&mut self, resources: &ResourceCatalog, dt: f32) {
        if !self.gear.has_recovery { return; }
        for item in self.gear.slots.iter_mut().flatten() {
            let Some(remaining) = &mut item.pulse_remaining else { continue };
            *remaining -= dt;
            if *remaining > 0.0 { continue; }
            let rule = resources.get(item.resource).meta.equipment.as_ref().and_then(|eq| eq.recovery)
                .expect("周期恢复装备缺少状态定义");
            *remaining += rule.minutes * crate::calendar::SIM_SECONDS_PER_HOUR / 60.0;
            if self.hp <= 0.0 || self.guts < resources.max_guts() { continue; }
            let amount = if rule.percentage { rule.amount * self.max_hp } else { rule.amount };
            self.hp = (self.hp + amount).min(self.max_hp);
        }
    }
}

//只缓存可能需要领取的居民。存读档保留具体取件任务，待派名单从库存重建。
#[derive(Default)]
pub(crate) struct Requests {
    waiting: HashSet<u32>,
    blocked_at: Option<u64>,
}

impl GameWorld {
    //偏好只参与已经通过职业筛选的候选排序，不改变装备资格。
    pub fn gear_priority(&self, c: &Citizen, item: ResourceId) -> i16 {
        self.town(c.owner).orders.gear_priorities.get(&c.id).and_then(|row| row.get(&item)).copied().unwrap_or(0)
    }

    //删除零权重记录。居民正在领取旧目标时先解除对应预约，再按新偏好派工。
    pub fn set_gear_priority(&mut self, owner: u8, id: u32, item: ResourceId, priority: i16) {
        let Some(i) = self.citizens.iter().position(|c| c.owner == owner && c.id == id) else { return };
        if self.gear_priority(&self.citizens[i], item) == priority { return; }
        let entries = &mut self.town_mut(owner).orders.gear_priorities;
        if priority == 0 {
            let row = entries.get_mut(&id).unwrap();
            row.remove(&item);
            if row.is_empty() { entries.remove(&id); }
        } else {
            entries.entry(id).or_default().insert(item, priority);
        }
        if matches!(self.citizens[i].task, crate::CitizenTask::CollectGear(_)) {
            crate::scheduler::interrupt_citizen_task(self, i, false);
        }
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //库存、职业或道路变化时集中找出需要换装的居民，不在每个模拟步逐人清点仓库。
    pub(crate) fn refresh_gear_requests(&mut self) {
        let _timing = sh_assets::profile::subsystem("装备需求", concat!(module_path!(), "::refresh_gear_requests"));
        if !self.equipment_dirty && !self.gear_requests.blocked_at.is_some_and(|r| r != self.terrain.nav_revision) {
            return;
        }
        self.equipment_dirty = false;
        let mut requests = std::mem::take(&mut self.gear_requests);
        requests.waiting.clear();
        requests.blocked_at = None;
        let mut stock = HashSet::new();
        for d in &self.dropped_items {
            if self.resources.get(d.kind).meta.equipment.is_some() {
                stock.insert((self.drop_owner(d), d.kind));
            }
        }
        for f in &self.furniture {
            let Some(st) = &f.storage else { continue };
            for item in &st.items {
                let kind = item.resource_id();
                if self.resources.get(kind).meta.equipment.is_some() { stock.insert((f.owner, kind)); }
            }
        }
        for c in &self.citizens {
            if c.race == CitizenRace::Construct { continue; }
            if self.job_work(c).gear.iter().any(|candidate| candidate.improves(self, c)
                && (stock.contains(&(c.owner, candidate.kind))
                    || self.reserve_count(c.owner, &self.resources.get(candidate.kind).key) > 0)) {
                requests.waiting.insert(c.id);
            }
        }
        self.gear_requests = requests;
    }

    //派工和抵达时使用相同的职业资格与槽位检查。
    fn upgrade_for(&self, c: &Citizen, kind: ResourceId) -> Option<&Upgrade> {
        let choices = &self.job_work(c).gear;
        let index = choices.binary_search_by_key(&kind.0, |entry| entry.kind.0).ok()?;
        choices[index].improves(self, c).then_some(&choices[index])
    }

    //界面预览仅判断职业、槽位和替换价值，不扫描库存或执行寻路。
    pub fn can_upgrade_gear(&self, c: &Citizen, kind: ResourceId) -> bool {
        c.race != CitizenRace::Construct && self.upgrade_for(c, kind).is_some()
    }

    //安置伤员或居民去世时卸下可掉落的装备，职业信物仍由转职和离城流程处理。
    pub(crate) fn return_personal_gear(&mut self, i: usize) {
        for slot in GearSlot::ALL {
            let Some(item) = self.citizens[i].gear.slot(slot) else { continue };
            let eq = self.resources.get(item.resource).meta.equipment.as_ref().expect("已穿戴物品缺少装备定义");
            if eq.no_drop || eq.ilevel == 0.0 { continue; }
            let old = self.citizens[i].gear.slots[slot as usize].take().expect("装备已在槽位中");
            if slot == GearSlot::Torso { self.citizens[i].outfit_style = OutfitStyle::JobDefault; }
            self.return_gear(i, old);
        }
        self.citizens[i].gear.sync_summary();
        self.equipment_dirty = true;
    }

    //转职先腾出新职业配发的槽位，其他槽位按职业标签留用。装等和等级门槛只在重新领取时检查。
    pub(crate) fn change_job_equipment(&mut self, i: usize) {
        for slot in GearSlot::ALL {
            let c = &self.citizens[i];
            let Some(item) = c.gear.slot(slot) else { continue };
            if self.job_work(c).default_equipment[slot as usize].is_empty() {
                let eq = self.resources.get(item.resource).meta.equipment.as_ref().expect("已穿戴物品缺少装备定义");
                let job = self.job_definition(c.owner, c.job).expect("换装时缺少职业定义");
                if eq.roles.iter().any(|role| job.roles.contains(role)) { continue; }
            }
            let old = self.citizens[i].gear.slots[slot as usize].take().expect("装备已在槽位中");
            self.return_gear(i, old);
        }
        self.citizens[i].gear.sync_summary();
        self.refresh_gear_outfit(i);
        self.equipment_dirty = true;
    }

    //职业自带或不可掉落的物品随换装消失，其他装备按原品质和署名归还本城。
    fn return_gear(&mut self, i: usize, old: GearSlotItem) {
        let eq = self.resources.get(old.resource).meta.equipment.as_ref().expect("已穿戴物品缺少装备定义");
        if eq.no_drop || eq.destroy_on_drop || eq.ilevel == 0.0 { return; }
        let c = &self.citizens[i];
        let item = CarriedItem { component_id: old.component_id, maker: old.maker, ..CarriedItem::new(old.resource, old.quality, 1) };
        crate::scheduler::drop_carried_for(self, c.cell_pos(), item, Some(c.owner));
    }

    //装备网格按实物渲染，人物肖像沿用现有服装样式。
    fn refresh_gear_outfit(&mut self, i: usize) {
        let c = &mut self.citizens[i];
        let Some(item) = c.gear.slot(GearSlot::Torso) else { return };
        c.outfit_style = if item.bonuses.cold_resist { OutfitStyle::Winter }
            else if item.def >= 18.0 { OutfitStyle::ArmorSteel }
            else if item.def >= 12.0 { OutfitStyle::ArmorIron }
            else if item.def >= 7.0 { OutfitStyle::ArmorLeather }
            else if item.def >= 4.0 { OutfitStyle::ArmorCloth }
            else { OutfitStyle::Fine };
    }
}
