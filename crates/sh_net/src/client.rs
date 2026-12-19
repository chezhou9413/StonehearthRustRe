use std::collections::VecDeque;
mod connection;
pub use connection::PendingConnection;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;
use glam::{IVec3, Vec3};
use sh_assets::defs::{CropCatalog, ResourceCatalog};
use sh_assets::palette::Season;
use sh_sim::nav::EntityIndex;
use sh_sim::{
    AnimState, Citizen, CitizenGender, ConnectionState, EmbarkConfig,
    GameWorld, KingdomKind, PlayerCommand, PlayerId, VoxelMaterial,
    WeatherKind,
};

use crate::protocol::{
    ClientPacket, NET_PROTOCOL_VERSION, NetCitizenMeta, ServerPacket, TickDeltaPacket,
    WorldSnapshotPacket, read_packet, write_packet,
};



// 客机联机客户端会话（可连接任意房主直开或独立服务端 sh_server）
pub struct RemoteClientSession {
    pub state: ConnectionState,
    pub server_addr: String,
    pub room_name: String,
    pub local_player_id: PlayerId,
    pub rtt_ms: u16,
    pub last_error: Option<String>,
    pub crew_pending: bool,
    pub blueprint_result: Option<Result<u32, String>>,
    pub restock_result: Option<(u32, Result<String, String>)>,
    pub furniture_result: Option<sh_sim::installation::PlacementResult>,
    pub rejected_promotion: Option<(u32, String)>,
    pub rejected_camp: Option<String>,
    pub exported_crew: Option<Result<sh_sim::ReEmbarkCrew, String>>,
    pub recovered_crew: Option<sh_sim::ReEmbarkCrew>,
    tx_out: Sender<ClientPacket>,
    rx_in: Receiver<ServerPacket>,
    citizen_index: EntityIndex,
    pose_age: f32,
    ping_timer: f32,
    ping_sent_at: Option<(u64, Instant)>,
    ping_seq: u64,
    cam_focus_timer: f32,
}

impl RemoteClientSession {
    //主界面确认仍要加入后才发送握手包。
    pub fn connect(
        pending: PendingConnection,
        player_name: String,
        town_name: String,
        kingdom: KingdomKind,
        catalog: crate::SessionCatalog,
    ) -> Result<Self, String> {
        let (server_addr, stream) = pending.finish()?;
        let _ = stream.set_nodelay(true);
        let mut write_stream = stream.try_clone().map_err(|e| e.to_string())?;
        let mut read_stream = stream;

        let (tx_out, rx_out) = mpsc::channel::<ClientPacket>();
        let (tx_in, rx_in) = mpsc::channel::<ServerPacket>();

        let _ = tx_out.send(ClientPacket::Hello {
            protocol_version: NET_PROTOCOL_VERSION,
            catalog: Box::new(catalog),
            player_name,
            town_name,
            kingdom_idx: kingdom as u8,
        });

        let failures = tx_in.clone();
        thread::spawn(move || {
            while let Ok(pkt) = rx_out.recv() {
                if let Err(err) = write_packet(&mut write_stream, &pkt) {
                    let stage = if matches!(pkt, ClientPacket::Hello { .. }) { "入房请求" } else { "联机数据" };
                    let _ = failures.send(ServerPacket::Kicked(format!("发送{stage}失败，{err}")));
                    break;
                }
                if matches!(pkt, ClientPacket::Disconnect) {
                    break;
                }
            }
            let _ = write_stream.shutdown(std::net::Shutdown::Both);
        });

        thread::spawn(move || {
            let mut stage = "等待房主确认入房";
            loop {
                match read_packet::<ServerPacket>(&mut read_stream) {
                    Ok(pkt) => {
                        match &pkt {
                            ServerPacket::Welcome { .. } => stage = "接收初始地图",
                            ServerPacket::WorldSnapshot(_) => stage = "同步世界",
                            _ => {}
                        }
                        //房主发出拒绝原因后会关闭连接，不能再把正常关闭当成第二次错误。
                        let terminal = matches!(pkt, ServerPacket::Kicked(_));
                        if tx_in.send(pkt).is_err() || terminal {
                            break;
                        }
                    }
                    Err(err) => {
                        let reason = if err.kind() == std::io::ErrorKind::UnexpectedEof {
                            format!("{stage}时连接关闭，未收到完整回复。请查看房主联机日志。")
                        } else {
                            format!("{stage}失败，{err}")
                        };
                        let _ = tx_in.send(ServerPacket::Kicked(reason));
                        break;
                    }
                }
            }
        });

        Ok(Self {
            state: ConnectionState::Connecting,
            server_addr,
            room_name: String::new(),
            local_player_id: 1,
            rtt_ms: 0,
            last_error: None,
            crew_pending: false,
            blueprint_result: None,
            restock_result: None,
            furniture_result: None,
            rejected_promotion: None,
            rejected_camp: None,
            exported_crew: None,
            recovered_crew: None,
            tx_out,
            rx_in,
            citizen_index: EntityIndex::default(),
            pose_age: 0.0,
            ping_timer: 0.0,
            ping_sent_at: None,
            ping_seq: 1,
            cam_focus_timer: 0.0,
        })
    }

    //向模拟服务器请求本人的远征档案，重复点击共用在途请求。
    pub fn export_crew(&mut self, citizens: Vec<u32>, items: Vec<sh_sim::ReEmbarkItem>) {
        if self.crew_pending { return; }
        if self.state != ConnectionState::Connected {
            self.exported_crew = Some(Err("与房主的连接已断开，请重连后查看远征队。".into()));
            return;
        }
        match self.tx_out.send(ClientPacket::ExportCrew { citizens, items }) {
            Ok(()) => self.crew_pending = true,
            Err(_) => self.exported_crew = Some(Err("与服务器的连接已关闭".into())),
        }
    }

    //只有发送成功才能进入等待补单回执的状态。
    pub fn request_restock(&self, site_id: u32, op: u8) -> Result<(), String> {
        if self.state != ConnectionState::Connected { return Err("尚未连接到房主".into()); }
        self.tx_out.send(ClientPacket::Command(PlayerCommand::BuildingControl { site_id, op }))
            .map_err(|_| "与房主的连接已关闭".to_owned())
    }

    //把无需单独回执的操作交给房主结算。
    pub fn send_command(&self, cmd: PlayerCommand) {
        let _ = self.tx_out.send(ClientPacket::Command(cmd));
    }

    //主动退出后不再处理连接中残留的包。
    pub fn disconnect(&mut self) {
        let _ = self.tx_out.send(ClientPacket::Disconnect);
        self.state = ConnectionState::Disconnected;
    }

    // 轮询服务端包（若收到初始全量快照则返回新构建的本地镜像世界；日常帧实时应用 10Hz 增量并做平滑插值）
    pub fn poll(
        &mut self,
        world: &mut GameWorld,
        dt: f32,
        camera_target: Vec3,
        resources: &Arc<ResourceCatalog>,
        crops: &Arc<CropCatalog>,
        mut before_delta: impl FnMut(&GameWorld),
    ) -> Option<GameWorld> {
        if self.state == ConnectionState::Disconnected {
            return None;
        }
        self.pose_age += dt;
        let mut rebuilt_world = None;

        // 定期发送 Ping 测延迟 & 上报视野中心用于服务端 AOI 裁剪
        self.ping_timer += dt;
        if self.ping_timer >= 2.0 && self.state == ConnectionState::Connected {
            self.ping_timer = 0.0;
            self.ping_seq += 1;
            self.ping_sent_at = Some((self.ping_seq, Instant::now()));
            let _ = self.tx_out.send(ClientPacket::Ping(self.ping_seq));
        }
        self.cam_focus_timer += dt;
        if self.cam_focus_timer >= 0.4 && self.state == ConnectionState::Connected {
            self.cam_focus_timer = 0.0;
            let _ = self.tx_out.send(ClientPacket::CameraFocus(camera_target.to_array()));
        }

        while let Ok(pkt) = self.rx_in.try_recv() {
            match pkt {
                ServerPacket::Welcome { assigned_player_id, room_name } => {
                    self.local_player_id = assigned_player_id;
                    self.room_name = room_name;
                    self.state = ConnectionState::Connected;
                }
                ServerPacket::WorldSnapshot(snap) => {
                    let mut world = match apply_world_snapshot(*snap, resources.clone(), crops.clone()) {
                        Ok(world) => world,
                        Err(reason) => {
                            self.last_error = Some(format!("联机快照{reason}"));
                            self.disconnect();
                            break;
                        }
                    };
                    world.viewer = self.local_player_id;
                    self.citizen_index.rebuild(&world.citizens, |c| c.id);
                    rebuilt_world = Some(world);
                }
                ServerPacket::TickDelta(delta) => {
                    let Some(&season) = Season::ALL.get(delta.season_idx as usize) else {
                        self.last_error = Some("联机更新的季节编号无效".into());
                        self.disconnect();
                        break;
                    };
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    before_delta(target);
                    self.apply_tick_delta(target, *delta, season);
                    self.pose_age = 0.0;
                }
                ServerPacket::WorldDomainSync { rev, changes } => {
                    let world = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    if let Err(reason) = world.apply_domain_changes(*changes) {
                        self.last_error = Some(reason);
                        self.disconnect();
                        break;
                    }
                    world.rev_world_state = rev;
                }
                ServerPacket::BlueprintPlaced(result) => self.blueprint_result = Some(result),
                ServerPacket::BuildingRestocked { site_id, result } => self.restock_result = Some((site_id, result)),
                ServerPacket::FurniturePlaced(result) => self.furniture_result = Some(result),
                ServerPacket::ExportedCrew(result) => {
                    if self.crew_pending {
                        self.exported_crew = Some(result);
                        self.crew_pending = false;
                    } else if let Ok(crew) = result {
                        //重新进房时只提供补存入口，等待玩家主动写入本地。
                        self.recovered_crew = Some(crew);
                    }
                }
                ServerPacket::CampDeclined(reason) => self.rejected_camp = Some(reason),
                ServerPacket::PromotionDeclined { citizen_id, reason } => {
                    self.rejected_promotion = Some((citizen_id, reason));
                }
                ServerPacket::Pong(seq) => {
                    if let Some((s, t0)) = self.ping_sent_at
                        && s == seq
                    {
                        self.rtt_ms = t0.elapsed().as_millis().min(9999) as u16;
                    }
                }
                ServerPacket::Kicked(reason) => {
                    if self.crew_pending {
                        self.crew_pending = false;
                        self.exported_crew = Some(Err("保存期间与房主断开。请重连原城镇，在城镇概览查看远征队。".into()));
                    }
                    self.last_error = Some(reason);
                    self.state = ConnectionState::Disconnected;
                    break;
                }
            }
        }

        rebuilt_world
    }

    //网络姿态按相邻快照插值，断流时停在最后确认的位置。
    pub fn pose_fraction(&self) -> f32 {
        (self.pose_age / crate::protocol::SNAPSHOT_SECS).min(1.0)
    }

    //先接住旧快照中的飞行命中目标，再替换本轮的单位与事件。
    fn apply_tick_delta(&mut self, world: &mut GameWorld, d: TickDeltaPacket, season: Season) {
        world.replace_remote_creatures(d.hostiles, d.wild_critters, &d.events);
        world.events.extend(d.events);
        world.sim_time = d.sim_time;
        world.tick_count = d.tick_count;
        world.is_camp_placed = d.is_camp_placed;
        world.calendar.elapsed_days = d.calendar_elapsed_days;
        world.calendar.day_in_year = d.calendar_day_in_year % 84;
        world.calendar.year = d.calendar_year.max(1000);
        world.calendar.month = d.calendar_month.clamp(1, 12);
        world.calendar.day = d.calendar_day_of_month.clamp(1, 7);
        world.calendar.set_hour(d.calendar_hour);
        world.season = season;
        world.weather = WeatherKind::from_index(d.weather_idx);
        world.weather_forecast = d.weather_forecast.map(WeatherKind::from_index);
        world.paused = d.paused;
        world.time_scale = d.time_scale;
        world.gold = d.gold;
        world.weather_events = d.weather_events;
        for (current, previous) in d.towns.iter().zip(&world.towns) {
            current.story.visits.sync_dragon_gate(&previous.story.visits, &mut world.terrain);
        }
        let viewer = world.viewer as usize;
        if !world.towns[viewer].same_scouting(&d.towns[viewer]) { world.spatial.layout.sight += 1; }
        world.towns = d.towns;
        world.town_progression = d.town_progression;
        world.mp_settings = d.mp_settings;
        world.players = d.players;
        if let Some(host) = world.players.iter().find(|p| p.is_host) {
            world.town_name.clone_from(&host.town_name);
            world.camp_center = glam::Vec3::from(host.camp_center);
        }
        world.sync_remote_camp_layouts(&d.enemy_camps, &d.campaigns);
        world.enemy_camps = d.enemy_camps;
        world.campaigns = d.campaigns;
        world.projectiles = d.projectiles;
        world.travelers = d.travelers;
        world.livestock = d.livestock;
        world.signal_pings = d.signal_pings;
        world.bulletins = d.bulletins;
        world.traders = d.traders;
        world.pending_trades = d.pending_trades;

        for m in d.new_chats {
            world.chat_log.push(m);
            if world.chat_log.len() > sh_sim::multiplayer::MAX_CHAT_HISTORY_SIZE {
                world.chat_log.remove(0);
            }
        }
        for (cell, mat_u8, mass, color) in d.voxel_diffs {
            let c = IVec3::from_array(cell);
            let mat = VoxelMaterial::from_u8(mat_u8);
            sh_sim::hydrology::apply_voxel_level(world, c, mat, mass);
            world.terrain.set_landmark_color(c, color);

        }

        if let Some(roster) = d.citizen_roster {
            self.apply_citizen_roster(world, roster);
        }

        // 更新高频量化动作插值目标
        for pose in d.poses {
            if let Some(i) = self.citizen_index.get(pose.id) {
                let c = &mut world.citizens[i];
                c.pos = pose.pos();
                c.yaw = pose.yaw();
                let anim = AnimState::from_u8(pose.anim_q);
                if let Some((id, mode)) = pose.arrows
                    && let Some(item) = &mut c.gear.slots[sh_sim::GearSlot::Accessory as usize]
                    && item.resource == id
                {
                    item.arrow_mode = Some(mode);
                }
                c.carrying = pose.held.map(|item| item.resource_id());
                c.carrying_voxels = pose.held.map_or(0, |item| item.build_voxels);
                c.carrying_quality = pose.held.map(|item| item.quality).unwrap_or_default();
                c.carrying_maker = pose.held.and_then(|item| item.maker);
                c.carrying_component = pose.held.and_then(|item| item.component_id);
                c.carrying_food = pose.held.map(|item| item.food).unwrap_or_default();
                c.backpack = pose.backpack;
                c.craft_pack = pose.craft_pack;
                c.haul_stops = pose.haul_stops;
                c.promotion_order = pose.promotion_order;
                if let Some(task) = pose.activity {
                    c.task = task;
                } else if c.task.sync_with_pose() {
                    c.task = sh_sim::CitizenTask::Idle;
                }
                c.held_tool = pose.tool;
                c.carrying_reserve = pose.parcel;
                let elapsed = if world.paused { 0.0 } else { crate::protocol::SNAPSHOT_SECS * world.time_scale };
                c.set_anim(anim, false);
                c.anim_time = pose.anim_time;
                c.bubble = pose.bubble;
                c.conversation = pose.conversation;
                c.prev_anim_time += elapsed;
                c.anim_blend = (c.anim_blend + elapsed / 0.14).min(1.0);
                c.hp = pose.hp;
                c.food_energy = pose.food_energy;
                c.happiness = pose.happy_pct as f32;
                c.sleepiness = pose.sleepiness;
                c.teleport_day = pose.teleport_day;
                crate::protocol::NetCare::apply(pose.care, c, world.resources.max_guts());
            }
        }
    }

    //权威名册包含离开和新增居民，重建的索引供后续高频姿态包复用。
    fn apply_citizen_roster(&mut self, world: &mut GameWorld, roster: Vec<NetCitizenMeta>) {
        self.citizen_index.rebuild(&roster, |m| m.id);
        world.citizens.retain(|c| self.citizen_index.get(c.id).is_some());
        self.citizen_index.rebuild(&world.citizens, |c| c.id);
        for meta in roster {
            let Some(i) = self.citizen_index.get(meta.id) else {
                self.citizen_index.insert(meta.id, world.citizens.len());
                world.citizens.push(citizen_from_meta(&meta, &world.resources));
                continue;
            };
            let c = &mut world.citizens[i];
            let receiving_care = c.is_incapacitated() || matches!(c.task,
                sh_sim::CitizenTask::Rescue { .. } | sh_sim::CitizenTask::HealPatient { .. } | sh_sim::CitizenTask::ClericCare { .. });
            c.owner = meta.owner;
            c.race = meta.race();
            c.outfit_style = meta.outfit();
            let job = meta.job();
            c.name = meta.name;
            if c.job != job {
                c.job = job;
                c.role = job.label().to_owned();
            }
            c.job_level = meta.job_level;
            c.job_xp = meta.job_xp;
            //转城和神龛启用都会改变已在客机名册中的居民属性。
            c.mind = meta.mind;
            c.body = meta.body;
            c.spirit = meta.spirit;
            c.attributes = meta.attributes;
            c.protection_ticks = meta.protection_ticks.clone();
            c.teleport_day = meta.teleport_day;
            c.job_levels_history = meta.job_levels_history.clone();
            c.allowed_jobs = meta.allowed_jobs.clone();
            c.gear = meta.gear;
            if c.traits != meta.traits || c.extra_traits != meta.extra_traits {
                c.trait_effects = sh_sim::entity::TraitEffects::collect(&world.resources, &meta.traits, &meta.extra_traits);
                c.traits = meta.traits;
                c.extra_traits = meta.extra_traits;
            }
            c.thoughts = meta.thoughts;
            c.journal.latest = meta.journal_page;
            c.task = meta.task;
            c.promotion_order = meta.promotion_order;
            c.social_satisfaction = meta.social_satisfaction;
            c.morale_target = meta.morale_target;
            c.move_speed = meta.move_speed;
            c.appearance_id = meta.appearance_id;
            c.golem = meta.golem;
            c.preferences = meta.preferences;
            c.last_appeal_score = meta.last_appeal_score;
            c.buffs = meta.buffs;
            c.backpack = meta.backpack;
            c.craft_pack = meta.craft_pack;
            c.haul_stops = meta.haul_stops;
            c.work_orders = meta.work_orders;
            c.working_for = meta.working_for;
            c.work_speed = meta.work_speed;
            c.party = meta.party;
            c.hp = meta.hp;
            c.max_hp = meta.max_hp;
            crate::protocol::NetCare::apply(meta.care, c, world.resources.max_guts());
            if receiving_care || c.is_incapacitated() || matches!(c.task,
                sh_sim::CitizenTask::Rescue { .. } | sh_sim::CitizenTask::HealPatient { .. } | sh_sim::CitizenTask::ClericCare { .. }) {
                c.pos = Vec3::from_array(meta.pos);
                c.yaw = meta.yaw;
                c.set_anim(AnimState::from_u8(meta.anim_q), false);
                c.anim_time = meta.anim_time;
            }
        }
    }
}

//世界参数校验通过后才替换本机地图。
fn apply_world_snapshot(
    snap: WorldSnapshotPacket,
    resources: Arc<ResourceCatalog>,
    crops: Arc<CropCatalog>,
) -> Result<GameWorld, &'static str> {
    let cfg = EmbarkConfig::from_snapshot(snap.world_seed, snap.town_name, snap.landing_norm,
        snap.kingdom_idx, snap.biome_idx, snap.game_mode_idx, snap.season_idx, &resources)?;

    let mut world = GameWorld::new_empty_for_load(&cfg, resources, crops);
    world.sim_time = snap.sim_time;
    world.tick_count = snap.tick_count;
    world.gold = snap.gold;
    world.is_camp_placed = snap.is_camp_placed;
    world.calendar.elapsed_days = snap.calendar_elapsed_days;
    world.calendar.day_in_year = snap.calendar_day_in_year % 84;
    world.calendar.year = snap.calendar_year.max(1000);
    world.calendar.month = snap.calendar_month.clamp(1, 12);
    world.calendar.day = snap.calendar_day_of_month.clamp(1, 7);
    world.calendar.set_hour(snap.calendar_hour);
    world.weather = WeatherKind::from_index(snap.weather_idx);
    world.weather_forecast = snap.weather_forecast.map(WeatherKind::from_index);
    world.paused = snap.paused;
    world.time_scale = snap.time_scale;
    world.mp_settings = snap.mp_settings;
    world.players = snap.players;
    if let Some(host) = world.players.iter().find(|p| p.is_host) {
        world.camp_center = glam::Vec3::from(host.camp_center);
    }
    world.hostiles = snap.hostiles;
    world.projectiles = snap.projectiles;
    world.enemy_camps = snap.enemy_camps;
    world.campaigns = snap.campaigns;
    world.wild_critters = snap.wild_critters;
    world.travelers = snap.travelers;
    world.traders = snap.traders;
    world.weather_events = snap.weather_events;
    world.towns = snap.towns;
    world.town_progression = snap.town_progression;
    world.bulletins = snap.bulletins;
    world.chat_log = snap.chat_log;
    world.pending_trades = snap.pending_trades;

    for (cell, mat_u8, mass, color) in snap.voxel_diffs {
        let c = IVec3::from_array(cell);
        let mat = VoxelMaterial::from_u8(mat_u8);
        sh_sim::hydrology::apply_voxel_level(&mut world, c, mat, mass);
        world.terrain.set_landmark_color(c, color);
    }

    world.citizens = snap.citizens.iter().map(|m| citizen_from_meta(m, &world.resources)).collect();
    world.apply_domain_snapshot(snap.domain)?;
    world.terrain.mark_all_dirty();
    world.rev_world_state = snap.domain_rev;
    world.topology.ensure_fresh(&mut world.terrain);
    world.ledger.mark_dirty();
    Ok(world)
}

//从房主名册恢复接诊和行动状态，特质修正按两端共用的定义重算。
fn citizen_from_meta(m: &NetCitizenMeta, resources: &ResourceCatalog) -> Citizen {
    let max_guts = resources.max_guts();
    let job = m.job();
    let mut journal = sh_sim::town::journal::JournalMemory::default();
    journal.latest = m.journal_page.clone();
    let mut citizen = Citizen {
        id: m.id,
        owner: m.owner,
        name: m.name.clone(),
        role: job.label().to_string(),
        race: m.race(),
        outfit_style: m.outfit(),
        job,
        job_level: m.job_level,
        job_xp: m.job_xp,
        attributes: m.attributes,
        protection_ticks: m.protection_ticks.clone(),
        job_levels_history: m.job_levels_history.clone(),
        allowed_jobs: m.allowed_jobs.clone(),
        work_orders: m.work_orders,
        working_for: m.working_for,
        saved_work_orders: Default::default(),
        promotion_order: m.promotion_order,
        gender: if m.female { CitizenGender::Female } else { CitizenGender::Male },
        mind: m.mind,
        body: m.body,
        spirit: m.spirit,
        trait_effects: sh_sim::entity::TraitEffects::collect(resources, &m.traits, &m.extra_traits),
        traits: m.traits.clone(),
        work_speed: m.work_speed,
        appearance_id: m.appearance_id,
        golem: m.golem,
        home_cell: IVec3::new(m.pos[0] as i32, m.pos[1] as i32, m.pos[2] as i32),
        pos: Vec3::from_array(m.pos),
        yaw: m.yaw,
        anim_state: AnimState::from_u8(m.anim_q),
        anim_time: m.anim_time,
        prev_anim_state: AnimState::from_u8(m.anim_q),
        prev_anim_time: m.anim_time,
        anim_blend: 1.0,
        path: VecDeque::new(),
        move_speed: m.move_speed,
        idle_timer: 0.2,
        path_fail_streak: 0,
        idle_rounds: 0,
        carrying: None,
        carrying_quality: Default::default(),
        carrying_maker: None,
        carrying_component: None,
        carrying_food: Default::default(),
        carrying_voxels: 0,
        carrying_reserve: None,
        backpack: m.backpack.clone(),
        craft_pack: m.craft_pack.clone(),
        haul_stops: m.haul_stops.clone(),
        held_tool: None,
        task: m.task,
        party: m.party,
        hp: m.hp,
        max_hp: m.max_hp,
        guts_ticks: 0,
        guts: max_guts,
        rescue_reserved_by: None,
        rescue_requested: false,
        recuperating_on_ground: false,
        gear: m.gear.clone(),
        attack_cd: 0.0,
        cleric: Default::default(),
        food_energy: m.food_energy,
        sleepiness: m.sleepiness,
        happiness: m.happiness,
        morale_target: m.morale_target,
        journal,
        environment: Default::default(),
        teleport_day: m.teleport_day,
        thoughts: m.thoughts.clone(),
        bubble: None,
        extra_traits: m.extra_traits.clone(),
        social_satisfaction: m.social_satisfaction,
        prayer_need: 0,
        social_timer: 0.0,
        prayer_timer: 1.0,
        preferences: m.preferences.clone(),
        last_appeal_pos: [0.0; 3],
        last_appeal_score: m.last_appeal_score,
        conversation: None,
        buffs: m.buffs.clone(),
        melee: Default::default(),
        attack_recovery: 0.0,
        courage_pulse: None,
        tonic_cd_hours: 0.0,
    };
    crate::protocol::NetCare::apply(m.care, &mut citizen, max_guts);
    citizen
}
