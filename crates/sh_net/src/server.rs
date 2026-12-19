mod outbound;

use outbound::{Broadcast, Outbox};
use std::collections::HashMap;
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;

use glam::Vec3;
use sh_sim::{GameWorld, KingdomKind, PlayerId};

use crate::protocol::{
    ClientPacket, CompactCitizenPose, NET_PROTOCOL_VERSION, NetCitizenMeta, ServerPacket,
    TickDeltaPacket, WorldSnapshotPacket, read_packet,
};

//每个客机使用独立的读线程和写通道。
struct PeerSlot {
    tx_out: Outbox,
    camera_focus: Vec3,
    last_chat_id: u32,
    last_citizen_count: usize,
    events: Vec<sh_sim::SimEvent>,
}

enum PeerInbound {
    Connected {
        stream_tx: Outbox,
        catalog: Box<crate::SessionCatalog>,
        player_name: String,
        town_name: String,
        kingdom_idx: u8,
    },
    Packet {
        player_id: PlayerId,
        packet: ClientPacket,
    },
    Disconnected(PlayerId),
}

// 统一权威服务器网络桥接器（房主直开 Listen Server 与独立服务端 sh_server 100% 共用）
pub struct HostNetworkServer {
    port: u16,
    listener_stop: Sender<()>,
    rx_in: Receiver<PeerInbound>,
    peers: HashMap<PlayerId, PeerSlot>,
    server_tick: u32,
    sync_accum: f32,
    last_domain_rev: u64,
    sent_domain: Option<sh_sim::WorldDomainSnapshot>,
    pub total_bytes_sent: u64,
    pub running: bool,
}

impl HostNetworkServer {
    // 绑定指定端口并启动后台接入监听线程（支持 LAN 与公网直连）
    pub fn bind(port: u16) -> Result<Self, String> {
        let addr = format!("0.0.0.0:{port}");
        let listener = TcpListener::bind(&addr).map_err(|e| format!("监听端口 {addr} 失败: {e}"))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| format!("设置非阻塞监听失败: {e}"))?;

        let (tx_in, rx_in) = mpsc::channel::<PeerInbound>();
        let (stop_tx, stop_rx) = mpsc::channel::<()>();

        thread::spawn(move || {
            loop {
                if stop_rx.try_recv().is_ok() {
                    break;
                }
                match listener.accept() {
                    Ok((stream, _peer_addr)) => {
                        let _ = stream.set_nodelay(true);
                        let _ = stream.set_nonblocking(false);
                        spawn_peer_io(stream, tx_in.clone());
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                        thread::sleep(std::time::Duration::from_millis(12));
                    }
                    Err(_) => {
                        thread::sleep(std::time::Duration::from_millis(50));
                    }
                }
            }
        });

        Ok(Self {
            port,
            listener_stop: stop_tx,
            rx_in,
            peers: HashMap::new(),
            server_tick: 0,
            sync_accum: 0.0,
            last_domain_rev: 0,
            sent_domain: None,
            total_bytes_sent: 0,
            running: true,
        })
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    pub fn peer_count(&self) -> usize {
        self.peers.len()
    }

    //先收取客机命令，与本地输入一起交给本次模拟和脚本结算。
    pub fn poll_commands(&mut self, world: &mut GameWorld) {
        if !self.running {
            world.net_broadcast_active = false;
            return;
        }
        world.net_broadcast_active = !self.peers.is_empty();
        while let Ok(msg) = self.rx_in.try_recv() {
            match msg {
                PeerInbound::Connected {
                    stream_tx,
                    catalog,
                    player_name,
                    town_name,
                    kingdom_idx,
                } => {
                    let Some(&kingdom) = KingdomKind::ALL.get(kingdom_idx as usize) else {
                        let _ = stream_tx.send(ServerPacket::Kicked("加入房间的王国编号无效".into()));
                        continue;
                    };
                    if !world.mp_settings.allow_remote_connections {
                        let _ = stream_tx.send(ServerPacket::Kicked("房主当前未开启允许远程玩家加入".into()));
                        continue;
                    }
                    if let Err(reason) = catalog.check(&world.resources, &world.crops) {
                        let _ = stream_tx.send(ServerPacket::Kicked(format!("联机校验未通过，{reason}")));
                        continue;
                    }
                    let Some(pid) = world.add_remote_player(player_name, town_name, kingdom) else {
                        let _ = stream_tx.send(ServerPacket::Kicked("房间人数已满".into()));
                        continue;
                    };
                    let _ = stream_tx.send(ServerPacket::Welcome {
                        assigned_player_id: pid,
                        room_name: world.mp_settings.room_name.clone(),
                    });
                    //先把老玩家推进到新玩家的入房状态，避免两次同步之间短暂出现的物资留在新客机。
                    if self.peers.is_empty() {
                        self.sent_domain = Some(world.capture_domain_snapshot());
                        self.last_domain_rev = world.rev_world_state;
                    } else {
                        self.broadcast_domain(world);
                    }
                    let snap = build_full_snapshot(world);
                    let _ = stream_tx.send(ServerPacket::WorldSnapshot(Box::new(snap)));
                    //补发档案只发给原城镇的连接，不经过广播，也不重复触发队伍离场。
                    if let Some(crew) = world.remote_crew(pid)
                        && stream_tx.send(ServerPacket::ExportedCrew(Ok(crew.clone()))).is_err() {
                        log::warn!("客机 {pid} 的远征档案补发失败，档案仍在城镇中");
                    }

                    let last_chat_id = world.chat_log.last().map(|c| c.id).unwrap_or(0);
                    let camp = world
                        .players
                        .iter()
                        .find(|p| p.player_id == pid)
                        .map(|p| Vec3::from_array(p.camp_center))
                        .unwrap_or(world.camp_center);
                    self.peers.insert(
                        pid,
                        PeerSlot {
                            tx_out: stream_tx,
                            camera_focus: camp,
                            last_chat_id,
                            last_citizen_count: world.citizens.len(),
                            events: Vec::new(),
                        },
                    );
                }
                PeerInbound::Packet { player_id, packet } => match packet {
                    ClientPacket::ExportCrew { citizens, items } => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = sh_sim::reembark::prepare_crew(world, player_id, &citizens, items);
                            if peer.tx_out.send(ServerPacket::ExportedCrew(result)).is_err() {
                                log::warn!("客机 {player_id} 的远征回执发送失败");
                                self.disconnect_peer(world, player_id);
                            }
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::PlaceGuestCamp { cell, loadout_key, members, turns }) => {
                        if let Some(peer) = self.peers.get(&player_id)
                            && let Err(reason) = world.place_guest_camp(player_id, glam::IVec3::from_array(cell), &loadout_key, members, turns)
                            && peer.tx_out.send(ServerPacket::CampDeclined(reason.into())).is_err()
                        {
                            log::warn!("无法向玩家 {player_id} 发送落营失败原因");
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::PromoteCitizen { citizen_id, request }) => {
                        let result = world.request_promotion(player_id, citizen_id, request);
                        if let Err(reason) = result && let Some(peer) = self.peers.get(&player_id) {
                            let _ = peer.tx_out.send(ServerPacket::PromotionDeclined { citizen_id, reason });
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::PlaceStandaloneFurniture { uri, cell, yaw, instant, source }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let placed = world.submit_placement(player_id, uri, glam::IVec3::from_array(cell), yaw, instant, source);
                            let _ = peer.tx_out.send(ServerPacket::FurniturePlaced(placed));
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::MovePlant { node_id, cell, yaw }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let placed = world.move_plant(player_id, node_id, glam::IVec3::from_array(cell), yaw);
                            let _ = peer.tx_out.send(ServerPacket::FurniturePlaced(placed));
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::FurnitureControl { furniture_id, op: 1 | 5, cell, yaw, .. }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let placed = world.move_furniture(player_id, furniture_id, glam::IVec3::from_array(cell), yaw);
                            let _ = peer.tx_out.send(ServerPacket::FurniturePlaced(placed));
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::PlaceBlueprint { replace, bp, origin, mode }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.submit_blueprint(player_id, replace, &bp.into_compiled(), glam::IVec3::from_array(origin), mode);
                            let _ = peer.tx_out.send(ServerPacket::BlueprintPlaced(result.map_err(str::to_owned)));
                        }
                    }
                    ClientPacket::Command(sh_sim::PlayerCommand::StartBuildingConstruction { site_id, auto_queue }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.start_building_construction(player_id, site_id, auto_queue);
                            let _ = peer.tx_out.send(ServerPacket::BlueprintPlaced(result.map_err(str::to_owned)));
                        }
                    }
                    //工地编号由房主复核，实际排单结果只发给本次请求的玩家。
                    ClientPacket::Command(sh_sim::PlayerCommand::BuildingControl { site_id, op: op @ (2 | 3) }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.restock_building(player_id, site_id, op == 3);
                            if peer.tx_out.send(ServerPacket::BuildingRestocked { site_id, result }).is_err() {
                                log::warn!("客机 {player_id} 的工地 {site_id} 补单回执发送失败");
                                self.disconnect_peer(world, player_id);
                            }
                        }
                    }
                    ClientPacket::Command(cmd) => {
                        world.apply_player_command(player_id, cmd);
                    }
                    ClientPacket::Ping(nonce) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let _ = peer.tx_out.send(ServerPacket::Pong(nonce));
                        }
                    }
                    ClientPacket::CameraFocus(pos) => {
                        if let Some(peer) = self.peers.get_mut(&player_id) {
                            peer.camera_focus = Vec3::from_array(pos);
                        }
                    }
                    ClientPacket::Disconnect => {
                        self.disconnect_peer(world, player_id);
                    }
                    ClientPacket::Hello { .. } => {}
                },
                PeerInbound::Disconnected(player_id) => {
                    self.disconnect_peer(world, player_id);
                }
            }
        }

        // 检查是否有被房主手动踢出的玩家
        let kicked: Vec<PlayerId> = self
            .peers
            .keys()
            .copied()
            .filter(|pid| {
                !world
                    .players
                    .iter()
                    .any(|p| p.player_id == *pid && p.online)
            })
            .collect();
        for pid in kicked {
            if let Some(peer) = self.peers.remove(&pid) {
                let _ = peer.tx_out.send(ServerPacket::Kicked("你已被房主移出房间".into()));
            }
        }
    }

    //模拟与模组提交后再累计可见事件，按网络频率广播增量。
    pub fn broadcast(&mut self, world: &mut GameWorld, dt: f32) {
        if !self.running { return; }
        for peer in self.peers.values_mut() {
            peer.events.extend(world.events.iter().copied().filter(|e| {
                e.position().is_none_or(|pos| pos.distance_squared(peer.camera_focus) <= 160.0 * 160.0)
            }));
        }

        // 10Hz 广播紧凑量化增量（每 100ms 一次，客户端 60-144 FPS 平滑插值）
        self.sync_accum += dt;
        if self.sync_accum >= crate::protocol::SNAPSHOT_SECS {
            self.sync_accum %= crate::protocol::SNAPSHOT_SECS;
            self.server_tick = self.server_tick.wrapping_add(1);
            //同一轮中水位可变化多次，客端只需最后一次材质和最终水量。
            let mut changed = std::mem::take(&mut world.pending_net_voxel_diffs);
            changed.sort_by_key(|(p, _)| (p.y, p.z, p.x));
            changed.reverse();
            changed.dedup_by_key(|(p, _)| *p);
            let voxel_diffs: Vec<_> = changed.iter().map(|&(p, mat)| {
                let mass = if mat.is_water() { sh_sim::hydrology::stored_mass(world, p) } else { 0 };
                (p.to_array(), mat as u8, mass, world.terrain.landmark_color(p))
            }).collect();
            changed.clear();
            world.pending_net_voxel_diffs = changed;

            if self.peers.is_empty() {
                world.net_broadcast_active = false;
                self.sent_domain = None;
                return;
            }
            world.net_broadcast_active = true;

            let season_idx = world.season as u8;
            let mut dead_peers = Vec::new();
            for (&pid, peer) in &mut self.peers {
                // AOI 过滤：摄像机 160 格内的居民全频量化推送，保障超大地图低带宽
                let focus = peer.camera_focus;
                let poses: Vec<CompactCitizenPose> = world
                    .citizens
                    .iter()
                    .filter(|c| c.pos.distance_squared(focus) <= 160.0 * 160.0 || c.owner == pid)
                    .map(|c| CompactCitizenPose::from_citizen(c, world.resources.max_guts()))
                    .collect();

                let citizen_roster = if peer.last_citizen_count != world.citizens.len()
                    || peer.events.iter().any(|e| matches!(e, sh_sim::SimEvent::CitizenPromoted { .. }
                        | sh_sim::SimEvent::TownTierUp { .. } | sh_sim::SimEvent::HearthBlessed { .. }))
                    || self.server_tick % 20 == 0
                {
                    peer.last_citizen_count = world.citizens.len();
                    Some(world.citizens.iter().map(|c| NetCitizenMeta::from_citizen(c, world.resources.max_guts())).collect())
                } else {
                    None
                };

                let new_chats: Vec<_> = world
                    .chat_log
                    .iter()
                    .filter(|m| m.id > peer.last_chat_id)
                    .cloned()
                    .collect();
                if let Some(last) = new_chats.last() {
                    peer.last_chat_id = last.id;
                }

                let delta = TickDeltaPacket {
                    weather_events: world.weather_events,
                    towns: world.towns.clone(),
                    tick_count: world.tick_count,
                    server_tick: self.server_tick,
                    sim_time: world.sim_time,
                    events: std::mem::take(&mut peer.events),
                    is_camp_placed: world.is_camp_placed,
                    calendar_day: world.calendar.total_day(),
                    calendar_elapsed_days: world.calendar.elapsed_days,
                    calendar_day_in_year: world.calendar.day_in_year,
                    calendar_year: world.calendar.year,
                    calendar_month: world.calendar.month,
                    calendar_day_of_month: world.calendar.day,
                    calendar_hour: world.calendar.hour_f32(),
                    season_idx,
                    weather_idx: world.weather as u8,
                    weather_forecast: world.weather_forecast.map(|w| w as u8),
                    paused: world.paused,
                    time_scale: world.time_scale,
                    gold: world.gold,
                    town_progression: world.town_progression.clone(),
                    mp_settings: world.mp_settings.clone(),
                    players: world.players.clone(),
                    poses,
                    citizen_roster,
                    voxel_diffs: voxel_diffs.clone(),
                    hostiles: world.hostiles.clone(),
                    enemy_camps: world.enemy_camps.clone(),
                    campaigns: world.campaigns.clone(),
                    projectiles: world.projectiles.clone(),
                    wild_critters: world.wild_critters.clone(),
                    travelers: world.travelers.clone(),
                    livestock: world.livestock.clone(),
                    signal_pings: world.signal_pings.clone(),
                    new_chats,
                    bulletins: world.bulletins.clone(),
                    traders: world.traders.clone(),
                    pending_trades: world.pending_trades.clone(),
                };
                if peer.tx_out.send_delta(ServerPacket::TickDelta(Box::new(delta))).is_err() {
                    dead_peers.push(pid);
                }
            }
            for pid in dead_peers {
                self.disconnect_peer(world, pid);
            }
            //少数预约和计时只改变内部状态，跟随定期名册更新补发差异。
            if !self.peers.is_empty() && (world.rev_world_state != self.last_domain_rev || self.server_tick % 20 == 0) {
                self.broadcast_domain(world);
            }
        }
    }

    //已连入的客机共享同一份基准。没有数据变化时不发包。
    fn broadcast_domain(&mut self, world: &mut GameWorld) {
        let Some(previous) = &mut self.sent_domain else { return };
        self.last_domain_rev = world.rev_world_state;
        let Some(changes) = previous.take_changes(world) else { return };
        let update = Broadcast::new(ServerPacket::WorldDomainSync {
            rev: world.rev_world_state,
            changes: Box::new(changes),
        });
        let disconnected: Vec<_> = self.peers.iter().filter_map(|(&id, p)| {
            p.tx_out.broadcast(&update).is_err().then_some(id)
        }).collect();
        for id in disconnected { self.disconnect_peer(world, id); }
    }

    //移除连接并在城镇列表更新在线状态。
    fn disconnect_peer(&mut self, world: &mut GameWorld, pid: PlayerId) {
        self.peers.remove(&pid);
        if let Some(p) = world.players.iter_mut().find(|p| p.player_id == pid) {
            p.online = false;
            let name = p.display_name.clone();
            world.push_chat(0, format!("{name} 已断开连接。"));
        }
    }

    pub fn shutdown(&mut self) {
        self.running = false;
        let _ = self.listener_stop.send(());
        self.peers.clear();
    }
}

impl Drop for HostNetworkServer {
    fn drop(&mut self) {
        self.shutdown();
    }
}

//接收首个入房请求，校验通过后将连接交给房主分配玩家编号。
fn spawn_peer_io(mut read_stream: TcpStream, tx_in: Sender<PeerInbound>) {
    let write_stream = match read_stream.try_clone() {
        Ok(stream) => stream,
        Err(err) => {
            log::warn!("无法创建联机发送通道，{err}");
            return;
        }
    };
    let (tx_pid, rx_pid) = mpsc::channel::<PlayerId>();
    let tx_out = Outbox::start(write_stream, tx_pid);

    //只限制首包读取时间，避免没有发送入房请求的空连接占用线程。
    thread::spawn(move || {
        let _ = read_stream.set_read_timeout(Some(std::time::Duration::from_secs(5)));
        let request = match read_packet::<ClientPacket>(&mut read_stream) {
            Ok(packet) => packet,
            Err(err) => {
                use std::io::ErrorKind;
                log::warn!("读取联机入房请求失败，{err}");
                let reason = match err.kind() {
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset => return,
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => "房主等待入房请求超时，请检查网络连接。",
                    _ => "房主无法解析入房请求，请确认双方使用同一版游戏。",
                };
                let _ = tx_out.send(ServerPacket::Kicked(reason.into()));
                return;
            }
        };
        let ClientPacket::Hello { protocol_version, catalog, player_name, town_name, kingdom_idx } = request else {
            let _ = tx_out.send(ServerPacket::Kicked("联机首包不是入房请求。".into()));
            return;
        };
        let _ = read_stream.set_read_timeout(None);
        if protocol_version != NET_PROTOCOL_VERSION {
            let _ = tx_out.send(ServerPacket::Kicked(format!(
                "联机协议不一致，房主为 {NET_PROTOCOL_VERSION}，客机为 {protocol_version}。请安装同一版游戏。"
            )));
            return;
        }
        log::info!("收到联机入房请求，正在校验模组和玩法数据");
        if tx_in
            .send(PeerInbound::Connected {
                stream_tx: tx_out,
                catalog,
                player_name,
                town_name,
                kingdom_idx,
            })
            .is_err()
        {
            return;
        }
        //写线程在发送欢迎包后通知编号，拒绝或停服时通道关闭，不提前放弃仍在处理的请求。
        let Ok(assigned_pid) = rx_pid.recv() else {
            return;
        };
        log::info!("已允许玩家 {assigned_pid} 加入，正在发送初始地图");

        loop {
            match read_packet::<ClientPacket>(&mut read_stream) {
                Ok(packet) => {
                    let is_disc = matches!(packet, ClientPacket::Disconnect);
                    let _ = tx_in.send(PeerInbound::Packet {
                        player_id: assigned_pid,
                        packet,
                    });
                    if is_disc {
                        break;
                    }
                }
                Err(_) => {
                    let _ = tx_in.send(PeerInbound::Disconnected(assigned_pid));
                    break;
                }
            }
        }
    });
}

// 打包新玩家进房所需的初始种子+差分全量快照
pub fn build_full_snapshot(world: &GameWorld) -> WorldSnapshotPacket {
    WorldSnapshotPacket {
        weather_events: world.weather_events,
        towns: world.towns.clone(),
        tick_count: world.tick_count,
        world_seed: world.world_seed,
        sim_time: world.sim_time,
        biome_idx: world.biome.slot,
        kingdom_idx: world.kingdom as u8,
        game_mode_idx: world.game_mode as u8,
        season_idx: world.season as u8,
        weather_idx: world.weather as u8,
        weather_forecast: world.weather_forecast.map(|w| w as u8),
        town_name: world.town_name.clone(),
        gold: world.gold,
        landing_norm: world.landing_norm,
        is_camp_placed: world.is_camp_placed,
        calendar_day: world.calendar.total_day(),
        calendar_elapsed_days: world.calendar.elapsed_days,
        calendar_day_in_year: world.calendar.day_in_year,
        calendar_year: world.calendar.year,
        calendar_month: world.calendar.month,
        calendar_day_of_month: world.calendar.day,
        calendar_hour: world.calendar.hour_f32(),
        domain_rev: world.rev_world_state,
        domain: world.capture_domain_snapshot(),
        paused: world.paused,
        time_scale: world.time_scale,
        mp_settings: world.mp_settings.clone(),
        players: world.players.clone(),
        voxel_diffs: world
            .voxel_diffs
            .iter()
            .map(|(c, m)| (c.to_array(), *m as u8, if m.is_water() { sh_sim::hydrology::stored_mass(world, *c) } else { 0 },
                world.terrain.landmark_color(*c)))
            .collect(),
        citizens: world.citizens.iter().map(|c| NetCitizenMeta::from_citizen(c, world.resources.max_guts())).collect(),
        hostiles: world.hostiles.clone(),
        projectiles: world.projectiles.clone(),
        enemy_camps: world.enemy_camps.clone(),
        campaigns: world.campaigns.clone(),
        wild_critters: world.wild_critters.clone(),
        travelers: world.travelers.clone(),
        traders: world.traders.clone(),
        town_progression: world.town_progression.clone(),
        bulletins: world.bulletins.clone(),
        chat_log: world.chat_log.clone(),
        pending_trades: world.pending_trades.clone(),
    }
}
