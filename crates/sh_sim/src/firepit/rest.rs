use sh_assets::i18n::ExpectText as _;
use std::collections::HashSet;

use glam::{IVec3, Vec3};

use super::Pit;
use crate::embark::CitizenGender;
use crate::scheduler::interrupt_citizen_task;
use crate::work_supplies::face;
use crate::{AnimState, GameWorld};

//同一个落脚格只能由一位居民使用，行走途中也保留位置。
#[derive(Clone, Copy)]
pub(crate) struct Seat {
    owner: u8,
    pit: u32,
    pub(crate) cell: IVec3,
}

//围坐点与火塘同层，隔墙、悬空和梯子上的点不参与选择。
fn available(world: &GameWorld, pit: Pit, cell: IVec3) -> bool {
    cell.y == pit.pos.y.floor() as i32
        && world.terrain.is_walkable(cell.x, cell.y, cell.z)
        && !world.terrain.is_ladder(cell.x, cell.y, cell.z)
        && world.terrain.has_line_of_sight(pit.pos + Vec3::Y, cell.as_vec3() + Vec3::new(0.5, 1.0, 0.5))
}

//有空闲居民时统一计算这一轮可用的位置。
pub(crate) fn seats(world: &GameWorld, occupied: &HashSet<IVec3>) -> Vec<Seat> {
    let mut free = Vec::new();
    let offsets = &world.resources.vanilla.as_ref().expect_text("sim.firepit.encirclement_requires_definition_fire_pond").firepit.seats;
    for pit in world.firepits().filter(|p| p.state.is_lit()) {
        for &[dx, dz] in offsets {
            let cell = pit.pos.floor().as_ivec3() + IVec3::new(dx, 0, dz);
            if !occupied.contains(&cell) && available(world, pit, cell) {
                free.push(Seat { owner: pit.owner, pit: pit.id, cell });
            }
        }
    }
    free
}

//只去本城可达的火塘。多个火塘共用一格时同时移除该位置。
pub(crate) fn choose(world: &GameWorld, i: usize, seats: &mut Vec<Seat>) -> Option<(u32, IVec3)> {
    let c = &world.citizens[i];
    if c.golem.is_some() || c.conversation.is_some() || !c.backpack.is_empty() || c.carrying.is_some()
        || c.carrying_reserve.is_some() || world.town(c.owner).town_alert
    {
        return None;
    }
    choose_for(world, c.owner, c.cell_pos(), seats)
}

//居民和本城暂住的来客共用围坐点。
pub(crate) fn choose_for(world: &GameWorld, owner: u8, start: IVec3, seats: &mut Vec<Seat>) -> Option<(u32, IVec3)> {
    let &best = seats.iter().filter(|s| s.owner == owner && world.topology.are_connected(start, s.cell))
        .min_by_key(|s| (s.cell - start).length_squared())?;
    seats.retain(|s| s.cell != best.cell);
    Some((best.pit, best.cell))
}

//熄火、搬迁或座位被封堵时结束围坐。
pub(crate) fn fire_at(world: &GameWorld, owner: u8, id: u32, seat: IVec3) -> Option<Vec3> {
    world.firepits().find(|p| p.id == id && p.owner == owner && p.state.is_lit()
        && available(world, *p, seat)).map(|p| p.pos)
}

//每次动作到响应帧再参与派工，没有工作时继续围炉。
pub(crate) fn rest_by_fire(world: &mut GameWorld, i: usize, id: u32, seat: IVec3) -> bool {
    let c = &world.citizens[i];
    let rules = &world.resources.vanilla.as_ref().expect_text("sim.firepit.encirclement_requires_definition_fire_pond").firepit;
    let gender = usize::from(c.gender == CitizenGender::Female);
    let duration = match c.anim_state {
        AnimState::Idle => rules.breathing,
        AnimState::WarmHands => rules.warming,
        AnimState::SitDown => rules.sitting_down[gender],
        AnimState::SitGround => rules.sitting[gender],
        _ => 0.0,
    };
    if c.anim_time < duration { return false; }
    let [breathing, warming, sitting] = rules.weights;
    let Some(pos) = fire_at(world, c.owner, id, seat).filter(|_| c.cell_pos() == seat) else {
        interrupt_citizen_task(world, i, false);
        return true;
    };
    let finished = duration > 0.0;
    let action = if matches!(c.anim_state, AnimState::SitDown | AnimState::SitGround) {
        AnimState::SitGround
    } else {
        let roll = world.next_rand_u32() % (breathing + warming + sitting);
        if roll < breathing { AnimState::Idle }
        else if roll < breathing + warming { AnimState::WarmHands }
        else { AnimState::SitDown }
    };
    let c = &mut world.citizens[i];
    face(c, pos);
    c.set_anim(action, true);
    finished
}
