use glam::{IVec3, Vec3};
use sh_assets::vanilla::construction::CelebrationAction;
use sh_assets::vanilla::MaterialMask;

use super::{AnimState, CitizenTask, ConstructionPhase, GameWorld, SimEvent, collect_exterior_ground_cells};
use crate::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};
use crate::pathfinder::find_path_to_any;

//撤场和庆祝使用原版的实时倒计时，工期则按游戏日历计算。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Unveil {
    gathering: bool,
    celebrate: bool,
    elapsed: f32,
}

impl super::ConstructionSite {
    //工地和选中面板共用撤离状态，受阻或正在接梯时优先显示实际原因。
    pub fn closing_status(&self) -> Option<&'static str> {
        if !self.phase.evacuating() { return None; }
        Some(if self.unveil.is_some_and(|s| s.gathering) { "居民集合中" }
            else if self.ladders.iter().any(|l| !l.built && l.reserved_by.is_some()) { "搭设撤离梯" }
            else if !self.unreachable_cells.is_empty() { "撤离路线受阻" }
            else if self.debris_settling() { "碎块消散中" }
            else if self.phase == ConstructionPhase::Demolishing && self.missing_reason.is_some() { "等待居民下楼" }
            else if self.has_supports() { "撤离与拆架中" }
            else if self.phase == ConstructionPhase::Demolishing { "回收建材中" }
            else { "竣工庆祝中" })
    }
}

//在集合点周围按水平距离选取观赏和走动位置。
fn in_radius(p: IVec3, root: IVec3, [min, max]: [i32; 2]) -> bool {
    let d = p - root;
    let distance = i64::from(d.x).pow(2) + i64::from(d.z).pow(2);
    (i64::from(min).pow(2)..=i64::from(max).pow(2)).contains(&distance)
}

//只邀请工地附近有空的本城居民，不强占战斗、救援和个人需求。
pub(super) fn begin(world: &mut GameWorld, index: usize) {
    let rules = &world.resources.construction_rules().completion;
    let site = &mut world.buildings[index];
    site.prepare_plan(&world.terrain, &world.resources);
    //每份计划都先检查工坊。脚手架搭设属于砌筑，接梯和中途拆架按依赖轮次单独计数。
    let support = site.plan.support_steps(&site.ladders, &site.scaffolds);
    site.plan_steps += 1 + site.plan.rounds + support;
    //施工工序已经结束，楼上的工人仍需沿刚才的通道下楼。
    let retreat = std::mem::take(&mut site.plan).retreat;
    site.plan.retreat = retreat;
    let celebrate = site.plan_steps > rules.min_plan_nodes
        && world.sim_time - site.started_at > rules.min_game_hours * SIM_SECONDS_PER_HOUR;
    site.phase = ConstructionPhase::TeardownScaffolding;
    site.unveil = Some(Unveil { gathering: true, celebrate, elapsed: 0.0 });
    site.missing_reason = None;
    site.unreachable_cells.clear();
    site.check_exits(&world.terrain, &world.citizens, &world.standalone_ladders);
    let (site_id, owner, origin) = (site.id, site.owner, site.origin);
    let margin = IVec3::splat(rules.nearby_margin);
    let min = origin.saturating_sub(margin);
    let max = (origin + site.size).saturating_add(margin);
    let radius = rules.gather_radius;
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    //最后一段墙完工时，其他工人可能仍在赶往支架。
    super::cancel_site_jobs(world, site_id);
    if world.town(owner).town_alert { return; }
    let guests: Vec<_> = world.citizens.iter().enumerate().filter_map(|(i, c)| {
        let p = c.cell_pos();
        (c.owner == owner && c.working_for.is_none() && !c.is_incapacitated() && matches!(c.task, CitizenTask::Idle)
            && c.conversation.is_none() && c.backpack.is_empty()
            && p.cmpge(min).all() && p.cmplt(max).all()).then_some((i, p))
    }).collect();
    if guests.is_empty() { return; }
    let mut goals = collect_exterior_ground_cells(&world.terrain, &world.buildings[index], origin);
    let Some(&root) = goals.iter().find(|&&p| guests.iter().any(|&(_, c)| world.topology.are_connected(c, p))) else { return };
    world.buildings[index].plan.gather_root = Some(root);
    goals.retain(|&p| in_radius(p, root, radius) && world.topology.are_connected(root, p));
    for (i, start) in guests {
        if goals.is_empty() { break; }
        if !world.topology.are_connected(start, root) { continue; }
        let Some(path) = world.site_path(start, &goals) else { continue };
        let goal = path.last().copied().unwrap_or(start);
        goals.retain(|p| *p != goal);
        crate::survival_tasks::drop_held_item_now(world, i);
        let c = &mut world.citizens[i];
        c.held_tool = None;
        c.task = CitizenTask::Celebrate { site_id, round: 0 };
        c.path = path.into();
    }
}

//仍在撤离的人走完当前路径。已经到场的居民可重新接活。
pub(crate) fn dismiss(world: &mut GameWorld, id: u32) {
    for c in &mut world.citizens {
        if matches!(c.task, CitizenTask::Celebrate { site_id, .. } if site_id == id) {
            c.task = if c.path.is_empty() { CitizenTask::Idle } else { CitizenTask::MoveTo };
            c.idle_timer = 0.0;
            if c.path.is_empty() { c.set_anim(AnimState::Idle, true); }
        }
    }
}

//原版揭幕前把结构和临时支架上的散料移至本城落脚点。已有预约的物资保留原取货位置。
fn recover_materials(world: &mut GameWorld, index: usize) {
    let site = &world.buildings[index];
    let owner = site.owner;
    let camp = world.players.iter().find(|p| p.player_id == owner)
        .map(|p| Vec3::from_array(p.camp_center)).unwrap_or(site.origin.as_vec3()).floor().as_ivec3();
    let support: std::collections::HashSet<_> = site.voxels.iter().filter(|v| v.placed).map(|v| v.world_cell)
        .chain(site.scaffolds.iter().filter(|s| s.built && !s.removed).map(|s| s.cell)).collect();
    let loose: Vec<_> = world.dropped_items.iter().enumerate().filter(|(_, d)| {
        d.stored_slot.is_none() && d.reserved_by.is_none() && support.contains(&(d.cell - IVec3::Y))
            && world.drop_owner(d) == owner
            && world.resources.get(d.kind).meta.material_mask.contains_all(MaterialMask(MaterialMask::RESOURCE))
    }).map(|(i, _)| i).collect();
    let cells = crate::scheduler::drop_cells(world, camp, loose.len(), Some(owner));
    if !cells.is_empty() { world.spatial.layout.items += 1; }
    for (idx, cell) in loose.into_iter().zip(cells) {
        let item = &mut world.dropped_items[idx];
        item.cell = cell;
        item.pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        world.stock_ground_item(idx);
    }
    world.ledger.mark_dirty();
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
}

//楼层断路时保留居民位置供定位和接梯。即使此前靠楼梯施工，封墙后也可能需要撤离梯。
pub(super) fn clear_supports(world: &mut GameWorld, index: usize) -> bool {
    let site = &mut world.buildings[index];
    //拆楼时连低处悬空的地板也会消失，住户和过路人都要先离开。
    let demolishing = site.phase == ConstructionPhase::Demolishing;
    if !demolishing { site.check_exits(&world.terrain, &world.citizens, &world.standalone_ladders); }
    let mut above = world.citizens.iter().map(|c| (c.id, c.cell_pos()))
        .filter(|&(_, p)| super::needs_exit(&world.terrain, site, p));
    let mut blocked = Vec::new();
    let mut stranded = None;
    let mut exiting = false;
    if let Some(first) = above.next() {
        let exits = collect_exterior_ground_cells(&world.terrain, site, first.1);
        for (id, feet) in std::iter::once(first).chain(above) {
            if !world.topology.any_connected(feet, &exits) {
                stranded.get_or_insert(id);
                blocked.push(feet);
            }
        }
        exiting = demolishing || site.has_supports();
    } else if demolishing && !site.has_supports() {
        exiting = super::demolition::layer_in_use(site, &world.citizens);
    }
    site.plan.retreat.stranded = stranded;
    let reason = if !blocked.is_empty() { Some("撤离路线受阻，等待接梯") }
        else if exiting && demolishing { Some("等待居民下楼") } else { None };
    if blocked != site.unreachable_cells || site.missing_reason.as_deref() != reason {
        site.unreachable_cells = blocked;
        site.missing_reason = reason.map(str::to_owned);
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }
    if exiting || !site.unreachable_cells.is_empty() || site.ladders.iter().any(|l| l.reserved_by.is_some()) { return false; }
    if !site.has_supports() { return true; }
    //居民还没走上梯子时，已排定的路径和相邻工地预约的工位也可能依赖这条通道。
    let transit = site.temporary_stands();
    if world.citizens.iter().any(|c| c.path.iter().any(|p| transit.contains(p))
        || c.build_stand().is_some_and(|(_, p)| transit.contains(&p))) { return false; }
    let limit = world.resources.construction_rules().completion.supports_per_batch;
    super::teardown::remove(&mut world.terrain, &mut world.events, site, limit);
    let finished = !site.has_supports();
    let first_new = world.next_entity_id;
    super::teardown::settle_drops(world, &transit, first_new);
    world.rev_world_state = world.rev_world_state.wrapping_add(1);
    //拆房在下个批次检查待拆楼层上的通行路线。
    finished && !demolishing
}


//全员抵达或等待超时后揭幕。普通建筑只撤场，达到门槛的大工程再庆祝。
pub(super) fn advance(world: &mut GameWorld, index: usize) {
    let site = &world.buildings[index];
    let id = site.id;
    let mut state = site.unveil.expect("竣工收尾需要对应的集合状态");
    let rules = &world.resources.construction_rules().completion;
    let previous = state.elapsed;
    state.elapsed += FIXED_TICK_DT / world.time_scale.max(FIXED_TICK_DT);
    if state.gathering {
        let walking = world.citizens.iter().any(|c| !c.path.is_empty()
            && matches!(c.task, CitizenTask::Celebrate { site_id, .. } if site_id == id));
        if !walking || state.elapsed >= rules.gather_timeout_seconds {
            state.gathering = false;
            state.elapsed = 0.0;
            if state.celebrate { world.events.push(SimEvent::BuildingCelebration { pos: site.center_world() }); }
            else { dismiss(world, id); }
            recover_materials(world, index);
        }
    } else {
        let interval = rules.support_interval();
        let done = !state.celebrate || state.elapsed >= rules.celebration_seconds;
        let cleared = (previous / interval) as u32 != (state.elapsed / interval) as u32 && clear_supports(world, index);
        if done {
            if state.celebrate { dismiss(world, id); state.celebrate = false; }
            if cleared {
                world.complete_building(index);
                let site = &world.buildings[index];
                world.events.push(SimEvent::BuildingCompleted { pos: site.center_world(), site_id: site.id, owner: site.owner });
                world.rev_world_state = world.rev_world_state.wrapping_add(1);
                world.ledger.mark_dirty();
                return;
            }
        }
    }
    world.buildings[index].unveil = Some(state);
}

//把核心 Mod 里的庆祝动作对应到居民骨骼状态。
fn animation(action: CelebrationAction) -> AnimState {
    match action {
        CelebrationAction::EmoteConfetti => AnimState::Confetti,
        CelebrationAction::EmoteDanceHandsup => AnimState::DanceHandsUp,
        CelebrationAction::EmoteDanceShuffle => AnimState::DanceShuffle,
        CelebrationAction::EmoteDanceThemonkey => AnimState::DanceMonkey,
        CelebrationAction::EmoteLaugh => AnimState::Laugh,
        CelebrationAction::EmoteApplaud => AnimState::Applaud,
        CelebrationAction::EmoteApplaudUpward => AnimState::ApplaudUp,
    }
}

//每轮动作结束后在集合点周围的室外地面选一个能到达的目的地。
fn stroll(world: &mut GameWorld, index: usize, i: usize) {
    let at = world.citizens[i].cell_pos();
    let site = &mut world.buildings[index];
    let mut goals = collect_exterior_ground_cells(&world.terrain, site, site.origin);
    goals.retain(|&p| world.topology.are_connected(at, p));
    //读档后集合点随施工计划重建。
    if site.plan.gather_root.is_none() { site.plan.gather_root = goals.first().copied(); }
    let Some(root) = site.plan.gather_root else { return };
    let radius = world.resources.construction_rules().completion.walk_radius;
    goals.retain(|&p| p != at && in_radius(p, root, radius));
    if goals.is_empty() { return; }
    let goal = goals[world.next_rand_u32() as usize % goals.len()];
    if let Some(path) = find_path_to_any(&world.terrain, at, &[goal]) {
        world.citizens[i].path = path.into();
    }
}

//揭幕前面向建筑，到场后按动作实际时长交替庆祝和走动。
pub(crate) fn participate(world: &mut GameWorld, i: usize, site_id: u32, round: u8, budget: &mut usize) {
    let Some(index) = world.building_index(site_id).filter(|&i| world.buildings[i].phase == ConstructionPhase::TeardownScaffolding) else {
        world.citizens[i].task = CitizenTask::Idle;
        return;
    };
    let site = &world.buildings[index];
    let state = site.unveil.expect("庆祝任务需要对应的揭幕状态");
    let c = &mut world.citizens[i];
    let face = site.center_world() - c.pos;
    c.yaw = face.x.atan2(face.z);
    let wait = if state.celebrate { AnimState::Reservation } else { AnimState::Idle };
    if state.gathering {
        if c.anim_state != wait { c.set_anim(wait, true); }
        return;
    }
    let rules = &world.resources.construction_rules().completion;
    if round > 0 && let Some(&action) = rules.emotes.iter().find(|&&a| animation(a) == c.anim_state) {
        if c.anim_time < rules.durations[action as usize] || *budget == 0 { return; }
        *budget -= 1;
        c.set_anim(wait, true);
        stroll(world, index, i);
        return;
    }
    if round >= rules.rounds {
        if c.anim_state != wait { c.set_anim(wait, true); }
        return;
    }
    c.task = CitizenTask::Celebrate { site_id, round: round + 1 };
    let choice = world.next_rand_u32() as usize;
    let emotes = &world.resources.construction_rules().completion.emotes;
    let action = animation(emotes[choice % emotes.len()]);
    play_emote(world, i, action);
}

//战后庆典使用自己的动作池。
pub(crate) fn celebration_emote(world: &mut GameWorld, i: usize) {
    let choices = [AnimState::Confetti, AnimState::DanceHandsUp, AnimState::DanceShuffle, AnimState::DanceMonkey,
        AnimState::Laugh, AnimState::Applaud, AnimState::ApplaudUp];
    let action = choices[world.next_rand_u32() as usize % choices.len()];
    play_emote(world, i, action);
}

//音效跟随动作状态，撒彩纸还会触发对应的粒子事件。
fn play_emote(world: &mut GameWorld, i: usize, action: AnimState) {
    let c = &mut world.citizens[i];
    c.set_anim(action, true);
    if action == AnimState::Confetti {
        world.events.push(SimEvent::CitizenEmote { pos: c.pos, citizen_id: c.id, action });
    }
}
