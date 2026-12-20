use glam::Vec3;
use sh_sim::{
    AnimState, Citizen, CitizenTask, CritterKind, GameWorld, ResourceId, Traveler, WildCritter,
    buffs::BuffKind,
    campaigns_visitors::DragonGuard,
    nav::{FastIdMap, SpatialLayer},
    traveler::VisitStage,
};

use crate::{audio::AudioEngine, motion::{Pose, RenderMotion}};

//单帧显示时间超过该跨度后放弃跨帧直线扫掠，避免长停顿误扫无关门框。
const MAX_CONTINUOUS_DT: f32 = 3.0;
//放宽插值抖动与上下台阶偏移，同时拦截传送跨越。
const TELEPORT_MARGIN: f32 = 1.75;
//单帧最大允许扫掠距离，防止异常位移撑满空间桶。
const MAX_SWEEP_DIST: f32 = 24.0;
//插值前瞻的距离平方上限，与渲染姿态插值阈值一致。
const MAX_INTERP_DIST_SQ: f32 = 64.0;
//关门半径滞回，避免角色停在门前边界或联机坐标量化时反复开关门。
const CLOSE_HYSTERESIS: f32 = 0.35;
//快速穿门后的最短保持开门时长，避免开合动画和音效立即互相打断。
const PASS_HOLD_SECS: f32 = 0.5;
//读档或首帧已有角色站在门前时，使门扇直接落在完全打开姿态。
const INITIAL_OPEN_ELAPSED: f32 = 10.0;

//角色在本帧的连续位移段及当前插值终点。无法连续跟踪时起终点相同。
#[derive(Clone, Copy)]
struct ActorSpan {
    prev: Vec3,
    cur: Vec3,
    next: Vec3,
}

//缓存上一帧可触发门的角色位置，并记录解困传送前状态。
#[derive(Clone, Copy)]
struct PrevActor {
    pos: Vec3,
    teleporting: bool,
}

//记录门前短暂保持开门截止时间与动作起点，时间均以画面模拟时间为准。
pub(super) struct Door {
    index: Option<usize>,
    kind: ResourceId,
    radius: f32,
    allow_larger: bool,
    allow_critters: bool,
    yaw: f32,
    pos: Vec3,
    hold_until: f32,
    manual: bool,
    traffic: bool,
    pub action: Option<(bool, f32)>,
}

type DoorStamp = (usize, u64, [u32; sh_sim::MAX_TOWNS]);

//对同一帧的可通行友方角色只采样一次，按位移段覆盖的空间桶筛选门前候选。
#[derive(Default)]
pub(crate) struct Doors {
    stamp: Option<DoorStamp>,
    world_seed: Option<u32>,
    last_time: Option<f32>,
    last_tick: Option<u64>,
    pub(super) visible_gates: Vec<(u32, Vec3)>,
    pub(super) by_id: FastIdMap<Door>,
    grid: SpatialLayer,
    actors: Vec<ActorSpan>,
    nearby: Vec<usize>,
    prev_actors: FastIdMap<PrevActor>,
    next_actors: FastIdMap<PrevActor>,
}

//居民与受雇者需处于清醒且可自主行动状态，排除倒地、被搬运、缠绕、雷击麻痹与睡眠。
fn can_citizen_open(world: &GameWorld, c: &Citizen) -> bool {
    if c.is_incapacitated()
        || c.hp <= 0.0
        || c.recuperating_on_ground
        || world.campaigns.titan.snared(c.id)
        || c.buffs.has(BuffKind::Lightning)
        || matches!(c.task, CitizenTask::Sleep { .. })
    {
        return false;
    }
    !matches!(
        c.anim_state,
        AnimState::Incapacitated
            | AnimState::KnockoutFall
            | AnimState::Carried
            | AnimState::SleepFlat
            | AnimState::Sleep
            | AnimState::GoToSleep
            | AnimState::LieDown
    )
}

//友方旅人正常穿门，仅排除在床铺入睡状态。
fn can_traveler_open(t: &Traveler) -> bool {
    t.stage != VisitStage::Sleeping
        && !matches!(t.anim_state, AnimState::Sleep | AnimState::GoToSleep | AnimState::LieDown)
}

//仅允许城镇宠物与友方来访猫开门，排除未孵化蛋、休眠宠物以及野生或敌对动物。
fn can_critter_open(w: &WildCritter, world: &GameWorld) -> bool {
    if w.is_egg(&world.resources) || w.pet.is_some_and(|p| p.animation() == Some("sleep")) {
        return false;
    }
    w.pet_of.is_some()
        || w.pet.is_some()
        || matches!(
            w.kind,
            CritterKind::Jacko | CritterKind::Koda | CritterKind::CopperWhelp | CritterKind::ShopPet(..)
        )
}

//计算点到三维线段的最近距离平方，用于捕获高速穿门并区分楼层高度。
#[inline]
fn segment_point_distance_sq(a: Vec3, b: Vec3, p: Vec3) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_squared();
    if len_sq <= 1e-8 {
        return p.distance_squared(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance_squared(a + ab * t)
}

//原地旋转家具门时同步门扇锚点并中止旧动作和旧声音。
fn refresh_fixture_pose(world: &GameWorld, audio: &AudioEngine, id: u32, door: &mut Door) {
    let Some(i) = door.index else { return };
    let f = &world.furniture[i];
    if f.yaw.to_bits() == door.yaw.to_bits() {
        return;
    }
    door.yaw = f.yaw;
    door.pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
    door.hold_until = 0.0;
    door.manual = false;
    door.traffic = false;
    if door.action.take().is_some() {
        audio.stop_door(id);
    }
}

impl Doors {
    //漫步碰撞和开关提示共用正在绘制的门扇状态。
    pub fn open(&self, id: u32) -> bool {
        self.by_id.get(&id).is_some_and(|d| d.action.is_some_and(|(open, _)| open))
    }

    //居民通过、牧场常开或玩家正处在门框内时不能关门。
    pub fn in_use(&self, id: u32) -> bool {
        self.by_id.get(&id).is_some_and(|d| d.traffic)
    }

    //跟随居民穿过自动打开的门时，最后一名居民离开也不能夹住玩家。
    pub fn hold_open(&mut self, id: u32) {
        if let Some(door) = self.by_id.get_mut(&id) {
            door.manual = true;
        }
    }

    //手动开门只影响本地门扇，保留门锁、牧场通行和居民导航规则。
    pub fn toggle(&mut self, id: u32, world: &GameWorld, audio: &AudioEngine) {
        let open = !self.open(id);
        let Some(door) = self.by_id.get_mut(&id) else { return };
        if door.traffic || door.index.is_some_and(|i| world.furniture[i].locked) { return; }
        door.manual = open;
        let now = self.last_time.unwrap_or(world.sim_time);
        //暂停时没有动画时钟，直接显示动作末帧。
        door.action = Some((open, if world.paused { now - INITIAL_OPEN_ELAPSED } else { now }));
        audio.door_action(id, door.kind, open, door.pos);
    }

    //退出后还给自动开门逻辑，暂停时也要撤回玩家独自打开的门。
    pub fn release_manual(&mut self, paused: bool, audio: &AudioEngine) {
        for (&id, door) in &mut self.by_id {
            if std::mem::take(&mut door.manual) && paused && !door.traffic {
                door.action = None;
                audio.stop_door(id);
            }
        }
    }

    //读档或时间回退时丢弃旧场景的门和通行轨迹。
    fn reset_timeline(&mut self) {
        self.stamp = None;
        self.world_seed = None;
        self.last_time = None;
        self.last_tick = None;
        self.by_id.clear();
        self.prev_actors.clear();
        self.next_actors.clear();
    }

    //剧情门不在家具数组内。相同位置与朝向的同一扇门在数组重排后保留动作。
    fn sync(&mut self, world: &GameWorld, audio: &AudioEngine) {
        let mut gates = [0; sh_sim::MAX_TOWNS];
        for g in world.visits().filter_map(|v| v.dragon_gate()) { gates[g.owner as usize] = g.gate_id; }
        let stamp = (
            world.furniture.len(),
            world.spatial.layout.furniture,
            gates,
        );
        if self.stamp == Some(stamp) { return; }
        if self.stamp.is_none() { audio.stop_all_doors(); }
        self.stamp = Some(stamp);
        let mut old = std::mem::take(&mut self.by_id);
        let mut register = |id, index: Option<usize>, uri: &str, pos, yaw: f32| {
            let Some(kind) = world.resources.find(uri) else { return };
            let Some(spec) = world.resources.get(kind).meta.furniture.as_ref().and_then(|s| s.door.as_ref()) else { return };
            let pos = if index.is_some() { world.resources.fixture_position(uri, pos, yaw) } else { pos };
            let mut door = match old.remove(&id) {
                Some(d) if d.kind == kind && d.pos == pos && d.yaw.to_bits() == yaw.to_bits() => d,
                previous => {
                    if previous.is_some() { audio.stop_door(id); }
                    Door { index, kind, radius: spec.radius, yaw, pos, hold_until: 0.0, action: None,
                        manual: false, traffic: false,
                        allow_larger: spec.allow_larger, allow_critters: spec.allow_critters }
                }
            };
            door.index = index;
            self.by_id.insert(id, door);
        };
        for (i, f) in world.furniture.iter().enumerate() {
            register(f.id, Some(i), &f.uri, f.pos, f.yaw);
        }
        for g in world.visits().filter_map(|v| v.dragon_gate()) {
            register(g.gate_id, None, DragonGuard::GATE_URI, g.gate.into(), 0.0);
        }
        for &id in old.keys() { audio.stop_door(id); }
    }

    //登记角色上一帧到当前帧的位移段与插值前瞻段，传送或长停顿只保留安全范围。
    fn push_span(
        &mut self,
        prev: Option<Vec3>,
        cur: Vec3,
        next: Vec3,
        max_speed: f32,
        dt: f32,
        allow_prev: bool,
    ) {
        let max_step = (max_speed * dt + TELEPORT_MARGIN).min(MAX_SWEEP_DIST);
        let start = if allow_prev {
            prev.filter(|p| p.distance_squared(cur) <= max_step * max_step).unwrap_or(cur)
        } else {
            cur
        };
        let end = if cur.distance_squared(next) <= MAX_INTERP_DIST_SQ { next } else { cur };
        let lo = start.min(cur).min(end);
        let hi = start.max(cur).max(end);
        self.grid.insert_span(self.actors.len(), lo, hi);
        self.actors.push(ActorSpan { prev: start, cur, next: end });
    }

    //筛选可自主通行的友方与访客并更新各扇门开关状态。落锁时阻止开门。
    pub fn update(&mut self, world: &GameWorld, motion: &RenderMotion, audio: &AudioEngine) {
        let now = motion.display_time(world.sim_time);
        let discontinuous = !now.is_finite()
            || self.world_seed.is_some_and(|s| s != world.world_seed)
            || self.last_tick.is_some_and(|t| world.tick_count < t)
            || self.last_time.is_some_and(|t| now < t - 1e-4);
        if discontinuous {
            self.reset_timeline();
        }
        self.sync(world, audio);
        if self.by_id.is_empty() {
            self.world_seed = None;
            self.last_time = None;
            self.last_tick = None;
            self.prev_actors.clear();
            return;
        }
        if !now.is_finite() {
            return;
        }
        let has_baseline = self.last_time.is_some();
        let dt = self.last_time.map_or(0.0, |prev| (now - prev).max(0.0));
        let new_tick = self.last_tick != Some(world.tick_count);
        //暂停或画面与模拟均未推进时冻结位置缓存，但仍同步拆迁、旋转和落锁状态。
        if has_baseline && (world.paused || (dt <= 1e-6 && !new_tick)) {
            for (&id, door) in &mut self.by_id {
                refresh_fixture_pose(world, audio, id, door);
                let Some(i) = door.index else { continue };
                let f = &world.furniture[i];
                if !f.built || f.locked {
                    door.manual = false;
                    door.traffic = false;
                }
                if !f.built {
                    if door.action.take().is_some() {
                        audio.stop_door(id);
                    }
                    door.hold_until = 0.0;
                } else if f.locked {
                    door.hold_until = 0.0;
                    if world.paused {
                        if door.action.take().is_some() {
                            audio.stop_door(id);
                        }
                    } else if door.action.is_some_and(|(open, _)| open) {
                        door.action = Some((false, now));
                        audio.door_action(id, door.kind, false, door.pos);
                    }
                }
            }
            return;
        }

        let allow_prev = dt <= MAX_CONTINUOUS_DT;
        let size_x = world.terrain.size_x();
        let size_z = world.terrain.size_z();
        self.actors.clear();
        self.next_actors.clear();
        self.grid.reset(size_x, size_z);

        let speed_mult = world.campaigns.move_speed_mult();
        for c in world.citizens.iter().filter(|c| can_citizen_open(world, c)) {
            let raw_pos = c.pos;
            let pos = motion.sample(c.id, Pose::citizen(c)).pos;
            let teleporting = matches!(c.task, CitizenTask::Teleport { .. });
            let prev = self.prev_actors.get(&c.id).filter(|p| !p.teleporting && !teleporting);
            let next = if teleporting { pos } else { raw_pos };
            let max_speed = (c.effective_move_speed(world) * speed_mult * 2.0).min(18.0);
            self.push_span(prev.map(|p| p.pos), pos, next, max_speed, dt, allow_prev);
            self.next_actors.insert(c.id, PrevActor { pos, teleporting });
        }
        for t in world.travelers.iter().filter(|t| can_traveler_open(t)) {
            let raw_pos = t.pos;
            let pos = motion.sample(t.id, Pose::traveler(t)).pos;
            let prev = self.prev_actors.get(&t.id).map(|p| p.pos);
            self.push_span(prev, pos, raw_pos, 4.0, dt, allow_prev);
            self.next_actors.insert(t.id, PrevActor { pos, teleporting: false });
        }
        let critters = self.actors.len();
        for a in world.wild_critters.iter().filter(|a| can_critter_open(a, world)) {
            let raw_pos = Vec3::from_array(a.pos);
            let pos = motion.sample(a.id, Pose::moving(a.pos, a.yaw, a.anim_time, a.moving)).pos;
            let prev = self.prev_actors.get(&a.id).map(|p| p.pos);
            let guardian = a.kind == CritterKind::Jacko && world.visits().any(|v| v.guarding_cat() == Some(a.id));
            let max_speed = if guardian { 7.5 } else { 3.5 };
            self.push_span(prev, pos, raw_pos, max_speed, dt, allow_prev);
            self.next_actors.insert(a.id, PrevActor { pos, teleporting: false });
        }
        let livestock = self.actors.len();
        for a in world.livestock.iter().filter(|a| !a.is_egg(&world.resources) && a.hp > 0) {
            let raw_pos = Vec3::from_array(a.pos);
            let pos = motion.sample(a.id, Pose::moving(a.pos, a.yaw, a.anim_time, a.moving)).pos;
            let prev = self.prev_actors.get(&a.id).map(|p| p.pos);
            self.push_span(prev, pos, raw_pos, 5.5, dt, allow_prev);
            self.next_actors.insert(a.id, PrevActor { pos, teleporting: false });
        }
        let guests = self.actors.len();
        for (id, guest) in world.visiting_guests() {
            let pos = motion.sample(id, Pose::guest(&guest)).pos;
            let prev = self.prev_actors.get(&id).map(|p| p.pos);
            self.push_span(prev, pos, Vec3::from_array(guest.position), 5.5, dt, allow_prev);
            self.next_actors.insert(id, PrevActor { pos, teleporting: false });
        }

        std::mem::swap(&mut self.prev_actors, &mut self.next_actors);
        self.world_seed = Some(world.world_seed);
        self.last_time = Some(now);
        self.last_tick = Some(world.tick_count);

        for (&id, door) in &mut self.by_id {
            refresh_fixture_pose(world, audio, id, door);
            let fixture = door.index.map(|i| &world.furniture[i]);
            if fixture.is_some_and(|f| !f.built || f.locked) {
                door.manual = false;
                door.traffic = false;
            }
            if fixture.is_some_and(|f| !f.built) {
                if door.action.take().is_some() {
                    audio.stop_door(id);
                }
                door.hold_until = 0.0;
                continue;
            }
            let locked = fixture.is_some_and(|f| f.locked);
            let was_open = door.action.is_some_and(|(open, _)| open);
            let open_r2 = door.radius * door.radius;
            let close_r = door.radius + CLOSE_HYSTERESIS;
            let close_r2 = close_r * close_r;
            let query_r = if was_open { close_r } else { door.radius };
            self.grid.query_radius(door.pos, query_r, &mut self.nearby);
            let gate = fixture.and_then(|f| f.gate_closed);
            let mut in_open = gate == Some(false);
            let mut in_close = in_open;
            let mut swept = false;
            let mut approaching = false;
            for &i in &self.nearby {
                if (!door.allow_larger && (i < critters || i >= guests))
                    || (!door.allow_critters && (critters..livestock).contains(&i))
                    || (gate == Some(true) && (livestock..guests).contains(&i)) { continue; }
                let span = self.actors[i];
                let cur_d2 = span.cur.distance_squared(door.pos);
                if cur_d2 <= open_r2 {
                    in_open = true;
                    in_close = true;
                    break;
                }
                if was_open && cur_d2 <= close_r2 {
                    in_close = true;
                }
                if span.prev != span.cur && segment_point_distance_sq(span.prev, span.cur, door.pos) <= open_r2 {
                    swept = true;
                }
                if span.next != span.cur && segment_point_distance_sq(span.cur, span.next, door.pos) <= open_r2 {
                    approaching = true;
                }
            }
            if !has_baseline {
                //首帧或读档后仅同步门前现状，不触发成批开门音效。
                door.hold_until = 0.0;
                door.traffic = in_open && !locked;
                door.action = (in_open && !locked).then_some((true, now - INITIAL_OPEN_ELAPSED));
                continue;
            }
            if locked {
                door.hold_until = 0.0;
                if was_open {
                    door.action = Some((false, now));
                    audio.door_action(id, door.kind, false, door.pos);
                }
                continue;
            }
            if swept || approaching {
                door.hold_until = door.hold_until.max(now + PASS_HOLD_SECS);
            }
            door.traffic = if was_open {
                in_close || swept || approaching || now < door.hold_until
            } else {
                in_open || swept || approaching
            };
            let active = door.traffic || door.manual;
            if active == was_open {
                continue;
            }
            door.hold_until = if active { door.hold_until.max(now + PASS_HOLD_SECS) } else { 0.0 };
            door.action = Some((active, now));
            audio.door_action(id, door.kind, active, door.pos);
        }
    }
}
