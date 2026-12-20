use crate::entity::{AnimState, CitizenTask};
use crate::scheduler::{adjacent_preferred_cells, collect_adjacent_cells_for_node, interrupt_citizen_task};
use crate::world::GameWorld;

//按五十至七十分钟的间隔累积需求，只在夜间空闲时挑选可达的雕像。
pub(super) fn consider(world: &mut GameWorld, i: usize, hour: f32, hours: f32) {
    let c = &mut world.citizens[i];
    let lights = c.trait_effects.watch_lights;
    if !lights && !c.has_trait_uri("stonehearth:traits:cultist") { return; }
    let night = hour < 6.0 || hour >= if lights { 21.0 } else { 20.0 };
    if !night && matches!(c.task, CitizenTask::Pray { .. }) {
        interrupt_citizen_task(world, i, false);
        return;
    }
    c.prayer_timer -= hours;
    if c.prayer_timer > 0.0 { return; }
    c.prayer_need = (c.prayer_need + 1).min(72);
    world.citizens[i].prayer_timer = (50.0 + 20.0 * world.next_rand_f32()) / 60.0;
    let c = &world.citizens[i];
    if !night || !lights && c.prayer_need < 72 || !super::social::available(world, c)
        || c.conversation.is_some() || !c.path.is_empty() || !c.backpack.is_empty()
    {
        return;
    }
    if lights { return watch_lights(world, i); }
    let start = c.cell_pos();
    //森林中的雕像是可开采的天然石像，祈祷点须在整个碰撞盒之外。
    let statues = world.nearby_harvest_nodes(c.pos, 100.0).filter(|n| {
        (n.cell - start).abs().max_element() <= 100
            && n.kind.landscape(&world.resources, world.biome).is_some_and(|s| s.uri == "stonehearth:rabbit:statue")
    }).map(|n| (n.id, n.cell, collect_adjacent_cells_for_node(&world.terrain, n)));
    let targets: Vec<_> = world.furniture.iter().filter(|f| {
        f.built && f.uri == "stonehearth:rabbit:statue" && (f.cell - start).abs().max_element() <= 100
    }).map(|f| (f.id, f.cell, adjacent_preferred_cells(&world.terrain, f.cell))).chain(statues).filter_map(|(id, cell, goals)| {
        world.topology.any_connected(start, &goals).then_some((id, cell, goals))
    }).collect();
    if targets.is_empty() { return; }
    let (statue, cell, goals) = &targets[world.next_rand_u32() as usize % targets.len()];
    let Some(mut path) = crate::pathfinder::find_path_to_any(&world.terrain, start, goals) else { return };
    let distance = 5 + (world.next_rand_u32() % 3) as i32;
    while path.last().is_some_and(|p| (*p - *cell).length_squared() < distance * distance) {
        path.pop();
    }
    let action = if world.next_rand_u32() % 2 == 0 { AnimState::Reservation } else { AnimState::ClericHeal };
    let c = &mut world.citizens[i];
    c.path = path.into();
    c.task = CitizenTask::Pray { statue: *statue, action, played: 0 };
    c.held_tool = None;
}

//追逐萤火虫时只选择本城实际显示且可到达的光群。
fn watch_lights(world: &mut GameWorld, i: usize) {
    let c = &world.citizens[i];
    let owner = c.owner;
    let start = c.cell_pos();
    if !world.resources.vanilla.as_ref().unwrap().kingdoms.iter()
        .any(|k| k.night_effect.is_some() && (k.biome == world.biome || world.kingdom_id(owner) == Some(k.id.as_str()))) { return; }
    let count = world.immigration_capacity(owner).0 as usize;
    let first = world.next_rand_u32() as usize;
    for n in 0..count {
        let index = (first + n) % count;
        let Some(pos) = world.night_swarm(owner, index) else { continue };
        let cell = pos.floor().as_ivec3();
        if (start - cell).length_squared() > 10000 { continue; }
        let goals = adjacent_preferred_cells(&world.terrain, cell);
        if !world.topology.any_connected(start, &goals) { continue; }
        let Some(mut path) = crate::pathfinder::find_path_to_any(&world.terrain, start, &goals) else { continue };
        let distance = 1 + (world.next_rand_u32() % 3) as i32;
        while path.last().is_some_and(|p| (*p - cell).length_squared() < distance * distance) { path.pop(); }
        let actions = [AnimState::ApplaudUp, AnimState::DanceHandsUp, AnimState::DanceShuffle, AnimState::DanceMonkey,
            AnimState::TalkDelighted, AnimState::Proud, AnimState::WatchUp, AnimState::Wave];
        let action = actions[world.next_rand_u32() as usize % actions.len()];
        let c = &mut world.citizens[i];
        c.path = path.into();
        c.task = CitizenTask::Pray { statue: index as u32, action, played: 0 };
        c.held_tool = None;
        break;
    }
}

//移走雕像和中断动作都保留需求，正常结束才重置。
pub(crate) fn perform(world: &mut GameWorld, i: usize, statue: u32, action: AnimState, played: u8) {
    let c = &world.citizens[i];
    let target = if c.trait_effects.watch_lights { world.night_swarm(c.owner, statue as usize) }
        else { world.harvest_node(statue).map(|n| n.pos)
            .or_else(|| world.furniture.iter().find(|f| f.id == statue && f.built).map(|f| f.pos)) };
    let Some(pos) = target else {
        interrupt_citizen_task(world, i, false);
        return;
    };
    let c = &world.citizens[i];
    let d = pos - c.pos;
    if d.length_squared() > 81.0 || world.town(c.owner).town_alert {
        interrupt_citizen_task(world, i, false);
        return;
    }
    let c = &mut world.citizens[i];
    c.yaw = d.x.atan2(d.z);
    let frames = match action {
        AnimState::ClericHeal if c.gender == crate::embark::CitizenGender::Female => 141.0,
        AnimState::ClericHeal => 211.0,
        _ => 151.0,
    };
    if played > 0 && c.anim_state == action && c.anim_time < frames / 30.0 { return; }
    if played >= 2 {
        c.prayer_need = 0;
        c.task = CitizenTask::Idle;
        c.set_anim(AnimState::Idle, true);
    } else {
        c.set_anim(action, true);
        c.task = CitizenTask::Pray { statue, action, played: played + 1 };
    }
}
