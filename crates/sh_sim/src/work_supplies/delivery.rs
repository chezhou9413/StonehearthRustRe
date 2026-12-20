use sh_assets::i18n as lang;
mod storage;

use super::handling::{TRANSFER_TIME, carry_animation, face};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::hauling::{decode_container_idx, destination_stands, is_container_slot,
    reaches_destination, release_dest_lock, reserved_destination, within_haul_reach};
use crate::nav::FailureCooldowns;
use super::placement;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::{adjacent_preferred_cells, interrupt_citizen_task, place_owned_resource};
use crate::{AnimState, CitizenTask, GameWorld, SimEvent};
use glam::{IVec3, Vec3};

//收完一批成品后逐件寻找仓位。每放下一件，就从当前位置为下一件选择去处。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CraftDelivery {
    Search(f32),
    Storage(usize),
    Ground(IVec3),
}

impl CraftDelivery {
    //空闲搜索时物品仍在背包里。
    pub(crate) fn searching(self) -> bool {
        matches!(self, Self::Search(_))
    }

    //居民面板区分寻找仓位、送往仓库和就地放置。
    pub(crate) fn status(self) -> &'static str {
        match self {
            Self::Search(_) => lang::tr("sim.work_supplies.find_warehouse_receive_finished_products"),
            Self::Storage(_) => lang::tr("sim.work_supplies.send_finished_product_warehouse"),
            Self::Ground(_) => lang::tr("sim.work_supplies.put_down_finished_product_open"),
        }
    }

    //中途取消与交货结束共用搬运预约的释放规则。
    pub(crate) fn release(self, world: &mut GameWorld, who: u32) {
        if let Self::Storage(slot) = self {
            release_dest_lock(&mut world.stockpile_slots, &mut world.furniture, slot, who);
        }
    }

    //临时离开时只放下已经拿在手上的首件，包内的其余成品留待复工后交付。
    pub(crate) fn interrupt(self, world: &mut GameWorld, i: usize) {
        self.release(world, world.citizens[i].id);
        let c = &mut world.citizens[i];
        if !self.searching() && !c.craft_pack.is_empty() {
            let (cell, owner) = (c.cell_pos(), c.owner);
            let item = c.craft_pack.remove(0);
            crate::scheduler::drop_carried_for(world, cell, item, Some(owner));
        }
    }

    //只释放当前货位，成品仍在背包内，下一次派送从工匠的实际位置开始。
    pub(crate) fn reroute(self, world: &mut GameWorld, i: usize) {
        let who = world.citizens[i].id;
        self.release(world, who);
        world.citizens[i].path.clear();
        seek_next(world, i);
    }

    //每次只给背包首件预约货位，后续成品等取出时再核对各自的过滤条件。
    pub(crate) fn recheck(self, world: &mut GameWorld, i: usize) {
        let Self::Storage(slot) = self else { return; };
        let c = &world.citizens[i];
        if c.craft_pack.first().is_none_or(|item| {
            reserved_destination(world, slot, c.id, c.owner, item.resource_id()).is_none()
        }) {
            self.reroute(world, i);
        }
    }

    //先复核目标，再播放动作，落手时重新核对过滤和占用。
    pub(crate) fn advance(self, world: &mut GameWorld, i: usize, dt: f32, budget: &mut usize) {
        let c = &world.citizens[i];
        let Some(&item) = c.craft_pack.first() else {
            interrupt_citizen_task(world, i, false);
            return;
        };
        let kind = item.resource_id();
        let (who, owner, stand) = (c.id, c.owner, c.cell_pos());
        let putting_down = matches!(
            c.anim_state,
            AnimState::CarryPutdown | AnimState::CarryPutdownMid | AnimState::CarryPutdownHigh
        );
        let cell = match self {
            Self::Search(wait) => return search(world, i, wait, dt, budget),
            Self::Storage(slot) => reserved_destination(world, slot, who, owner, kind),
            Self::Ground(p) if !within_haul_reach(stand, p) => None,
            Self::Ground(p) if putting_down => placement::ground_free(world, i, p).then_some(p),
            //抵达前预约的是行走终点，动作开始后才锁定实际落点。
            Self::Ground(_) => ground_drop_cell(world, i),
        };
        let Some(target) = cell.filter(|p| match self {
            Self::Storage(slot) => reaches_destination(world, slot, stand, *p),
            _ => within_haul_reach(stand, *p),
        }) else {
            self.reroute(world, i);
            return;
        };
        let anim = carry_animation(target.y - stand.y, false);
        if c.anim_state != anim {
            let c = &mut world.citizens[i];
            if matches!(self, Self::Ground(_)) {
                c.task = CitizenTask::CraftDelivery(Self::Ground(target));
            }
            if matches!(self, Self::Ground(_)) && target == stand {
                let turn = std::f32::consts::FRAC_PI_2;
                c.yaw = (c.yaw / turn).round() * turn;
            } else {
                face(c, target.as_vec3() + Vec3::new(0.5, 0.0, 0.5));
            }
            c.set_anim(anim, true);
            return;
        }
        if c.anim_time < TRANSFER_TIME { return; }
        self.release(world, who);
        let pos = if let Self::Storage(slot) = self && is_container_slot(slot) {
            let f = &mut world.furniture[decode_container_idx(slot)];
            let pos = f.pos;
            if !f.storage.as_mut().unwrap().push_unit(item) {
                seek_next(world, i);
                return;
            }
            world.cabinet_delivery(decode_container_idx(slot), kind);
            pos
        } else {
            if world.dropped_items.iter().any(|d| d.cell == target) {
                seek_next(world, i);
                return;
            }
            let slot = if let Self::Storage(slot) = self { Some(slot) } else { None };
            let idx = place_owned_resource(world, kind, target, slot, Some(owner));
            let d = &mut world.dropped_items[idx];
            d.quality = item.quality;
            d.maker = item.maker;
            d.component_id = item.component_id.or(d.component_id);
            d.food = item.food;
            d.build_voxels = item.build_voxels;
            d.pos
        };
        world.citizens[i].craft_pack.remove(0);
        world.events.push(SimEvent::ItemDelivered { pos, kind, animated: true });
        world.ledger.mark_dirty();
        world.equipment_dirty = true;
        seek_next(world, i);
    }
}

//优先沿朝向与脚下寻找空地，受阻时检查其余正交邻格。
fn ground_drop_cell(world: &GameWorld, i: usize) -> Option<IVec3> {
    placement::drop_target(world, i).or_else(|| {
        adjacent_preferred_cells(&world.terrain, world.citizens[i].cell_pos())
            .into_iter()
            .find(|&p| placement::ground_free(world, i, p))
    })
}

//每次成功交接或目标失效后，重新检查背包内容。
fn seek_next(world: &mut GameWorld, i: usize) {
    let c = &mut world.citizens[i];
    c.set_anim(AnimState::Idle, true);
    if c.craft_pack.is_empty() {
        c.task = CitizenTask::Idle;
        c.idle_timer = 0.08;
    } else {
        c.task = CitizenTask::CraftDelivery(CraftDelivery::Search(0.0));
    }
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//同一件成品只预约一个货位。按游戏分钟分段复查仓位，超时后才尝试落地。
fn search(world: &mut GameWorld, i: usize, wait: f32, dt: f32, budget: &mut usize) {
    let c = &world.citizens[i];
    let start = c.cell_pos();
    let step = SIM_SECONDS_PER_HOUR / 60.0;
    let delay = step * world.resources.workshop_rules().settings.delivery_wait_minutes;
    let next = wait + dt;
    let due = wait <= 0.0
        || (next / step).floor() > (wait / step).floor()
        || (wait < delay && next >= delay);
    if !due {
        world.citizens[i].task = CitizenTask::CraftDelivery(CraftDelivery::Search(next));
        return;
    }
    if *budget == 0 { return; }
    *budget -= 1;
    let (dest, path, selected) = if let Some((selected, slot, target)) = storage::choose(world, i) {
        let goals = destination_stands(world, slot, target);
        let Some(path) = find_path_to_any(&world.terrain, start, &goals) else {
            //连通区更新前可能仍选中刚封住的货位。暂时跳过该位置，下一轮再找其他仓位。
            world.cooldowns.mark_failed(FailureCooldowns::pack_cell(10, target), world.tick_count);
            world.citizens[i].task = CitizenTask::CraftDelivery(CraftDelivery::Search(next));
            return;
        };
        (CraftDelivery::Storage(slot), path, selected)
    } else if next < delay {
        world.citizens[i].task = CitizenTask::CraftDelivery(CraftDelivery::Search(next));
        return;
    } else {
        let Some((target, path)) = placement::ground_route(world, i) else {
            world.citizens[i].task = CitizenTask::CraftDelivery(CraftDelivery::Search(next));
            return;
        };
        (CraftDelivery::Ground(target), path, 0)
    };
    if let CraftDelivery::Storage(slot) = dest {
        if is_container_slot(slot) {
            let storage = world.furniture[decode_container_idx(slot)].storage.as_mut().unwrap();
            storage.reserved_slots += 1;
        } else {
            world.stockpile_slots[slot].reserved_by = Some(world.citizens[i].id);
        }
    }
    let c = &mut world.citizens[i];
    //找到路并拿到仓位后再前移成品，保留其余货物的顺序和每件物品的属性。
    if selected > 0 { c.craft_pack[..=selected].rotate_right(1); }
    c.path = path.into();
    c.path_fail_streak = 0;
    c.idle_rounds = 0;
    c.task = CitizenTask::CraftDelivery(dest);
    c.set_anim(AnimState::CarryIdle, true);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}
