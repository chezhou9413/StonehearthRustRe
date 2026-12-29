use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use sh_sim::{AnimState, Citizen, CitizenTask, CraftOrder, GameWorld, HeldTool, HostileUnit, JobId};
use sh_sim::nav::FastIdMap;

mod flight;
mod ghosts;
mod patrol;
mod riding;
pub(crate) use riding::rider_root;
mod remote;
pub(crate) use flight::{FlightPose, StuckFlight};

//将低落的两档和愉快的两档分别映射到同一套动作和脚步声。
pub(crate) fn citizen_mood(world: &GameWorld, c: &Citizen) -> Option<usize> {
    use sh_sim::{CitizenRace, MoodBand};
    if matches!(c.race, CitizenRace::Construct | CitizenRace::Goblin) { return None; }
    match c.mood_band(&world.resources) {
        MoodBand::Cheerful | MoodBand::Ecstatic => Some(0),
        MoodBand::Depressed | MoodBand::Gloomy => Some(1),
        MoodBand::Content => None,
    }
}

//床椅零度朝负 Z，模型和乘坐者正面朝正 Z。只在绘制时转换，保留蓝图角度和挂点。
pub(crate) fn mounted_yaw(yaw: f32) -> f32 {
    yaw + std::f32::consts::PI
}

//渲染仅保留两次模拟采样之间所需的数值，不复制居民任务或寻路队列。
#[derive(Clone, Copy)]
pub struct Pose {
    pub pos: Vec3,
    pub yaw: f32,
    pub anim_state: AnimState,
    pub anim_time: f32,
    pub prev_anim_state: AnimState,
    pub prev_anim_time: f32,
    pub anim_blend: f32,
    pub(crate) mood: Option<u8>,
    pub(crate) posture: Option<usize>,
    pub(crate) fighting: bool,
    pub(crate) swimming: bool,
}

impl Pose {
    //自定义射击剪辑只参与开火及持械待机，混合时也要检查上一动作。
    pub(crate) fn uses_weapon_clip(state: AnimState) -> bool {
        matches!(state, AnimState::BowShot | AnimState::CombatIdle | AnimState::ArcherIdle)
    }

    //居民的身体、手持工具和搬运物共用同一组动作时间。
    pub fn citizen(c: &Citizen) -> Self {
        //防御准备时已转向来袭者，剪辑起手前维持戒备姿势。
        let waiting = c.anim_state.is_defense() && c.anim_time < 0.0;
        let prev_waiting = c.prev_anim_state.is_defense() && c.prev_anim_time < 0.0;
        let mounted = matches!(c.anim_state, AnimState::SleepFlat | AnimState::SitChair | AnimState::EatChair)
            || matches!(c.task, CitizenTask::Sleep { bed_id: Some(_), approach: Some(_), .. });
        Self {
            pos: c.pos, yaw: if mounted { mounted_yaw(c.yaw) } else { c.yaw },
            anim_state: if waiting { c.combat_idle_anim() } else { c.anim_state },
            anim_time: if waiting { 0.0 } else { c.anim_time },
            prev_anim_state: if prev_waiting { c.combat_idle_anim() } else { c.prev_anim_state },
            prev_anim_time: if prev_waiting { 0.0 } else { c.prev_anim_time },
            anim_blend: c.anim_blend,
            mood: None, posture: None, fighting: false, swimming: false,
        }
    }

    //只在要采样模型时查一次心情和水面，位置插值无需查询地形。
    pub(crate) fn styled(mut self, world: &GameWorld, c: &Citizen) -> Self {
        self.mood = citizen_mood(world, c).map(|index| index as u8);
        self.posture = c.condition_appearance(&world.resources);
        self.fighting = matches!(c.task, CitizenTask::Fight { .. });
        if matches!(self.anim_state, AnimState::Idle | AnimState::CarryIdle) {
            let p = c.cell_pos();
            self.swimming = world.terrain.is_deep_water_swim(p.x, p.y, p.z);
        }
        self
    }

    //旅人和居民共用床椅朝向。
    pub fn traveler(t: &sh_sim::Traveler) -> Self {
        let mounted = t.stage == sh_sim::traveler::VisitStage::Sleeping || t.anim_state == AnimState::SitChair;
        Self {
            pos: t.pos,
            yaw: if mounted { mounted_yaw(t.yaw) } else { t.yaw },
            anim_state: t.anim_state,
            anim_time: t.anim_time,
            prev_anim_state: t.anim_state,
            prev_anim_time: t.anim_time,
            anim_blend: 1.0,
            mood: None, posture: None, fighting: false, swimming: false,
        }
    }

    //动物和怪物的移动只需一个动作时钟。
    pub fn moving(pos: [f32; 3], yaw: f32, time: f32, moving: bool) -> Self {
        let state = if moving { AnimState::Walk } else { AnimState::Idle };
        Self { pos: Vec3::from_array(pos), yaw, anim_state: state, anim_time: time,
            prev_anim_state: state, prev_anim_time: time, anim_blend: 1.0,
            mood: None, posture: None, fighting: false, swimming: false }
    }

    //战斗宠物出手时切到吐息或挥击动作，其他野生动物沿用待机与移动。
    pub fn critter(w: &sh_sim::WildCritter) -> Self {
        let mut pose = Self::moving(w.pos, w.yaw, w.anim_time, w.moving);
        if let Some(anim) = w.pet_combat().and_then(|p| p.attack_anim) {
            pose.anim_state = anim.state;
            pose.anim_time = (anim.duration - anim.remaining).max(0.0);
        }
        pose
    }

    //行走的访客和庆典嘉宾都有独立的朝向与动作时钟。
    pub fn guest(guest: &sh_sim::campaigns_visitors::VisitorPose<'_>) -> Self {
        Self::moving(guest.position, guest.yaw.expect_text("client.motion.moving_guests_need_direction"), guest.time, guest.moving)
    }

    //避险沿用移动时钟，攻击从起手开始计时。
    pub fn hostile(m: &HostileUnit) -> Self {
        let mut pose = Self::moving(m.pos, m.yaw, m.anim_time, m.moving);
        if let Some(state) = m.panic {
            pose.anim_state = if state.destination.is_some() { AnimState::Panic } else { AnimState::Cower };
        } else if m.attack_anim_timer > 0.0 {
            let (state, atk_window) = m.melee_pose.unwrap_or_else(|| (AnimState::MeleeSwing, m.kind.attack_anim_duration()));
            if state.is_defense() && m.attack_anim_timer > atk_window { return pose; }
            pose.anim_state = state;
            pose.anim_time = (atk_window - m.attack_anim_timer).max(0.0);
        }
        pose
    }

    //狗头人的弓借用人形普通射击，武器指定的出箭帧更早。拉弓与收势分别映射，模型和声音共用剪辑时间。
    pub(crate) fn align_bow(mut self, m: &HostileUnit, world: &GameWorld) -> Self {
        if self.anim_state != AnimState::BowShot { return self; }
        let data = world.resources.vanilla.as_ref().expect_text("client.motion.shooting_actions_require_career_chart");
        let weapon = m.ranged(data).expect_text("client.motion.shooting_requires_remote_lead");
        let shot = weapon.action(m.id, m.swing_count);
        let release = data.constants.archery.normal.release[0];
        let end = shot.clip.end;
        self.anim_time = if self.anim_time <= shot.release {
            self.anim_time * release / shot.release
        } else {
            release + (self.anim_time - shot.release) * (end - release) / (end - shot.release)
        };
        self
    }
}

//工匠站定并开始操作后，声音与画面才切换到制作状态。
pub(crate) fn craft_action<'a>(
    world: &'a GameWorld, c: &Citizen, previous_slot: Option<usize>,
) -> Option<(JobId, usize, &'a CraftOrder)> {
    let CitizenTask::CraftWork { job, order_id, elapsed, .. } = c.task else { return None };
    if elapsed <= 0.0 || !c.path.is_empty() || c.is_incapacitated() || !matches!(
        c.anim_state, AnimState::Work | AnimState::Wrench | AnimState::Fiddle | AnimState::Saw
            | AnimState::Chisel | AnimState::HerbalistGrind | AnimState::GeomancerWork
    ) {
        return None;
    }
    let queue = &world.workshops[job.index()].orders;
    let slot = previous_slot.filter(|&s| queue.get(s).is_some_and(|o| o.id == order_id))
        .or_else(|| queue.iter().position(|o| o.id == order_id))?;
    let order = &queue[slot];
    (order.owner == c.owner && order.assigned_to == Some(c.id)).then_some((job, slot, order))
}

//普通工作锤的手部动画为双倍速，台面和声轨按实际操作时间推进。
pub(crate) fn craft_age(c: &Citizen, anim_time: f32) -> f32 {
    if c.held_tool == Some(HeldTool::Hammer) { anim_time * 0.5 } else { anim_time }
}

//工作台的模型、光源与粒子共用工匠、本批订单及插值后的动作时间。
#[derive(Clone, Copy)]
pub(crate) struct BenchMotion {
    pub batch: (u32, u32, u32),
    pub age: f32,
}

//单机固定步和联机快照共用前一帧的轻量姿态缓存。
#[derive(Default)]
pub struct RenderMotion {
    pub(crate) damage: std::collections::VecDeque<(f32, Vec3, f32, bool, u8)>,
    ghosts: Vec<Option<ghosts::Ghost>>,
    patrols: Vec<Option<patrol::Patrol>>,
    previous: FastIdMap<Pose>,
    remote: remote::Playback,
    previous_flights: FastIdMap<Vec3>,
    //己方机关和技能打出的弹矢不受迷雾限制，飞行全程都要画出来。
    own_flights: FastIdMap<()>,
    launch_points: FastIdMap<(Vec3, f32)>,
    flight_turns: FastIdMap<Vec<(Vec3, f32)>>,
    endings: Vec<flight::Ending>,
    impacts: Vec<(f32, sh_sim::CombatEffect)>,
    pub(crate) flights: Vec<FlightPose>,
    //穿透弹矢抛出后扎在地面的模型，按落点与末段方向保留几秒。
    pub(crate) stuck: std::collections::VecDeque<StuckFlight>,
    pub(crate) burning_hostiles: Vec<(u32, Vec3, f32)>,
    pub(crate) burning_wildlife: Vec<(u32, Vec3, f32)>,
    citizens: FastIdMap<usize>,
    hostiles: FastIdMap<usize>,
    benches: FastIdMap<BenchMotion>,
    crafts: FastIdMap<((u32, u32), Option<usize>)>,
    previous_time: Option<f32>,
    last_effect_time: Option<f32>,
    pub fraction: f32,
}

impl RenderMotion {
    //居民位置与在岗工匠共用一次遍历，治疗光环不必为每条轨道重新查找目标。
    pub(crate) fn sync_actors(&mut self, world: &GameWorld) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::sync_actors"));
        self.citizens.clear();
        self.benches.clear();
        self.crafts.clear();
        for (index, c) in world.citizens.iter().enumerate() {
            self.citizens.insert(c.id, index);
            let Some((job, _, order)) = craft_action(world, c, None) else { continue };
            if world.walk_response(c).is_some() { continue; }
            let recipe = world.workshop_recipe(c.owner, job, &order.recipe_id).map(|r| r.source_id);
            self.crafts.insert(c.id, ((order.id, order.completed), recipe.map(|r| r.0 as usize)));
            let Some(bench) = order.bench_id.filter(|_| order.on_bench()) else { continue };
            let age = craft_age(c, self.sample(c.id, Pose::citizen(c)).anim_time);
            self.benches.insert(bench, BenchMotion { batch: (c.id, order.id, order.completed), age });
        }
    }

    //同一帧内挂点和模型按相同的插值比例跟随角色。
    pub(crate) fn citizen_position(&self, citizens: &[Citizen], id: u32) -> Option<Vec3> {
        let citizen = &citizens[*self.citizens.get(&id)?];
        Some(self.sample(id, Pose::citizen(citizen)).pos)
    }

    //目标在快照中换位或被移除时，治疗挂点仍按原编号寻找存活的队员。
    pub(crate) fn hostile_position(&self, hostiles: &[HostileUnit], id: u32) -> Option<Vec3> {
        let unit = &hostiles[*self.hostiles.get(&id)?];
        Some(self.sample(id, Pose::hostile(unit)).pos)
    }

    //工匠离开或中断制作时，台面立即回到待机轨。
    pub(crate) fn bench(&self, id: u32) -> Option<BenchMotion> {
        self.benches.get(&id).copied()
    }

    //没有固定设备的手工作业也要按工匠和批次区分。
    pub(crate) fn craft_batch(&self, id: u32) -> Option<(u32, u32)> {
        self.crafts.get(&id).map(|v| v.0)
    }

    //音画轨道使用同一个配方目录编号。
    pub(crate) fn craft_recipe(&self, id: u32) -> Option<usize> {
        self.crafts.get(&id)?.1
    }

    //单机和客机都只缓存画面需要的姿态，实体增删按唯一编号匹配。
    fn poses(world: &GameWorld, prev: &mut FastIdMap<Pose>, flights: &mut FastIdMap<Vec3>) {
        prev.clear();
        prev.extend(world.citizens.iter().map(|c| (c.id, Pose::citizen(c))));
        prev.extend(world.travelers.iter().map(|t| (t.id, Pose::traveler(t))));
        prev.extend(world.visiting_guests().map(|(id, g)| (id, Pose::guest(&g))));
        prev.extend(world.hostiles.iter().map(|m| (m.id, Pose::hostile(m))));
        prev.extend(world.wild_critters.iter().map(|a| (a.id, Pose::critter(a))));
        prev.extend(world.livestock.iter().map(|a| (a.id, Pose::moving(a.pos, a.yaw, a.anim_time, a.moving))));
        flights.clear();
        flights.extend(world.projectiles.iter().map(|p| (p.id, Vec3::from_array(p.pos))));
    }

    //在推进下一模拟步前采样。
    pub fn capture(&mut self, world: &GameWorld) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::capture"));
        self.previous_time = Some(world.sim_time);
        Self::poses(world, &mut self.previous, &mut self.previous_flights);
        //出手恰好落在步末时，下一帧可能连走多步。保留尚未显示的起点供拖尾接续。
        if let Some(time) = self.last_effect_time {
            self.launch_points.retain(|_, (_, at)| *at >= time);
        }
    }

    //火光、场景着色与角色使用同一条显示时间线。
    pub fn display_time(&self, now: f32) -> f32 {
        let now = self.remote.end_time().unwrap_or(now);
        self.previous_time.map_or(now, |old| old + (now - old) * self.fraction)
    }

    //粒子寿命按实际显示的模拟时间推进，暂停或网络停顿会同步定格。
    pub fn effect_delta(&mut self, now: f32) -> f32 {
        let time = self.display_time(now);
        self.last_effect_time.replace(time).map_or(0.0, |last| (time - last).max(0.0))
    }

    //紧急解困直接跳到终点，短距离也不做行走插值。
    pub fn snap(&mut self, id: u32) {
        self.previous.remove(&id);
        self.remote.snap(id);
    }

    //沿最短角度转身，动作重启时从零开始，传送直接使用新位置。
    pub fn sample(&self, id: u32, now: Pose) -> Pose {
        if let Some(pose) = self.remote.sample(id, &self.previous, self.previous_time, self.fraction) { return pose; }
        self.interpolate(id, now, self.fraction)
    }

    //被飞行物击败的单位只插值到接触时刻，画面播放命中后不再绘制。
    pub(crate) fn sample_before_impact(&self, id: u32, mut now: Pose, at: f32, display_time: f32) -> Option<Pose> {
        if display_time >= at { return None; }
        let begin = self.previous_time?;
        if at <= begin { return None; }
        let fraction = ((display_time - begin) / (at - begin)).clamp(0.0, 1.0);
        if let Some(old) = self.previous.get(&id)
            && old.anim_state == now.anim_state && old.anim_time == now.anim_time
        {
            now.anim_time += at - begin;
        }
        Some(self.interpolate(id, now, fraction))
    }

    //角色与短暂停留的离场姿态沿用相同的转身和动作过渡。
    fn interpolate(&self, id: u32, now: Pose, t: f32) -> Pose {
        let Some(old) = self.previous.get(&id) else { return now; };
        Self::blend(old, now, t, false)
    }

    //从已经显示的动作和朝向过渡到新的权威姿态。
    fn blend(old: &Pose, mut now: Pose, t: f32, catching_up: bool) -> Pose {
        //交接动作已把伤员放到挂点，不能再从救援者脚边插值一次。
        if old.anim_state == AnimState::Carried && matches!(now.anim_state, AnimState::Sleep | AnimState::SleepFlat) {
            now.anim_blend = 1.0;
            return now;
        }
        let max_distance_sq = if catching_up { 256.0 } else { 64.0 };
        if old.pos.distance_squared(now.pos) > max_distance_sq { return now; }
        now.pos = old.pos.lerp(now.pos, t);
        now.yaw = sh_sim::walk::lerp_yaw(old.yaw, now.yaw, t);
        //同一动作重新起手时，上一段的末帧才是过渡起点，不能沿用更早的混合进度。
        let restarted = now.anim_time < old.anim_time && now.prev_anim_state == old.anim_state && now.anim_blend < 1.0;
        let same = old.anim_state == now.anim_state && !restarted;
        let time = if same && old.anim_time <= now.anim_time && (catching_up || now.anim_time - old.anim_time < 1.0) {
            old.anim_time
        } else if now.anim_time < 0.3 { 0.0 } else { now.anim_time };
        now.anim_time = time + (now.anim_time - time) * t;
        let prev_time = if same { old.prev_anim_time } else { old.anim_time };
        now.prev_anim_time = prev_time + (now.prev_anim_time - prev_time) * t;
        let blend = if same { old.anim_blend } else { 0.0 };
        now.anim_blend = blend + (now.anim_blend - blend) * t;
        now
    }
}
