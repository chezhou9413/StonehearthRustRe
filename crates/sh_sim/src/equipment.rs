use sh_assets::i18n::ExpectText as _;
use std::collections::HashMap;

use sh_assets::defs::ResourceCatalog;
use sh_assets::vanilla::jobs::VanillaJobDef;

use crate::combat::{GearSlot, GearSlotItem};
use crate::entity::{Citizen, CitizenRace, OutfitStyle};
use crate::storage::{CarriedItem, ItemQuality};
use crate::{GameWorld, ResourceId};

mod kits;
mod pickup;
mod selection;
pub use pickup::GearPickup;
pub use selection::GearOption;

//按王国和职业编译可领取的物品，保留资源编号顺序供查找使用。
pub(crate) struct Upgrade {
    pub kind: ResourceId,
    pub slot: GearSlot,
    pub minimum: u8,
    initial: f32,
    levels: [f32; 4],
    multipliers: Vec<f32>,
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
            let levels = eq.seasonal_values.map(|weight| eq.ilevel + weight);
            if meta.talisman_job.is_some() || initial < 0.0 || eq.ilevel <= 0.0
                || eq.destroy_on_drop && (eq.no_drop || eq.equipment_types.iter().any(|t| t == "tool"))
                || !eq.roles.iter().any(|role| job.roles.contains(role)) { return None; }
            let multipliers = job.equipment_roles.iter().map(|role| {
                if role.types.iter().any(|t| eq.equipment_types.contains(t)) { role.multiplier } else { 1.0 }
            }).collect::<Vec<_>>();
            Some(Self { kind, slot, minimum: eq.required_job_level, initial, levels, multipliers })
        }).collect()
    }

    //按当季装等和居民选定的职业偏好计算评分。
    fn value(&self, world: &GameWorld, c: &Citizen) -> f32 {
        self.levels[world.season as usize] * self.multipliers.get(c.gear.preference as usize).copied().unwrap_or(1.0)
    }

    //指定款式可替换评分更高的装备，同款只换更高品质。等级和占位始终生效。
    fn gain(&self, world: &GameWorld, c: &Citizen, grade: ItemQuality) -> Option<f32> {
        let selected = c.gear.selected[self.slot as usize];
        if c.job_level < self.minimum || selected.is_some_and(|id| id != self.kind)
            || self.conflict(world, c).is_some() { return None; }
        let level = self.value(world, c);
        if selected.is_none() && level <= self.initial { return None; }
        let score = level + world.gear_quality_value(grade);
        let Some(old) = c.gear.slot(self.slot) else { return Some(score - self.initial) };
        if old.ilevel < 0.0 { return None; }
        let old_level = world.gear_score(c, old.resource).unwrap_or_else(|| world.worn_level(old));
        let gain = score - (old_level + world.gear_quality_value(old.quality));
        let replace = if old.resource == self.kind {
            grade > old.quality
        } else {
            selected.is_some() || (world.gear_priority(c, self.kind), gain) > (world.gear_priority(c, old.resource), 0.0)
        };
        replace.then_some(gain)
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
                .expect_text("sim.equipment.lack_definition_condition_cycle_recovery");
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
    season: Option<sh_assets::palette::Season>,
    //记录有货的居民，以及这批货中是否有本人指定的款式。
    waiting: HashMap<u32, bool>,
    blocked_at: Option<u64>,
}

impl GameWorld {
    //额外槽位只在本职业有配装或升级选项时显示。
    pub fn uses_gear_slot(&self, c: &Citizen, slot: GearSlot) -> bool {
        slot as usize <= GearSlot::Cape as usize || c.gear.slot(slot).is_some()
            || self.issued_gear(c, slot).is_some() || self.job_work(c).gear.iter().any(|g| g.slot == slot)
    }

    //评分按实物品质档位计算，普通品质为第一档。
    pub fn gear_quality_value(&self, grade: ItemQuality) -> f32 {
        self.resources.workshop_rules().settings.equipment_quality_value * grade as u8 as f32
    }

    //候选表按资源编号排序，同时校验职业、装备类型和物品编号。
    fn gear_candidate(&self, c: &Citizen, kind: ResourceId) -> Option<&Upgrade> {
        let choices = &self.job_work(c).gear;
        let index = choices.binary_search_by_key(&kind.0, |entry| entry.kind.0).ok()?;
        Some(&choices[index])
    }

    //只对已编入本职业候选表的物品返回评分。
    pub fn gear_score(&self, c: &Citizen, kind: ResourceId) -> Option<f32> {
        Some(self.gear_candidate(c, kind)?.value(self, c))
    }

    //更换偏好时只撤销本人的在途领取，保留当前实物直到找到替代品。
    pub fn set_equipment_role(&mut self, owner: u8, citizen_id: u32, role: u8) {
        let Some(i) = self.owned_citizen_index(owner, citizen_id) else { return };
        let c = &self.citizens[i];
        if c.gear.preference == role || c.race == CitizenRace::Construct ||
            self.job_definition(owner, c.job).is_none_or(|job| role as usize >= job.equipment_roles.len()) { return; }
        if matches!(c.task, crate::CitizenTask::CollectGear(_)) {
            crate::scheduler::interrupt_citizen_task(self, i, false);
        }
        self.citizens[i].gear.preference = role;
        self.citizens[i].cleric.strength = None;
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //季节修正只参与换装，不改动武器和护甲的基础属性。
    fn worn_level(&self, item: &GearSlotItem) -> f32 {
        let eq = self.resources.get(item.resource).meta.equipment.as_ref().expect_text("sim.equipment.lack_definition_equipment_worn_items");
        item.ilevel + eq.seasonal_values[self.season as usize]
    }

    //换季时撤销过期预约，退还评分为负的衣物。正分装备保留到拿到替代品。
    fn change_season_equipment(&mut self) {
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if let crate::CitizenTask::CollectGear(trip) = c.task && self.upgrade_for(c, trip.kind, trip.grade).is_none() {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
            for slot in GearSlot::ALL {
                let Some(item) = self.citizens[i].gear.slot(slot) else { continue };
                if self.citizens[i].gear.selected[slot as usize] == Some(item.resource)
                    || item.ilevel <= 0.0 || self.worn_level(item) >= 0.0 { continue; }
                let c = &mut self.citizens[i];
                let old = c.gear.slots[slot as usize].take().expect_text("sim.equipment.equipment_slots");
                if slot == GearSlot::Torso { c.outfit_style = OutfitStyle::JobDefault; }
                c.gear.sync_summary();
                self.refresh_citizen_health(i);
                self.return_gear(i, old);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
            }
        }
        self.gear_requests.season = Some(self.season);
        self.equipment_dirty = true;
    }

    //偏好只参与已经通过职业筛选的候选排序，不改变装备资格。
    pub fn gear_priority(&self, c: &Citizen, item: ResourceId) -> i16 {
        self.town(c.owner).orders.gear_priorities.get(&c.id).and_then(|row| row.get(&item)).copied().unwrap_or(0)
    }

    //删除零权重记录。居民正在领取旧目标时先解除对应预约，再按新偏好派工。
    pub fn set_gear_priority(&mut self, owner: u8, id: u32, item: ResourceId, priority: i16) {
        let Some(i) = self.owned_citizen_index(owner, id) else { return };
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
        let _timing = sh_assets::profile::subsystem("sim.equipment.equipment_requirements", concat!(module_path!(), "::refresh_gear_requests"));
        if self.gear_requests.season != Some(self.season) { self.change_season_equipment(); }
        if !self.equipment_dirty && !self.gear_requests.blocked_at.is_some_and(|r| r != self.terrain.nav_revision) {
            return;
        }
        self.equipment_dirty = false;
        let mut requests = std::mem::take(&mut self.gear_requests);
        requests.waiting.clear();
        requests.blocked_at = None;
        let mut stock = HashMap::new();
        let mut record = |owner, kind, grade| {
            let best = stock.entry((owner, kind)).or_insert(grade);
            *best = std::cmp::max(*best, grade);
        };
        for d in &self.dropped_items {
            if self.resources.get(d.kind).meta.equipment.is_some() && let Some(owner) = self.drop_owner(d) {
                record(owner, d.kind, d.quality);
            }
        }
        for f in &self.furniture {
            let Some(st) = &f.storage else { continue };
            for item in &st.items {
                let kind = item.resource_id();
                if self.resources.get(kind).meta.equipment.is_some() { record(f.owner, kind, item.quality); }
            }
        }
        for c in &self.citizens {
            if c.race == CitizenRace::Construct { continue; }
            let has_selection = c.gear.selected.iter().any(Option::is_some);
            for candidate in &self.job_work(c).gear {
                let grade = stock.get(&(c.owner, candidate.kind)).copied();
                if grade.is_none() && self.reserve_count(c.owner, &self.resources.get(candidate.kind).key) == 0 { continue; }
                if candidate.gain(self, c, grade.unwrap_or_default()).is_none() { continue; }
                let manual = c.gear.selected[candidate.slot as usize].is_some();
                requests.waiting.insert(c.id, manual);
                if manual || !has_selection { break; }
            }
        }
        self.gear_requests = requests;
    }

    //派工和抵达时使用相同的职业资格与槽位检查。
    fn upgrade_for(&self, c: &Citizen, kind: ResourceId, grade: ItemQuality) -> Option<&Upgrade> {
        let candidate = self.gear_candidate(c, kind)?;
        candidate.gain(self, c, grade).map(|_| candidate)
    }

    //界面预览仅判断职业、槽位和替换价值，不扫描库存或执行寻路。
    pub fn can_upgrade_gear(&self, c: &Citizen, kind: ResourceId) -> bool {
        self.can_upgrade_gear_quality(c, kind, ItemQuality::Normal)
    }

    //交易和装备界面可以按指定品质预览是否能替换当前实物。
    pub fn can_upgrade_gear_quality(&self, c: &Citizen, kind: ResourceId, grade: ItemQuality) -> bool {
        c.race != CitizenRace::Construct && self.upgrade_for(c, kind, grade).is_some()
    }

    //居民去世时卸下可掉落的装备，职业信物仍由转职和离城流程处理。
    pub(crate) fn return_personal_gear(&mut self, i: usize) {
        for slot in GearSlot::ALL {
            let Some(item) = self.citizens[i].gear.slot(slot) else { continue };
            let eq = self.resources.get(item.resource).meta.equipment.as_ref().expect_text("sim.equipment.lack_definition_equipment_worn_items");
            if eq.no_drop || eq.ilevel == 0.0 { continue; }
            let old = self.citizens[i].gear.slots[slot as usize].take().expect_text("sim.equipment.equipment_slots");
            if slot == GearSlot::Torso { self.citizens[i].outfit_style = OutfitStyle::JobDefault; }
            self.return_gear(i, old);
        }
        self.citizens[i].gear.sync_summary();
        self.refresh_citizen_health(i);
        self.equipment_dirty = true;
    }

    //转职先腾出新职业配发的槽位，其他槽位按职业标签留用。装等和等级门槛只在重新领取时检查。
    pub(crate) fn change_job_equipment(&mut self, i: usize) {
        self.citizens[i].gear.preference = 0;
        self.citizens[i].gear.selected = [None; GearSlot::COUNT];
        for slot in GearSlot::ALL {
            let c = &self.citizens[i];
            let Some(item) = c.gear.slot(slot) else { continue };
            if self.job_work(c).default_equipment[slot as usize].is_empty() {
                let eq = self.resources.get(item.resource).meta.equipment.as_ref().expect_text("sim.equipment.lack_definition_equipment_worn_items");
                let job = self.job_definition(c.owner, c.job).expect_text("sim.equipment.lack_definition_occupation_when_changing");
                if eq.roles.iter().any(|role| job.roles.contains(role)) { continue; }
            }
            let old = self.citizens[i].gear.slots[slot as usize].take().expect_text("sim.equipment.equipment_slots");
            self.return_gear(i, old);
        }
        self.citizens[i].gear.sync_summary();
        self.refresh_citizen_health(i);
        self.refresh_gear_outfit(i);
        self.equipment_dirty = true;
    }

    //职业自带或不可掉落的物品随换装消失，其他装备按原品质和署名归还本城。
    fn return_gear(&mut self, i: usize, old: GearSlotItem) {
        let eq = self.resources.get(old.resource).meta.equipment.as_ref().expect_text("sim.equipment.lack_definition_equipment_worn_items");
        if eq.no_drop || eq.destroy_on_drop || eq.ilevel == 0.0 { return; }
        let c = &self.citizens[i];
        let item = CarriedItem { component_id: old.component_id, maker: old.maker, ..CarriedItem::new(old.resource, old.quality, 1) };
        crate::scheduler::drop_carried_for(self, c.cell_pos(), item, Some(c.owner));
    }

    //装备网格按实物渲染，人物肖像沿用现有服装样式。
    fn refresh_gear_outfit(&mut self, i: usize) {
        let c = &mut self.citizens[i];
        let Some(item) = c.gear.slot(GearSlot::Torso) else { return };
        c.outfit_style = if item.bonuses.cold_resist > 0 { OutfitStyle::Winter }
            else if item.def >= 18.0 { OutfitStyle::ArmorSteel }
            else if item.def >= 12.0 { OutfitStyle::ArmorIron }
            else if item.def >= 7.0 { OutfitStyle::ArmorLeather }
            else if item.def >= 4.0 { OutfitStyle::ArmorCloth }
            else { OutfitStyle::Fine };
    }
}
