use glam::{IVec3, Vec3};

use crate::combat::GearSlotItem;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::interrupt_citizen_task;
use crate::storage::{CarriedItem, ItemQuality};
use crate::work_supplies::{self, Source, TRANSFER_TIME, camp_pickup, carry_animation, face, visit_sources};
use crate::{AnimState, Citizen, CitizenTask, GameWorld, GearSlot, ResourceId, SimEvent};

//地面物品按实体预约，箱柜按物品和品质预约。账本物品在派工时扣留一件，取消时返还。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct GearPickup {
    pub(crate) kind: ResourceId,
    source: Option<Source>,
    pub(super) grade: ItemQuality,
    stand: IVec3,
    pos: Vec3,
}

impl GearPickup {
    //向仓储、制作和交易共享取件预约。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, ItemQuality)> {
        match self.source {
            Some(Source::Container(id, grade)) => Some((id, self.kind, grade)),
            _ => None,
        }
    }

    //释放尚未完成的这一次领取，旧装备仍在身上。
    pub(crate) fn release(self, world: &mut GameWorld, i: usize) {
        let c = &world.citizens[i];
        if let Some(source) = self.source {
            work_supplies::release_source(world, Some((source, self.kind)), c.id);
        } else {
            let owner = c.owner;
            let key = world.resources.get(self.kind).key.clone();
            *world.reserve_entry(owner, &key) += 1;
        }
        world.equipment_dirty = true;
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }

    //柜子可能已经被收起，营旗也可能搬迁。开始取件和穿戴时都要能接触货源。
    fn contact(self, world: &GameWorld, c: &Citizen) -> Option<Vec3> {
        if c.cell_pos() != self.stand { return None; }
        if let Some(source) = self.source {
            return source.contact(world, c.owner, self.stand);
        }
        let (cell, stands) = camp_pickup(world, c.owner)?;
        stands.contains(&self.stand).then_some(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
    }

    //只在取件动作结束时转移一件，取得实物的品质与工匠署名。
    fn take(self, world: &mut GameWorld, i: usize) -> Option<CarriedItem> {
        let c = &world.citizens[i];
        let Some(source) = self.source else { return Some(CarriedItem::new(self.kind, self.grade, 1)) };
        if let Source::Container(id, q) = source
            && !world.reserved_unit_in_box(c, id, self.kind, q) { return None; }
        work_supplies::take_unit_of_quality(world, source, self.kind, c.id, Some(self.grade), 0)
    }
}

//同槽按偏好和提升量选一件，跨槽优先领取指定款式，提升相同时就近领取。
struct Choice {
    priority: i16,
    kind: ResourceId,
    source: Option<Source>,
    grade: ItemQuality,
    gain: f32,
    cell: IVec3,
    distance: i32,
    stands: Vec<IVec3>,
}

impl GameWorld {
    //人物档案直接使用已预约的货位，不在显示时重新遍历全城库存。
    pub fn pending_upgrade(&self, c: &Citizen) -> Option<(ResourceId, Vec3)> {
        let CitizenTask::CollectGear(trip) = c.task else { return None };
        Some((trip.kind, trip.pos))
    }

    //无换装需求时不触发额外的巡逻召回检查。
    pub(crate) fn has_gear_requests(&self) -> bool {
        !self.gear_requests.waiting.is_empty()
    }

    //同轮派工时，指定了现货的居民先于自动换装者挑选。
    pub(crate) fn manual_gear_requested(&self, i: usize) -> bool {
        self.gear_requests.waiting.get(&self.citizens[i].id) == Some(&true)
    }

    //本人在城内空手时领取，不带走借调城镇的物品。
    pub(crate) fn gear_requested(&self, i: usize) -> bool {
        let c = &self.citizens[i];
        self.gear_requests.waiting.contains_key(&c.id) && c.working_for.is_none() && !self.town(c.owner).town_alert
            && c.carrying.is_none() && c.carrying_reserve.is_none() && c.backpack.is_empty()
            && matches!(c.task, CitizenTask::Idle | CitizenTask::PatrolDuty { .. }) && !self.on_expedition(c)
    }

    //按可达的操作格筛选，隔墙的高等级装备不会挡住本区可取的其他装备。
    fn choose_gear(&self, c: &Citizen) -> Option<Choice> {
        let start = c.cell_pos();
        let mut choices: [Option<Choice>; GearSlot::COUNT] = Default::default();
        let mut consider = |u: &super::Upgrade, source, grade, cell: IVec3, stands: &dyn Fn() -> Vec<IVec3>| {
            let Some(gain) = u.gain(self, c, grade) else { return };
            let distance = (cell - start).length_squared();
            let best = &mut choices[u.slot as usize];
            let priority = self.gear_priority(c, u.kind);
            if best.as_ref().is_some_and(|b| (b.priority, b.gain, b.grade, -b.distance) >= (priority, gain, grade, -distance)) { return; }
            let mut stands = stands();
            stands.retain(|&p| self.topology.are_connected(start, p));
            if stands.is_empty() { return; }
            *best = Some(Choice { kind: u.kind, source, grade, priority, gain, cell, distance, stands });
        };
        visit_sources(self, c.owner, false, |id, _| self.resources.get(id).meta.equipment.is_some(), |offer| {
            let Some(u) = self.gear_candidate(c, offer.kind) else { return false };
            consider(u, Some(offer.source), offer.grade, offer.cell, &|| offer.stands(self));
            false
        });
        for u in &self.job_work(c).gear {
            if self.reserve_count(c.owner, &self.resources.get(u.kind).key) > 0
                && let Some((cell, stands)) = camp_pickup(self, c.owner) {
                consider(u, None, ItemQuality::Normal, cell, &|| stands.clone());
            }
        }
        //不为即将被双手武器或连帽服挤掉的配件多跑一趟。
        for (main, other) in [(GearSlot::MainHand, GearSlot::LeftArm), (GearSlot::Torso, GearSlot::Helmet)] {
            if let Some(primary) = &choices[main as usize] {
                let eq = self.resources.get(primary.kind).meta.equipment.as_ref().unwrap();
                if eq.blocks_offhand || eq.blocks_helmet { choices[other as usize] = None; }
            }
        }
        choices.into_iter().flatten().max_by(|a, b| {
            let manual = |item: &Choice| c.gear.selected.contains(&Some(item.kind));
            manual(a).cmp(&manual(b)).then_with(|| a.gain.total_cmp(&b.gain))
                .then_with(|| b.distance.cmp(&a.distance))
        })
    }

    //先找到路线再预约，整次领取只消耗一个寻路名额。
    pub(crate) fn dispatch_upgrade(&mut self, i: usize, budget: &mut usize) -> bool {
        let c = &self.citizens[i];
        if *budget == 0 || self.gear_requests.waiting.remove(&c.id).is_none() { return false; }
        let Some(choice) = self.choose_gear(c) else {
            self.gear_requests.blocked_at = Some(self.terrain.nav_revision);
            return false;
        };
        *budget -= 1;
        let start = c.cell_pos();
        let Some(path) = find_path_to_any(&self.terrain, start, &choice.stands) else {
            self.gear_requests.blocked_at = Some(self.terrain.nav_revision);
            return false;
        };
        match choice.source {
            Some(Source::Ground(id)) => {
                let Some(item) = self.dropped_items.iter_mut().find(|d| d.id == id && d.reserved_by.is_none())
                    else { return false };
                item.reserved_by = Some(c.id);
            }
            Some(Source::Container(..)) => {}
            None => {
                let key = self.resources.get(choice.kind).key.clone();
                *self.reserve_entry(c.owner, &key) -= 1;
            }
        }
        self.release_patrol(i, false);
        let c = &mut self.citizens[i];
        c.held_tool = None;
        c.task = CitizenTask::CollectGear(GearPickup {
            kind: choice.kind, source: choice.source, grade: choice.grade,
            stand: path.last().copied().unwrap_or(start),
            pos: choice.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
        });
        c.path = path.into_iter().skip_while(|p| *p == start).collect();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //到达后面向实物做取件动作，只有动作结束且资格仍满足时才交换装备。
    pub(crate) fn collect_gear(&mut self, i: usize, trip: GearPickup) {
        let c = &self.citizens[i];
        let picking = matches!(c.anim_state, AnimState::CarryPickup | AnimState::CarryPickupMid | AnimState::CarryPickupHigh);
        if picking && c.anim_time < TRANSFER_TIME { return; }
        let Some((target, slot)) = trip.contact(self, c).zip(self.upgrade_for(c, trip.kind, trip.grade).map(|u| u.slot)) else {
            interrupt_citizen_task(self, i, false);
            return;
        };
        if !picking {
            let anim = carry_animation(target.y.floor() as i32 - trip.stand.y, true);
            let c = &mut self.citizens[i];
            face(c, target);
            c.set_anim(anim, true);
            return;
        }
        let Some(item) = trip.take(self, i) else {
            interrupt_citizen_task(self, i, false);
            return;
        };
        let def = self.resources.get(trip.kind);
        let has_effect = def.meta.equipment.as_ref().is_some_and(|eq| eq.equip_effect.is_some());
        let mut gear = GearSlotItem::from_resource(def, item.quality, item.maker);
        gear.component_id = item.component_id;
        let c = &mut self.citizens[i];
        let offhand = if gear.blocks_offhand { c.gear.slots[GearSlot::LeftArm as usize].take() } else { None };
        let helmet = if gear.blocks_helmet { c.gear.slots[GearSlot::Helmet as usize].take() } else { None };
        //立盾背负时占用箭袋位置，手动指定箭袋也会把未锁定的盾退还。
        let back = if slot == GearSlot::Pavise
            && c.gear.slot(GearSlot::Accessory).is_some_and(|a| self.resources.get(a.resource).meta.equipment.as_ref().unwrap().attachments.quiver) {
            c.gear.slots[GearSlot::Accessory as usize].take()
        } else if slot == GearSlot::Accessory && def.meta.equipment.as_ref().unwrap().attachments.quiver {
            c.gear.slots[GearSlot::Pavise as usize].take()
        } else { None };
        let old = c.gear.equip_slot(slot, gear);
        c.step_gear_recovery(&self.resources, 0.0);
        let (owner, citizen_id, pos) = (c.owner, c.id, c.pos);
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
        c.idle_timer = 0.0;
        if slot == GearSlot::Torso { self.refresh_gear_outfit(i); }
        for old in [old, offhand, helmet, back].into_iter().flatten() { self.return_gear(i, old); }
        self.workshop_item_used(owner, trip.kind);
        self.equipment_dirty = true;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        self.events.push(SimEvent::ItemPickedUp { pos });
        //即使装备没有穿戴特效，也要向订阅换装的模组报告。
        if has_effect || !self.resources.native.hooks(sh_assets::native::Point::GearEquipped).is_empty() {
            self.events.push(SimEvent::GearEquipped { owner, citizen_id, pos, kind: trip.kind });
        }
    }
}
