use super::*;
use crate::protocol::{AnimalUpdate, Animation, CitizenState, HostilePose, HostileUpdate};
use sh_sim::{AnimState, Citizen, CitizenTask, HeldTool};

//按连接保留上次可见的居民，重新进入镜头时重发当前动作和装备。
pub(super) struct LastCitizen {
    seen: u32,
    animation: Animation,
    state: CitizenState,
}

//位置或动作发生变化后持续发送，直到客机确认收到该画面或更新的画面。
pub(super) struct LastPose<T> {
    id: u32,
    pose: T,
    time: f32,
    changed_at: Option<u32>,
}

impl LastPose<HostilePose> {
    //入房或换队时记住当前敌人的显示状态。
    pub(super) fn hostile(h: &sh_sim::HostileUnit) -> Self {
        Self { id: h.id, pose: HostilePose::capture(h), time: h.anim_time, changed_at: None }
    }
}

impl<T: PartialEq + Clone> LastPose<T> {
    //原地循环的时钟按模拟步推进。动作重启或时钟漂移时连同姿态一起校正。
    fn changed(&mut self, pose: &T, time: f32, elapsed: f32, tick: u32, seen: u32) -> bool {
        self.time += elapsed;
        if &self.pose != pose || (self.time - time).abs() > 0.016 {
            self.pose.clone_from(pose);
            self.time = time;
            self.changed_at = Some(tick);
        } else if self.changed_at.is_some_and(|sent| tick.wrapping_sub(sent) >= tick.wrapping_sub(seen)) {
            self.changed_at = None;
        }
        self.changed_at.is_some()
    }
}

impl HostNetworkServer {
    //画面放在对应地形和经营数据之后，客机确认时这些增量已经应用。
    pub(super) fn send_frames(&mut self, world: &mut GameWorld, ready: PlayerSet) {
        let mut rtt_ms = vec![0; world.towns.len()];
        for player in &world.players { rtt_ms[player.player_id as usize] = player.rtt_ms; }
        let mut disconnected = Vec::new();
        let tick = self.server_tick;
        let date = crate::protocol::NetDate::capture(world);
        let weather = world.weather_events.view();
        //同一轮需要名册的连接共用压缩结果，按各自的画面顺序入队。
        let hostiles = std::cell::LazyCell::new(|| Broadcast::new(ServerPacket::HostileRoster(world.hostiles.clone())));
        let animals = std::cell::LazyCell::new(|| Broadcast::new(ServerPacket::AnimalRoster(
            world.wild_critters.clone(), world.livestock.clone(),
        )));
        //所有连接共用本次区域索引。本城居民始终同步，其他城镇按镜头粗筛后再计算精确距离。
        let visibility = std::cell::LazyCell::new(|| {
            let mut regions = ironvoxel::stream::RegionIndex::default();
            let mut towns = vec![Vec::new(); world.towns.len()];
            for (i, c) in world.citizens.iter().enumerate() {
                regions.insert(c.pos, i);
                if let Some(town) = towns.get_mut(usize::from(c.owner)) { town.push(i); }
            }
            (regions, towns)
        });
        for (&pid, peer) in &mut self.peers {
            if !ready.contains(pid) { continue; }
            let town = if std::mem::take(&mut peer.pending.towns) { peer.pending.mail.changes(world, pid) } else { None };
            //暂停期间仍上报镜头和漫步，保留周期校正及操作产生的变化。
            let idle = world.paused && peer.pending.paused && peer.events.is_empty() && town.is_none()
                && !peer.inputs.after_map && tick % 10 != 0;
            peer.pending.paused = world.paused;
            let packet = if idle {
                ServerPacket::Idle { tick, walkers: world.walkers.clone(), rtt_ms: rtt_ms.clone() }
            } else {
                let elapsed = world.tick_count.saturating_sub(peer.pending.pose_tick) as f32 * sh_sim::calendar::FIXED_TICK_DT;
                peer.pending.pose_tick = world.tick_count;
                let mut updates = TickUpdates { town, events: std::mem::take(&mut peer.events), ..Default::default() };
                if peer.pending.date != date {
                    peer.pending.date = date;
                    updates.date = Some(date);
                }
                if peer.pending.weather != weather {
                    peer.pending.weather = weather;
                    updates.weather = Some(Box::new(weather));
                }
                let mut poses = Vec::with_capacity(peer.pending.citizens.len());
                let mut progress = Vec::new();
                use sh_sim::quests::NetworkData;
                let stride = if world.ace_enabled() {
                    match world.town(pid).preferences.network_data {
                        NetworkData::Unlimited => 1,
                        NetworkData::Limited => 2,
                        NetworkData::VeryLimited => 4,
                    }
                } else { 1 };
                let (regions, towns) = &*visibility;
                let local = towns[usize::from(pid)].iter().copied();
                let nearby = regions.candidates(peer.camera_focus, 160.0 * 160.0)
                    .filter_map(|(_, &i)| (world.citizens[i].owner != pid).then_some(i));
                for i in local.chain(nearby) {
                    let c = &world.citizens[i];
                    if c.owner != pid {
                        let distance = c.pos.distance_squared(peer.camera_focus);
                        if distance > 160.0 * 160.0 { continue; }
                        //交战时双方和弹道每帧同步，避免远处友军停在上次追击的位置。
                        if distance > 48.0 * 48.0 && !tick.wrapping_add(c.id).is_multiple_of(stride)
                            && !matches!(c.task, CitizenTask::Fight { .. }) && !c.is_combat_anim_locked()
                            && let Some(last) = peer.pending.citizens.get_mut(&c.id) {
                            last.seen = tick;
                            continue;
                        }
                    }
                    poses.push(CompactCitizenPose::from_citizen(c));
                    peer.pending.citizen_update(world, c, tick, &mut updates, &mut progress);
                }
                peer.pending.citizens.retain(|_, entry| entry.seen == tick);
                ServerPacket::TickDelta(Box::new(TickDeltaPacket {
                    tick_count: world.tick_count,
                    server_tick: tick, sim_time: world.sim_time,
                    updates,
                    is_camp_placed: world.is_camp_placed,
                    calendar_hour: world.calendar.hour_f32(),
                    paused: world.paused, time_scale: world.time_scale,
                    gold: world.gold, rtt_ms: rtt_ms.clone(), walkers: world.walkers.clone(), poses, progress,
                    hostiles: peer.pending.hostile_update(world, tick, elapsed), projectiles: world.projectiles.clone(),
                    fireballs: world.fireballs.clone(),
                    orbit: world.orbit.clone(),
                    animals: peer.pending.animal_update(world, tick, elapsed),
                    travelers: travelers(world), signal_pings: world.signal_pings.clone(),
                }))
            };
            if let ServerPacket::TickDelta(frame) = &packet {
                if matches!(frame.hostiles, HostileUpdate::Roster) && peer.tx_out.broadcast(&hostiles).is_err()
                    || matches!(frame.animals, AnimalUpdate::Roster) && peer.tx_out.broadcast(&animals).is_err() {
                    disconnected.push(pid);
                    continue;
                }
            }
            if peer.tx_out.send(packet).is_err() { disconnected.push(pid); }
            else { peer.frames.push_back((tick, Instant::now())); }
        }
        for pid in disconnected { self.disconnect_peer(world, pid); }
    }
}

impl sync::Pending {
    //连续动作由客机按模拟步推进，换动作、重新起手或时钟偏差超过一帧时校正。
    fn citizen_update(&mut self, world: &GameWorld, c: &Citizen, tick: u32, updates: &mut TickUpdates,
        progress: &mut Vec<(u32, f32)>) {
        let speed = if world.walk_response(c).is_some() { 0 }
            else if c.anim_state == AnimState::Work && c.held_tool == Some(HeldTool::Hammer)
                && matches!(c.task, CitizenTask::CraftWork { .. }) { 2 }
            else { 1 };
        let animation = Animation { state: c.anim_state as u8, tick: world.tick_count, time: c.anim_time, speed };
        let mut state = CitizenState::from_citizen(c, world.resources.max_guts());
        //比较时忽略只供房主派工的计时，真正切换任务时发送当时的完整记录。
        if let Some(task) = &mut state.activity {
            if let Some(value) = crate::protocol::activity_progress(task) {
                progress.push((c.id, *value));
                *value = 0.0;
            }
            match task {
                CitizenTask::Manual { expires, .. } => *expires = 0,
                CitizenTask::BuildWork { remaining, swing_timer, .. } | CitizenTask::MineWork { remaining, swing_timer, .. } => {
                    *remaining = 0.0;
                    *swing_timer = 0.0;
                }
                CitizenTask::Harvest { swing_timer, .. } | CitizenTask::Fight { swing_timer, .. } => *swing_timer = 0.0,
                CitizenTask::Sleep { remaining, .. } | CitizenTask::PickingUp { remaining, .. }
                | CitizenTask::PuttingDown { remaining, .. } => *remaining = 0.0,
                _ => {}
            }
        }
        if let Some(chat) = &mut state.conversation {
            chat.timer = 0.0;
            chat.remaining = 0.0;
        }
        if let Some((_, remaining)) = &mut state.bubble { *remaining = remaining.min(0.35); }
        if let Some(entry) = self.citizens.get_mut(&c.id) {
            entry.seen = tick;
            let old = entry.animation;
            if old.state != animation.state || old.speed != speed || (old.at(world.tick_count) - c.anim_time).abs() > 0.016 {
                updates.animations.push((c.id, animation));
                entry.animation = animation;
            }
            if state == entry.state { return; }
            entry.state.clone_from(&state);
        } else {
            self.citizens.insert(c.id, LastCitizen { seen: tick, animation, state: state.clone() });
            updates.animations.push((c.id, animation));
        }
        state.activity = c.task.sync_with_pose().then_some(c.task);
        state.conversation = c.conversation;
        state.bubble = c.bubble;
        updates.citizens.push(state);
    }

    //编号顺序变化立即重新对齐，增益和装备每秒校正一次。
    fn hostile_update(&mut self, world: &GameWorld, tick: u32, elapsed: f32) -> HostileUpdate {
        let ids = world.hostiles.iter().map(|h| h.id);
        if self.hostiles.iter().map(|h| h.id).ne(ids)
            || !self.hostiles.is_empty() && (tick % 10 == 4 || tick.wrapping_sub(self.last_hostiles) >= 10) {
            self.hostiles.clear();
            self.hostiles.extend(world.hostiles.iter().map(LastPose::hostile));
            self.last_hostiles = tick;
            HostileUpdate::Roster
        } else {
            HostileUpdate::Motion(self.hostiles.iter_mut().zip(&world.hostiles).enumerate().filter_map(|(i, (old, h))| {
                let pose = HostilePose::capture(h);
                old.changed(&pose, h.anim_time, elapsed, tick, self.acknowledged).then_some((i, pose, h.anim_time))
            }).collect())
        }
    }

    //队列增删或换序立即更换名册，普通移动帧不传身份、计时和行为数据。
    fn animal_update(&mut self, world: &GameWorld, tick: u32, elapsed: f32) -> AnimalUpdate {
        let wild = &world.wild_critters;
        let herd = &world.livestock;
        let animals = wild.iter().map(|a| (a.id, a.pos, a.yaw, a.anim_time, a.moving))
            .chain(herd.iter().map(|a| (a.id, a.pos, a.yaw, a.anim_time, a.moving)));
        let pose = |p: [f32; 3], yaw: f32, moving| {
            let angle = yaw.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            (p.map(|v| (v * 16.0).round() as i16), (angle * 255.0).round() as u8, moving)
        };
        if self.wild_count != wild.len() || self.animals.iter().map(|a| a.id).ne(animals.clone().map(|a| a.0))
            || !self.animals.is_empty() && (tick % 10 == 9 || tick.wrapping_sub(self.last_animals) >= 10) {
            self.animals.clear();
            self.animals.extend(animals.map(|(id, p, yaw, time, moving)| LastPose {
                id, time, pose: pose(p, yaw, moving), changed_at: None,
            }));
            self.wild_count = wild.len();
            self.last_animals = tick;
            return AnimalUpdate::Roster;
        }
        AnimalUpdate::Motion(self.animals.iter_mut().zip(animals).enumerate().filter_map(|(i, (old, (_, p, yaw, time, moving)))| {
            let pose = pose(p, yaw, moving);
            old.changed(&pose, time, elapsed, tick, self.acknowledged).then_some((i, pose, time))
        }).collect())
    }
}

//访客的寻路队列只供房主派工，客机直接使用动作和位置。
pub(super) fn travelers(world: &GameWorld) -> Vec<sh_sim::Traveler> {
    let mut travelers = world.travelers.clone();
    for t in &mut travelers { t.path.clear(); }
    travelers
}
