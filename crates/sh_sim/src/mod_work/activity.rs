use sh_assets::i18n as lang;
use crate::{AnimState, Citizen, CitizenTask, GameWorld, ResourceId, SimEvent, hauling};
use crate::scheduler::{drop_carried_for, interrupt_citizen_task};
use crate::work_supplies::{self, Source, TRANSFER_TIME, bench_goals, carry_animation, face};
use glam::{IVec3, Vec3};
use sh_assets::native::{Point, WorkAnimation};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Phase {
    Next, Fetch(Source, ResourceId), Pickup, Return, Travel, PutDown, Working,
}

//跨模拟步保留实体编号与交接阶段，路径和手持物仍归居民管理。
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct ModActivity {
    pub station: Option<u32>,
    pub anchor: IVec3,
    pub delivered: u32,
    pub automatic: bool,
    pub step_index: usize,
    pub waypoint: Option<IVec3>,
    phase: Phase,
}

impl ModActivity {
    //没有指定工位的任务在发起地点交接物资。
    pub(super) fn new(station: Option<u32>, anchor: IVec3, automatic: bool) -> Self {
        Self { station, anchor, automatic, step_index: 0, waypoint: None, delivered: 0, phase: Phase::Next }
    }

    //没有声明步骤时使用整项工作的时长和动作。
    pub fn ticks(self, work: &sh_assets::native::WorkDef) -> u32 {
        work.steps.get(self.step_index).and_then(|s| s.ticks).unwrap_or(work.ticks).get()
    }

    //步骤可以复用主工作动作，也可以指定单独动作。
    pub(super) fn animation(self, work: &sh_assets::native::WorkDef) -> WorkAnimation {
        work.steps.get(self.step_index).and_then(|s| s.animation).unwrap_or(work.animation)
    }

    //切换步骤保留工位和交付记录。改变地点时由调度器按寻路预算启动下一段。
    pub(super) fn switch(&mut self, c: &mut Citizen, work: &sh_assets::native::WorkDef, next: usize, point: Option<IVec3>) {
        self.step_index = next;
        c.held_tool = None;
        if point != self.waypoint {
            self.waypoint = point;
            self.phase = Phase::Next;
            c.set_anim(AnimState::Idle, true);
        } else {
            self.begin(c, self.animation(work));
        }
    }

    //已预约、手持和交付的材料都已从可领取库存排除，不能再扣一次。
    pub(super) fn secured(self) -> u32 {
        self.delivered + u32::from(matches!(self.phase, Phase::Fetch(..) | Phase::Pickup | Phase::Return | Phase::PutDown))
    }

    //程序接口使用稳定阶段名，不依赖界面语言。
    pub fn phase(self) -> &'static str {
        match self.phase {
            Phase::Next => "prepare", Phase::Fetch(..) => "fetch", Phase::Pickup => "pickup",
            Phase::Return | Phase::Travel => "travel", Phase::PutDown => "deliver", Phase::Working => "work",
        }
    }

    //人物详情展示实际动作，赶路时不显示已经开工。
    pub(crate) fn label(self, resources: &crate::ResourceCatalog, slot: usize) -> String {
        match self.phase {
            Phase::Next => lang::tr("sim.mod_work.preparatory_work").into(),
            Phase::Fetch(_, item) => lang::trf("sim.mod_work.go_collect", &[format_args!("{}", resources.get(item).display_name)]),
            Phase::Pickup => lang::tr("sim.mod_work.i_m_getting_something").into(),
            Phase::Return | Phase::Travel => lang::tr("sim.mod_work.heading_work").into(),
            Phase::PutDown => lang::tr("sim.mod_work.i_m_putting_raw_materials").into(),
            Phase::Working => lang::resolve_text(&resources.native.hooks(Point::Work)[slot].def.label),
        }
    }

    //仓柜品种与品质都参与预约，领到手后不再占用柜内余量。
    pub(crate) fn box_pickup(self) -> Option<(u32, ResourceId, crate::storage::ItemQuality)> {
        match self.phase {
            Phase::Fetch(Source::Container(id, quality), item) => Some((id, item, quality)),
            _ => None,
        }
    }

    //仅进入工作阶段时重置动作，行走和交接不消耗工时。
    pub(super) fn begin(&mut self, c: &mut Citizen, animation: WorkAnimation) {
        self.phase = Phase::Working;
        if matches!(animation, WorkAnimation::Saw) { c.held_tool = Some(crate::HeldTool::Saw); }
        c.set_anim(match animation {
            WorkAnimation::Fiddle => AnimState::Fiddle,
            WorkAnimation::Work => AnimState::Work,
            WorkAnimation::Saw => AnimState::Saw,
        }, true);
    }

    //道路变化时重新选择货源或返回路径，已经拿到手的实物不会再次领取。
    pub(crate) fn reroute(self, world: &mut GameWorld, i: usize) {
        if let Phase::Fetch(source, item) = self.phase {
            work_supplies::release_source(world, Some((source, item)), world.citizens[i].id);
        }
        let c = &mut world.citizens[i];
        c.path.clear();
        if let CitizenTask::ModWork { activity, .. } = &mut c.task {
            activity.phase = if c.carrying.is_some() { Phase::Return } else { Phase::Next };
        }
        c.set_anim(if c.carrying.is_some() { AnimState::CarryIdle } else { AnimState::Idle }, false);
    }

    //任何中断都归还原货，保留品质、制作者、食物时效与城镇归属。
    pub(crate) fn release(self, world: &mut GameWorld, i: usize, slot: usize) {
        let (id, owner) = (world.citizens[i].id, world.citizens[i].owner);
        if self.automatic && let Some(rule) = &world.resources.mod_schedule.rules[slot] && rule.cooldown_ticks > 0 {
            let until = world.tick_count.saturating_add(u64::from(rule.cooldown_ticks));
            world.mod_state.work_cooldowns.entry(id).or_default().insert(slot, until);
        }
        if let Phase::Fetch(source, item) = self.phase {
            work_supplies::release_source(world, Some((source, item)), id);
        }
        if let Some(bench) = self.station
            && let Some(f) = world.furniture.iter_mut().find(|f| f.id == bench && f.reserved_by == Some(id)) {
            f.reserved_by = None;
            let uri = f.uri.clone();
            world.workshop_installed(owner, &uri);
        }
        if world.citizens[i].carrying.is_some() { crate::survival_tasks::drop_held_item_now(world, i); }
        if let Some(items) = world.mod_state.work_inputs.remove(&id) {
            for item in items { drop_carried_for(world, self.anchor, item, Some(owner)); }
        }
        world.ledger.mark_dirty();
        world.rev_world_state = world.rev_world_state.wrapping_add(1);
    }

    //只在出发、到达和完工时复核站位，普通倒计时不扫描家具和地形。
    fn destination(self, world: &GameWorld, i: usize) -> Option<(Vec<IVec3>, Vec3)> {
        let c = &world.citizens[i];
        if let Some(id) = self.station {
            let f = world.furniture.iter().find(|f| f.id == id && f.cell == self.anchor && f.built
                && f.has_fuel(&world.resources)
                && f.owner == c.owner && f.reserved_by == Some(c.id) && !f.should_restock
                && !world.dismantling_fixture(f) && !world.fixture_relocating(id))?;
            if self.waypoint.is_none() { return Some((bench_goals(world, f, None).0, f.pos)); }
        }
        let cell = self.waypoint.unwrap_or(self.anchor);
        Some((vec![cell], cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)))
    }

    //每一趟最多领取一件，使用建造与生产同一套地面锁和箱柜复核。
    fn take(self, world: &mut GameWorld, i: usize, source: Source, item: ResourceId) -> Option<()> {
        let c = &world.citizens[i];
        let pos = source.contact(world, c.owner, c.cell_pos())?;
        if let Source::Container(id, grade) = source && !world.reserved_unit_in_box(c, id, item, grade) { return None; }
        let cargo = work_supplies::take_unit(world, source, item, c.id)?;
        let c = &mut world.citizens[i];
        hauling::hold(c, cargo);
        face(c, pos);
        c.set_anim(carry_animation(pos.y.floor() as i32 - c.cell_pos().y, true), true);
        world.events.push(SimEvent::ItemPickedUp { pos });
        Some(())
    }

    //模拟侧推进各阶段，步骤计时结束后才派发相应回调。
    pub(crate) fn advance(mut self, world: &mut GameWorld, i: usize, slot: usize, remaining: u32, budget: &mut usize) {
        let c = &world.citizens[i];
        let town = world.town(c.owner);
        if !c.work_orders.job || !town.work_enabled.job || c.working_for.is_some() || town.town_alert || c.promotion_order.is_some() {
            interrupt_citizen_task(world, i, false);
            return;
        }
        if remaining == 0 { return; }
        if self.phase == Phase::Working && remaining > 1 {
            if let CitizenTask::ModWork { remaining, .. } = &mut world.citizens[i].task { *remaining -= 1; }
            return;
        }
        if self.step(world, i, slot, budget).is_none() {
            interrupt_citizen_task(world, i, false);
            return;
        }
        let c = &mut world.citizens[i];
        if let CitizenTask::ModWork { activity, .. } = &mut c.task && *activity != self {
            *activity = self;
            world.rev_world_state = world.rev_world_state.wrapping_add(1);
        }
    }

    //无预算时保留当前阶段。失去目标或无法找到路径时由调用方统一退料。
    fn step(&mut self, world: &mut GameWorld, i: usize, slot: usize, budget: &mut usize) -> Option<()> {
        let c = &world.citizens[i];
        let (owner, id, cell) = (c.owner, c.id, c.cell_pos());
        match self.phase {
            Phase::Next | Phase::Return => {
                if *budget == 0 { return Some(()); }
                *budget -= 1;
                let next = world.resources.mod_work[slot].next_item(self.delivered);
                let path = if self.phase == Phase::Next && let Some(item) = next {
                    let (source, kind, path) = work_supplies::route_to_source(world, i, |k| k == item)?;
                    self.phase = Phase::Fetch(source, kind);
                    path
                } else {
                    let (goals, _) = self.destination(world, i)?;
                    let path = crate::pathfinder::find_path_to_any(&world.terrain, cell, &goals)?;
                    self.phase = Phase::Travel;
                    path
                };
                world.citizens[i].path = path.into();
            }
            Phase::Fetch(source, item) => {
                self.take(world, i, source, item)?;
                self.phase = Phase::Pickup;
            }
            Phase::Pickup => {
                if c.anim_time >= TRANSFER_TIME {
                    world.citizens[i].set_anim(AnimState::CarryIdle, false);
                    self.phase = Phase::Return;
                }
            }
            Phase::Travel | Phase::PutDown | Phase::Working => {
                if self.phase == Phase::PutDown && c.anim_time < TRANSFER_TIME { return Some(()); }
                let (goals, pos) = self.destination(world, i)?;
                if !goals.contains(&cell) { return None; }
                let def = &world.resources.native.hooks(Point::Work)[slot].def;
                let work = def.work.as_ref().unwrap();
                let plan = &world.resources.mod_work[slot];
                let c = &mut world.citizens[i];
                if self.phase == Phase::Working {
                    if (!def.subject.is_empty() && def.subject != c.job.alias(&world.resources)) || c.job_level < work.min_level
                        || self.delivered != plan.units { return None; }
                    if let CitizenTask::ModWork { remaining, .. } = &mut c.task { *remaining = 0; }
                    world.events.push(SimEvent::ModWorkFinished { slot, pos: c.pos, job: c.job, owner,
                        citizen_id: id, level: c.job_level });
                    return Some(());
                }
                face(c, pos);
                if self.phase == Phase::PutDown {
                    let item = c.take_hand_cargo()?;
                    world.mod_state.work_inputs.entry(id).or_default().push(item);
                    self.delivered += 1;
                    world.ledger.mark_dirty();
                    if self.delivered < plan.units {
                        self.phase = Phase::Next;
                        c.set_anim(AnimState::Idle, true);
                        return Some(());
                    }
                } else if self.delivered < plan.units {
                    if c.carrying != plan.next_item(self.delivered) { return None; }
                    self.phase = Phase::PutDown;
                    c.set_anim(if self.station.is_some() { AnimState::PutdownOnTable } else { carry_animation(0, false) }, true);
                    return Some(());
                }
                self.begin(c, self.animation(work));
            }
        }
        Some(())
    }
}
