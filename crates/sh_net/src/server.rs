use sh_assets::i18n as lang;
mod inputs;
mod outbound;

use outbound::{Broadcast, Outbox};
use std::collections::{HashMap, VecDeque};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Instant;

use glam::Vec3;
use sh_sim::{GameWorld, KingdomKind, PlayerCommand, PlayerId};

use crate::protocol::{
    ClientPacket, CompactCitizenPose, NET_PROTOCOL_VERSION, NetCitizenMeta, ServerPacket,
    TickDeltaPacket, TickUpdates, TownSyncPacket, WorldSnapshotPacket, read_packet,
};

//每个客机使用独立的读线程和写通道。
struct PeerSlot {
    tx_out: Outbox,
    camera_focus: Vec3,
    last_chat_id: u32,
    frames: VecDeque<(u32, Instant)>,
    inputs: inputs::Inputs,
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

//房主直开和独立服务端共用的权威同步。
pub struct HostNetworkServer {
    port: u16,
    listener_stop: Sender<()>,
    rx_in: Receiver<PeerInbound>,
    peers: HashMap<PlayerId, PeerSlot>,
    pub walkers: crate::protocol::Walkers,
    server_tick: u32,
    sync_accum: f32,
    town_dirty: bool,
    last_citizen_count: usize,
    last_journal: [Option<(u32, usize)>; sh_sim::MAX_TOWNS],
    last_domain_rev: u64,
    sent_domain: Option<sh_sim::WorldDomainSnapshot>,
    pub total_bytes_sent: u64,
    pub running: bool,
}

impl HostNetworkServer {
    // 绑定指定端口并启动后台接入监听线程（支持 LAN 与公网直连）
    pub fn bind(port: u16) -> Result<Self, String> {
        let addr = format!("0.0.0.0:{port}");
        let listener = TcpListener::bind(&addr).map_err(|e| lang::trf("net.server.listen_port_failed", &[format_args!("{addr}"), format_args!("{e}")]))?;
        listener
            .set_nonblocking(true)
            .map_err(|e| lang::trf("net.server.setup_non_stop_listening_failed", &[format_args!("{e}")]))?;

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
            walkers: Default::default(),
            server_tick: 0,
            sync_accum: 0.0,
            town_dirty: false,
            last_citizen_count: 0,
            last_journal: [None; sh_sim::MAX_TOWNS],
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
        let mut command_received = false;
        let mut orders_changed = [false; sh_sim::MAX_TOWNS];
        while let Ok(msg) = self.rx_in.try_recv() {
            if let PeerInbound::Packet { player_id, packet: ClientPacket::Command(seq, cmd) } = &msg {
                let Some(peer) = self.peers.get_mut(player_id) else { continue };
                if *seq == 0 { continue; }
                peer.inputs.record(*seq, cmd);
                command_received = true;
                //可独立确认的操作不触发整幅地图比对，连续编辑只发最后的状态。
                match cmd {
                    PlayerCommand::SetPartyOrder { .. } | PlayerCommand::AttackCamp { .. }
                    | PlayerCommand::AssignPartyMember { .. } => orders_changed[*player_id as usize] = true,
                    PlayerCommand::ToggleTownAlert => self.town_dirty = true,
                    PlayerCommand::SetCitizenWorkOrders { .. } | PlayerCommand::RenameCitizen { .. }
                    | PlayerCommand::SetCitizenRace { .. } | PlayerCommand::SetCitizenOutfit { .. }
                    | PlayerCommand::SetAutoRescue { .. } | PlayerCommand::SetTownWorkEnabled { .. }
                    | PlayerCommand::AllowTaming { .. } | PlayerCommand::AllowTraining { .. }
                    | PlayerCommand::SetWorkingFor { .. } | PlayerCommand::SetGameSpeed { .. }
                    | PlayerCommand::SendSignalPing { .. } | PlayerCommand::SendChat { .. } => {}
                    PlayerCommand::CraftQueueOp { .. } | PlayerCommand::CraftQueuePlaceAt { .. }
                    | PlayerCommand::SetCraftOrderPaused { .. }
                    | PlayerCommand::CreateMiningRect { .. } | PlayerCommand::SubtractMiningVolume { .. }
                    | PlayerCommand::MarkHarvestRect { .. } | PlayerCommand::CreateStockpileRect { .. }
                    | PlayerCommand::CreateFarmRect { .. } | PlayerCommand::SetZoneConfig { .. }
                    | PlayerCommand::PlaceStandaloneFurniture { .. } => peer.inputs.after_map = true,
                    _ => {
                        peer.inputs.after_map = true;
                        self.town_dirty = true;
                    }
                }
            }
            match msg {
                PeerInbound::Connected {
                    stream_tx,
                    catalog,
                    player_name,
                    town_name,
                    kingdom_idx,
                } => {
                    let Some((kingdom, profile)) = KingdomKind::resolve(kingdom_idx, world.resources.vanilla.as_deref()) else {
                        let _ = stream_tx.send(ServerPacket::Kicked(lang::tr("net.server.royal_number_entered_room_invalid").into()));
                        continue;
                    };
                    if !world.mp_settings.allow_remote_connections {
                        let _ = stream_tx.send(ServerPacket::Kicked(lang::tr("net.server.owner_currently_opening_allow_remote").into()));
                        continue;
                    }
                    if let Err(reason) = catalog.check(&world.resources, &world.crops) {
                        let _ = stream_tx.send(ServerPacket::Kicked(lang::trf("net.server.online_verification_passed", &[format_args!("{reason}")])));
                        continue;
                    }
                    let Some(pid) = world.add_remote_player(player_name, town_name, kingdom, profile) else {
                        let _ = stream_tx.send(ServerPacket::Kicked(lang::tr("net.server.rooms_full").into()));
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
                        self.last_citizen_count = world.citizens.len();
                        self.last_journal = world.towns.each_ref().map(journal_cursor);
                    } else {
                        self.broadcast_domain(world);
                    }
                    let snap = build_full_snapshot(world);
                    let _ = stream_tx.send(ServerPacket::WorldSnapshot(Box::new(snap)));
                    //补发档案只发给原城镇的连接，不经过广播，也不重复触发队伍离场。
                    if let Some(crew) = world.remote_crew(pid)
                        && stream_tx.send(ServerPacket::ExportedCrew(Ok(crew.clone()))).is_err() {
                        log::warn!("{}", lang::trf("net.server.client_expedition_files_failed_reissued", &[format_args!("{pid}")]));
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
                            frames: VecDeque::new(),
                            inputs: inputs::Inputs::default(),
                            events: Vec::new(),
                        },
                    );
                }
                PeerInbound::Packet { player_id, packet } => match packet {
                    ClientPacket::ExportCrew { citizens, items } => {
                        self.town_dirty = true;
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = sh_sim::reembark::prepare_crew(world, player_id, &citizens, items);
                            if peer.tx_out.send(ServerPacket::ExportedCrew(result)).is_err() {
                                log::warn!("{}", lang::trf("net.server.client_expedition_failed", &[format_args!("{player_id}")]));
                                self.disconnect_peer(world, player_id);
                            }
                        }
                    }
                    ClientPacket::Command(_, sh_sim::PlayerCommand::PlaceGuestCamp { cell, loadout_key, members, turns }) => {
                        if let Some(peer) = self.peers.get(&player_id)
                            && let Err(reason) = world.place_guest_camp(player_id, glam::IVec3::from_array(cell), &loadout_key, members, turns)
                            && peer.tx_out.send(ServerPacket::CampDeclined(reason.into())).is_err()
                        {
                            log::warn!("{}", lang::trf("net.server.could_initialise_bonobo_sending_reason", &[format_args!("{player_id}")]));
                        }
                    }
                    ClientPacket::Command(_, sh_sim::PlayerCommand::PromoteCitizen { citizen_id, request }) => {
                        let result = world.request_promotion(player_id, citizen_id, request);
                        if let Err(reason) = result && let Some(peer) = self.peers.get(&player_id) {
                            let _ = peer.tx_out.send(ServerPacket::PromotionDeclined { citizen_id, reason });
                        }
                    }
                    ClientPacket::Command(seq, PlayerCommand::PlaceStandaloneFurniture { uri, cell, yaw, instant, source }) => {
                        if let Some(peer) = self.peers.get_mut(&player_id) {
                            let placed = world.submit_placement(player_id, uri, glam::IVec3::from_array(cell), yaw, instant, source);
                            peer.inputs.placements.push((seq, placed));
                        }
                    }
                    ClientPacket::Command(seq, PlayerCommand::MovePlant { node_id, cell, yaw }) => {
                        if let Some(peer) = self.peers.get_mut(&player_id) {
                            let placed = world.move_plant(player_id, node_id, glam::IVec3::from_array(cell), yaw);
                            peer.inputs.placements.push((seq, placed));
                        }
                    }
                    ClientPacket::Command(seq, PlayerCommand::FurnitureControl { furniture_id, op: 1 | 5, cell, yaw, .. }) => {
                        if let Some(peer) = self.peers.get_mut(&player_id) {
                            let placed = world.move_furniture(player_id, furniture_id, glam::IVec3::from_array(cell), yaw);
                            peer.inputs.placements.push((seq, placed));
                        }
                    }
                    ClientPacket::Command(_, sh_sim::PlayerCommand::PlaceBlueprint { replace, bp, origin, mode }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.submit_blueprint(player_id, replace, &bp.into_compiled(), glam::IVec3::from_array(origin), mode);
                            let _ = peer.tx_out.send(ServerPacket::BlueprintPlaced(result.map_err(str::to_owned)));
                        }
                    }
                    ClientPacket::Command(_, sh_sim::PlayerCommand::StartBuildingConstruction { site_id, auto_queue }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.start_building_construction(player_id, site_id, auto_queue);
                            let _ = peer.tx_out.send(ServerPacket::BlueprintPlaced(result.map_err(str::to_owned)));
                        }
                    }
                    //工地编号由房主复核，实际排单结果只发给本次请求的玩家。
                    ClientPacket::Command(_, sh_sim::PlayerCommand::BuildingControl { site_id, op: op @ (2 | 3) }) => {
                        if let Some(peer) = self.peers.get(&player_id) {
                            let result = world.restock_building(player_id, site_id, op == 3);
                            if peer.tx_out.send(ServerPacket::BuildingRestocked { site_id, result }).is_err() {
                                log::warn!("{}", lang::trf("net.server.client_site_could_close_temporary", &[format_args!("{player_id}"), format_args!("{site_id}")]));
                                self.disconnect_peer(world, player_id);
                            }
                        }
                    }
                    ClientPacket::Command(_, cmd) => {
                        world.apply_player_command(player_id, cmd);
                    }
                    ClientPacket::FrameSeen { tick, focus, walk } => {
                        //确认最新画面时一起释放在收发端合并掉的旧帧。用实际画面往返计时。
                        if let Some(peer) = self.peers.get_mut(&player_id)
                            && let Some(i) = peer.frames.iter().position(|&(sent, _)| sent == tick)
                            && let Some(player) = world.players.iter_mut().find(|p| p.player_id == player_id)
                        {
                            let elapsed = peer.frames[i].1.elapsed().as_millis();
                            peer.frames.drain(..=i);
                            player.rtt_ms = elapsed.clamp(1, u16::MAX as u128) as u16;
                            let camera = Vec3::from_array(focus);
                            if camera.is_finite() { peer.camera_focus = camera; }
                            //客机只能更新自己的幽灵，未落营和越界的姿态不转发。
                            self.walkers[player_id as usize] = walk.filter(|pose| {
                                let feet = Vec3::from_array(pose.feet);
                                let cell = feet.floor().as_ivec3();
                                player.is_camp_placed && pose.yaw.is_finite() && feet.is_finite()
                                    && world.terrain.in_bounds(cell.x, cell.y, cell.z)
                            });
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

        //队令和工单直接回传。地形或人口同时变化时，等本轮地图、名册和经营同步完再撤销预览。
        if command_received && !self.peers.is_empty() {
            for (i, changed) in orders_changed.into_iter().enumerate() {
                if !changed { continue; }
                let town = &world.towns[i];
                let packet = ServerPacket::Orders {
                    owner: town.owner,
                    parties: Box::new(town.parties.clone()),
                    orders: Box::new(town.orders.clone()),
                };
                self.send_shared(world, packet);
            }
            let map_ready = self.last_citizen_count == world.citizens.len() && world.pending_net_voxel_diffs.is_empty();
            if map_ready && world.rev_world_state != self.last_domain_rev && self.peers.values().any(|p| p.inputs.after_map) {
                self.broadcast_domain(world);
            }
            self.confirm_inputs(world, map_ready);
        }
        //清退已被房主移出的玩家。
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
                let _ = peer.tx_out.send(ServerPacket::Kicked(lang::tr("net.server.ve_moved_out_room_owner").into()));
            }
        }
    }

    //模拟与模组提交后再累计可见事件，按网络频率广播增量。
    pub fn broadcast(&mut self, world: &mut GameWorld, dt: f32) {
        if !self.running { return; }
        let mut dead_peers = Vec::new();
        for (&pid, peer) in &mut self.peers {
            //聊天不等下一次画面刷新，已在入房快照中的记录不再发送。
            if let Some(last) = world.chat_log.last().filter(|m| m.id > peer.last_chat_id) {
                let first = world.chat_log.partition_point(|m| m.id <= peer.last_chat_id);
                if peer.tx_out.send(ServerPacket::Chat(world.chat_log[first..].to_vec())).is_err() {
                    dead_peers.push(pid);
                    continue;
                }
                peer.last_chat_id = last.id;
            }
            peer.events.extend(world.events.iter().copied().filter(|e| {
                e.position().is_none_or(|pos| pos.distance_squared(peer.camera_focus) <= 160.0 * 160.0)
            }));
        }
        for pid in dead_peers { self.disconnect_peer(world, pid); }

        //按实际时间广播姿态，暂停和加速都不改变网络节拍。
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

            let refresh_roster = self.last_citizen_count != world.citizens.len() || self.server_tick % 20 == 0
                || self.peers.values().any(|p| p.events.iter().any(|e| matches!(e,
                    sh_sim::SimEvent::CitizenPromoted { .. } | sh_sim::SimEvent::TownTierUp { .. }
                    | sh_sim::SimEvent::HearthBlessed { .. })));
            if self.town_dirty || refresh_roster || self.server_tick % 5 == 0 {
                self.broadcast_towns(world, refresh_roster);
                self.town_dirty = false;
            }
            let season_idx = world.season as u8;
            let mut dead_peers = Vec::new();
            for (&pid, peer) in &mut self.peers {
                //每条连接至多保留三帧未确认画面。慢客机仍按顺序接收地形、事件和指令回执。
                let updates = TickUpdates {
                    events: std::mem::take(&mut peer.events),
                    voxel_diffs: voxel_diffs.clone(),
                };
                if peer.frames.len() >= 3 {
                    if let Some(packet) = updates.into_packet() && peer.tx_out.send(packet).is_err() {
                        dead_peers.push(pid);
                    }
                    continue;
                }
                //同步本人居民及镜头周围的其他居民。
                let focus = peer.camera_focus;
                let poses: Vec<CompactCitizenPose> = world
                    .citizens
                    .iter()
                    .filter(|c| c.pos.distance_squared(focus) <= 160.0 * 160.0 || c.owner == pid)
                    .map(|c| CompactCitizenPose::from_citizen(c, world.resources.max_guts()))
                    .collect();

                let delta = TickDeltaPacket {
                    weather_events: world.weather_events,
                    tick_count: world.tick_count,
                    server_tick: self.server_tick,
                    sim_time: world.sim_time,
                    updates,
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
                    players: world.players.clone(),
                    walkers: self.walkers,
                    poses,
                    hostiles: world.hostiles.clone(),
                    projectiles: world.projectiles.clone(),
                    wild_critters: world.wild_critters.clone(),
                    travelers: world.travelers.clone(),
                    livestock: world.livestock.clone(),
                    signal_pings: world.signal_pings.clone(),
                };
                if peer.tx_out.send(ServerPacket::TickDelta(Box::new(delta))).is_err() {
                    dead_peers.push(pid);
                } else {
                    peer.frames.push_back((self.server_tick, Instant::now()));
                }
            }
            for pid in dead_peers {
                self.disconnect_peer(world, pid);
            }
            //少数预约和计时只改变内部状态，跟随定期名册更新补发差异。
            if !self.peers.is_empty() && (world.rev_world_state != self.last_domain_rev || self.server_tick % 20 == 0) {
                self.broadcast_domain(world);
            }
            self.confirm_inputs(world, true);
        }
    }

    //经营数据每半秒同步，客机下令、增减居民或晋升时提前到下一帧。
    fn broadcast_towns(&mut self, world: &mut GameWorld, refresh_roster: bool) {
        let mut reuse_journal = 0;
        let towns = world.players.iter().map(|p| {
            let i = p.player_id as usize;
            let cursor = journal_cursor(&world.towns[i]);
            let mut town = world.towns[i].clone();
            if cursor.is_some() && self.last_journal[i] == cursor {
                reuse_journal |= 1 << i;
                town.journal.clear();
            }
            self.last_journal[i] = cursor;
            town
        }).collect();
        self.last_citizen_count = world.citizens.len();
        let citizen_roster = refresh_roster.then(|| world.citizens.iter()
            .map(|c| NetCitizenMeta::from_citizen(c, world.resources.max_guts())).collect());
        self.send_shared(world, ServerPacket::TownSync(Box::new(TownSyncPacket {
            towns, reuse_journal, citizen_roster,
            town_progression: world.town_progression.clone(),
            mp_settings: world.mp_settings.clone(),
            enemy_camps: world.enemy_camps.clone(),
            campaigns: world.campaigns.clone(),
            bulletins: world.bulletins.clone(),
            traders: world.traders.clone(),
            pending_trades: world.pending_trades.clone(),
        })));
    }

    //已连入的客机共享同一份基准。没有数据变化时不发包。
    fn broadcast_domain(&mut self, world: &mut GameWorld) {
        let Some(previous) = &mut self.sent_domain else { return };
        self.last_domain_rev = world.rev_world_state;
        let Some(changes) = previous.take_changes(world) else { return };
        self.send_shared(world, ServerPacket::WorldDomainSync {
            rev: world.rev_world_state,
            changes: Box::new(changes),
        });
    }

    //同一批数据只序列化、压缩一次。
    fn send_shared(&mut self, world: &mut GameWorld, packet: ServerPacket) {
        let update = Broadcast::new(packet);
        let disconnected: Vec<_> = self.peers.iter().filter_map(|(&id, p)| {
            p.tx_out.broadcast(&update).is_err().then_some(id)
        }).collect();
        for id in disconnected { self.disconnect_peer(world, id); }
    }

    //移除连接并在城镇列表更新在线状态。
    fn disconnect_peer(&mut self, world: &mut GameWorld, pid: PlayerId) {
        self.peers.remove(&pid);
        self.walkers[pid as usize] = None;
        if let Some(p) = world.players.iter_mut().find(|p| p.player_id == pid) {
            p.online = false;
            let name = p.display_name.clone();
            world.push_chat(0, lang::trf("net.server.disconnected", &[format_args!("{name}")]));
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
            log::warn!("{}", lang::trf("net.server.cannot_create_online_delivery_channel", &[format_args!("{err}")]));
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
                log::warn!("{}", lang::trf("net.server.failed_read_line_entry_request", &[format_args!("{err}")]));
                let reason = match err.kind() {
                    ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset => return,
                    ErrorKind::TimedOut | ErrorKind::WouldBlock => lang::tr("net.server.owner_waiting_request_stay_late"),
                    _ => lang::tr("net.server.owner_unable_resolve_request_please"),
                };
                let _ = tx_out.send(ServerPacket::Kicked(reason.into()));
                return;
            }
        };
        let ClientPacket::Hello { protocol_version, catalog, player_name, town_name, kingdom_idx } = request else {
            let _ = tx_out.send(ServerPacket::Kicked(lang::tr("net.server.online_first_pack_request").into()));
            return;
        };
        let _ = read_stream.set_read_timeout(None);
        if protocol_version != NET_PROTOCOL_VERSION {
            let _ = tx_out.send(ServerPacket::Kicked(lang::trf("net.server.s_consistent_online_protocol_owner", &[format_args!("{NET_PROTOCOL_VERSION}"), format_args!("{protocol_version}")])));
            return;
        }
        log::info!("{}", lang::tr("net.server.line_house_entry_requests_validation"));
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
        log::info!("{}", lang::trf("net.server.allowed_players_joining_sending_initial", &[format_args!("{assigned_pid}")]));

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

//城镇日记只在末页追加，新的一天会换页并淘汰最早一页。
fn journal_cursor(town: &sh_sim::TownState) -> Option<(u32, usize)> {
    town.journal.last().map(|page| (page.day, page.entries.len()))
}

//打包新玩家进房所需的初始种子和全量快照。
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
        map_options: world.map_options.clone(),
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
