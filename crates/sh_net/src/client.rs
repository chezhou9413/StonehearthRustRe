use sh_assets::i18n as lang;
mod connection;
mod inputs;
pub use connection::{PendingConnection, ReadyConnection};
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use glam::{IVec3, Vec3};
use sh_assets::defs::{CropCatalog, ResourceCatalog};
use sh_sim::{
    AnimState, Citizen, CitizenGender, ConnectionState, EmbarkConfig,
    GameWorld, PlayerCommand, PlayerId,
};

use crate::protocol::{
    AnimalUpdate, ClientPacket, NET_PROTOCOL_VERSION, NetCitizenMeta, ServerPacket, TickDeltaPacket,
    TickUpdates, TownSyncPacket, WorldSnapshotPacket, read_server_packet, write_packet,
};



//客机接收房主或独立服务端的权威状态。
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
    pub furniture_results: std::collections::VecDeque<(u64, sh_sim::installation::PlacementResult)>,
    pub rejected_promotion: Option<(u32, String)>,
    pub rejected_camp: Option<String>,
    pub exported_crew: Option<Result<sh_sim::ReEmbarkCrew, String>>,
    pub recovered_crew: Option<sh_sim::ReEmbarkCrew>,
    tx_out: Sender<ClientPacket>,
    inputs: inputs::Inputs,
    rx_in: Receiver<ServerPacket>,
    animations: sh_sim::nav::FastIdMap<crate::protocol::Animation>,
    //公共名册紧随其后的画面带有各自的命中事件，应用画面时再一起替换。
    hostile_roster: Option<ironvoxel::ecs::Dense<sh_sim::HostileUnit>>,
    animal_roster: Option<(Vec<sh_sim::WildCritter>, Vec<sh_sim::LivestockAnimal>)>,
    latest_tick: Arc<AtomicU32>,
    last_focus: Option<Vec3>,
}

impl RemoteClientSession {
    //主界面确认仍要加入后才发送握手包。
    pub fn connect(
        ready: ReadyConnection,
        player_name: String,
        town_name: String,
        kingdom_idx: u8,
        catalog: crate::SessionCatalog,
    ) -> Result<Self, String> {
        let ReadyConnection { server: server_addr, stream, .. } = ready;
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
            kingdom_idx,
        });

        let failures = tx_in.clone();
        thread::spawn(move || {
            while let Ok(pkt) = rx_out.recv() {
                if let Err(err) = write_packet(&mut write_stream, &pkt) {
                    let stage = if matches!(pkt, ClientPacket::Hello { .. }) { lang::tr("net.client.request_admission") } else { lang::tr("net.client.online_data") };
                    let _ = failures.send(ServerPacket::Kicked(lang::trf("net.client.send_failed", &[format_args!("{stage}"), format_args!("{err}")])));
                    break;
                }
                if matches!(pkt, ClientPacket::Disconnect) {
                    break;
                }
            }
            let _ = write_stream.shutdown(std::net::Shutdown::Both);
        });

        let latest_tick = Arc::new(AtomicU32::new(0));
        let latest = latest_tick.clone();
        thread::spawn(move || {
            let mut stage = lang::tr("net.client.waiting_owner_s_confirmation");
            loop {
                match read_server_packet(&mut read_stream) {
                    Ok(pkt) => {
                        match &pkt {
                            ServerPacket::Welcome { .. } => stage = lang::tr("net.client.receive_initial_maps"),
                            ServerPacket::WorldSnapshot(_) => stage = lang::tr("net.client.sync_world"),
                            ServerPacket::TickDelta(delta) => latest.store(delta.server_tick, Ordering::Relaxed),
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
                            lang::trf("net.client.see_host_online_log", &[format_args!("{stage}")])
                        } else {
                            lang::trf("net.client.failed", &[format_args!("{stage}"), format_args!("{err}")])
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
            furniture_results: Default::default(),
            rejected_promotion: None,
            rejected_camp: None,
            exported_crew: None,
            recovered_crew: None,
            tx_out,
            inputs: inputs::Inputs::default(),
            rx_in,
            animations: Default::default(),
            hostile_roster: None,
            animal_roster: None,
            latest_tick,
            last_focus: None,
        })
    }

    //向模拟服务器请求本人的远征档案，重复点击共用在途请求。
    pub fn export_crew(&mut self, citizens: Vec<u32>, items: Vec<sh_sim::ReEmbarkItem>) {
        if self.crew_pending { return; }
        if self.state != ConnectionState::Connected {
            self.exported_crew = Some(Err(lang::tr("net.client.connection_owner_severed_please_reconnect").into()));
            return;
        }
        match self.tx_out.send(ClientPacket::ExportCrew { citizens, items }) {
            Ok(()) => self.crew_pending = true,
            Err(_) => self.exported_crew = Some(Err(lang::tr("net.client.connection_server_closed").into())),
        }
    }

    //只有发送成功才能进入等待补单回执的状态。
    pub fn request_restock(&mut self, site_id: u32, op: u8) -> Result<(), String> {
        self.send_command(PlayerCommand::BuildingControl { site_id, op }).map(|_| ())
    }

    //主动退出后不再处理连接中残留的包。
    pub fn disconnect(&mut self) {
        let _ = self.tx_out.send(ClientPacket::Disconnect);
        self.inputs = inputs::Inputs::default();
        self.state = ConnectionState::Disconnected;
    }

    //先恢复权威状态，再保留晚于回执的本地选择。
    pub fn poll(
        &mut self,
        world: &mut GameWorld,
        dt: f32,
        camera_target: Vec3,
        walk: Option<crate::protocol::WalkPose>,
        resources: &Arc<ResourceCatalog>,
        crops: &Arc<CropCatalog>,
    ) -> Option<GameWorld> {
        if self.state == ConnectionState::Disconnected {
            return None;
        }
        world.advance_remote_reactions(dt);
        let mut rebuilt_world = None;

        let mut frame_seen = None;
        let mut controls_changed = false;
        while let Ok(pkt) = self.rx_in.try_recv() {
            let Some(pkt) = pkt.for_latest_tick(self.latest_tick.load(Ordering::Relaxed)) else { continue };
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
                            self.last_error = Some(lang::trf("net.client.line_snapshot", &[format_args!("{reason}")]));
                            self.disconnect();
                            break;
                        }
                    };
                    world.viewer = self.local_player_id;
                    self.animations.clear();
                    rebuilt_world = Some(world);
                }
                ServerPacket::InputReceipt(receipt) => {
                    self.accept_input(rebuilt_world.as_mut().unwrap_or(&mut *world), receipt);
                    controls_changed = true;
                }
                ServerPacket::Chat(messages) => {
                    let log = &mut rebuilt_world.as_mut().unwrap_or(&mut *world).chat_log;
                    log.extend(messages);
                    let excess = log.len().saturating_sub(sh_sim::multiplayer::MAX_CHAT_HISTORY_SIZE);
                    log.drain(..excess);
                }
                ServerPacket::Orders { owner, parties, orders } => {
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    //即时队令可能先于下一个玩家名册到达。
                    target.ensure_town(owner);
                    let town = target.town_mut(owner);
                    town.parties = *parties;
                    town.orders = *orders;
                }
                ServerPacket::HostileRoster(units) => self.hostile_roster = Some(units),
                ServerPacket::AnimalRoster(wild, herd) => self.animal_roster = Some((wild, herd)),
                ServerPacket::TownSync(towns) => {
                    controls_changed = true;
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    if let Err(reason) = self.apply_towns(target, *towns) {
                        self.last_error = Some(reason.into());
                        self.disconnect();
                        break;
                    }
                }
                ServerPacket::Players(players) => {
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    if let Some(last) = players.iter().map(|p| p.player_id).max() { target.ensure_town(last); }
                    target.players = players;
                    if let Some(host) = target.players.iter().find(|p| p.is_host) {
                        target.town_name.clone_from(&host.town_name);
                        target.camp_center = Vec3::from(host.camp_center);
                    }
                }
                ServerPacket::Idle { tick, walkers, rtt_ms } => {
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    target.walkers = walkers;
                    self.update_rtt(target, &rtt_ms);
                    frame_seen = Some(tick);
                }
                ServerPacket::TickUpdates(updates) => {
                    if let Err(reason) = self.apply_updates(rebuilt_world.as_mut().unwrap_or(&mut *world), *updates) {
                        self.last_error = Some(reason);
                        self.disconnect();
                        break;
                    }
                }
                ServerPacket::TickDelta(delta) => {
                    controls_changed = true;
                    let target = rebuilt_world.as_mut().unwrap_or(&mut *world);
                    frame_seen = Some(delta.server_tick);
                    if let Err(reason) = self.apply_tick_delta(target, *delta) {
                        self.last_error = Some(reason);
                        self.disconnect();
                        break;
                    }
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
                ServerPacket::Kicked(reason) => {
                    if self.crew_pending {
                        self.crew_pending = false;
                        self.exported_crew = Some(Err(lang::tr("net.client.want_stay_owner_during_stay").into()));
                    }
                    self.last_error = Some(reason);
                    self.inputs = inputs::Inputs::default();
                    self.state = ConnectionState::Disconnected;
                    break;
                }
            }
        }

        //确认最新画面。镜头中心只在移动时交给房主裁剪附近实体。
        if let Some(tick) = frame_seen && self.state == ConnectionState::Connected {
            let focus = (self.last_focus != Some(camera_target)).then(|| camera_target.to_array());
            self.last_focus = Some(camera_target);
            let _ = self.tx_out.send(ClientPacket::FrameSeen { tick, focus, walk });
        }
        if controls_changed {
            self.inputs.replay(rebuilt_world.as_mut().unwrap_or(world));
        }
        rebuilt_world
    }

    //延迟独立于城镇资料，按玩家编号匹配重连后的房间成员。
    fn update_rtt(&mut self, world: &mut GameWorld, rtt: &[u16]) {
        for player in &mut world.players {
            if let Some(&ms) = rtt.get(player.player_id as usize) { player.rtt_ms = ms; }
        }
        if let Some(&ms) = rtt.get(self.local_player_id as usize) { self.rtt_ms = ms; }
    }

    //只有房间实际使用的城镇会收到更新，复用未变动的日记。
    fn apply_towns(&mut self, world: &mut GameWorld, d: TownSyncPacket) -> Result<(), &'static str> {
        for mut town in d.towns {
            let owner = town.owner;
            let previous = world.towns.get_mut(owner as usize).ok_or(lang::tr("net.client.online_updated_town_number_invalid"))?;
            town.story.visits.sync_dragon_gate(&previous.story.visits, &mut world.terrain);
            if owner == world.viewer && !previous.same_scouting(&town) { world.spatial.layout.sight += 1; }
            town.journal = std::mem::take(&mut previous.journal);
            *previous = town;
        }
        world.sync_remote_camp_layouts(&d.enemy_camps, &d.campaigns);
        world.enemy_camps = d.enemy_camps;
        world.campaigns = d.campaigns;
        world.traders = d.traders;
        if let Some(roster) = d.citizen_roster {
            self.apply_citizen_roster(world, roster, d.complete_roster);
        }
        Ok(())
    }

    //按发送顺序应用一次性变更，跳过旧画面时也不能遗漏。
    fn apply_updates(&mut self, world: &mut GameWorld, updates: TickUpdates) -> Result<(), String> {
        crate::protocol::terrain::apply(world, &updates.voxel_diffs)?;
        if let Some(date) = updates.date { date.apply(world); }
        if let Some(weather) = updates.weather { world.weather_events = (*weather).into(); }
        if let Some(town) = updates.town {
            if let Some(list) = town.bulletins { world.bulletins = list; }
            if let Some(offers) = town.trades { world.pending_trades = offers; }
            if let Some(update) = town.journal {
                use crate::protocol::JournalUpdate;
                let journal = &mut world.town_mut(self.local_player_id).journal;
                match update {
                    JournalUpdate::Replace(pages) => *journal = pages,
                    JournalUpdate::Append { day, from, entries } => {
                        let page = journal.last_mut().filter(|p| p.day == day && p.entries.len() == from)
                            .ok_or(lang::tr("net.protocol.invalid_journal"))?;
                        page.entries.extend(entries);
                    }
                }
            }
            for (id, page) in town.pages {
                if let Some(i) = world.citizens.index_of(id) { world.citizens[i].journal.latest = page; }
            }
            if let Some(settings) = town.settings { world.mp_settings = settings; }
            if let Some(city) = town.progression { world.town_progression = city; }
        }
        self.animations.extend(updates.animations);
        for pose in updates.citizens {
            if let Some(i) = world.citizens.index_of(pose.id) {
                let c = &mut world.citizens[i];
                c.path.clear();
                c.path.extend(pose.path);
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
                c.bubble = pose.bubble;
                c.conversation = pose.conversation;
                c.hp = pose.hp;
                c.teleport_day = pose.teleport_day;
                crate::protocol::NetCare::apply(pose.care, c, world.resources.max_guts());
            }
        }
        world.events.extend(updates.events);
        Ok(())
    }

    //先接住旧快照中的飞行命中目标，再替换本轮的单位与事件。
    fn apply_tick_delta(&mut self, world: &mut GameWorld, d: TickDeltaPacket) -> Result<(), String> {
        let elapsed = d.tick_count.saturating_sub(world.tick_count) as f32 * sh_sim::calendar::FIXED_TICK_DT;
        let hostiles = d.hostiles.apply(&mut world.hostiles, elapsed, &mut self.hostile_roster)?;
        match d.animals {
            AnimalUpdate::Roster => {
                let (wild, herd) = self.animal_roster.take().ok_or(lang::tr("net.protocol.missing_roster"))?;
                world.replace_remote_creatures(hostiles, wild, &d.updates.events);
                world.livestock = herd;
            }
            AnimalUpdate::Motion(poses) => {
                let wild = std::mem::take(&mut world.wild_critters);
                world.replace_remote_creatures(hostiles, wild, &d.updates.events);
                let wild = world.wild_critters.iter_mut().map(|a| (&mut a.pos, &mut a.yaw, &mut a.anim_time, &mut a.moving));
                let herd = world.livestock.iter_mut().map(|a| (&mut a.pos, &mut a.yaw, &mut a.anim_time, &mut a.moving));
                let mut poses = poses.into_iter().peekable();
                for (i, (pos, yaw, time, moving)) in wild.chain(herd).enumerate() {
                    let Some((_, (p, angle, active), t)) = poses.next_if(|row| row.0 == i) else {
                        *time += elapsed;
                        continue;
                    };
                    *pos = p.map(|v| v as f32 / 16.0);
                    *yaw = angle as f32 / 255.0 * std::f32::consts::TAU;
                    *time = t;
                    *moving = active;
                }
            }
        }
        self.apply_updates(world, d.updates)?;
        world.sim_time = d.sim_time;
        world.tick_count = d.tick_count;
        world.is_camp_placed = d.is_camp_placed;
        world.calendar.set_hour(d.calendar_hour);
        world.paused = d.paused;
        world.time_scale = d.time_scale;
        world.gold = d.gold;
        world.walkers = d.walkers;
        self.update_rtt(world, &d.rtt_ms);
        world.projectiles = d.projectiles;
        world.fireballs = d.fireballs;
        world.orbit = d.orbit;
        world.travelers = d.travelers;
        world.signal_pings = d.signal_pings;

        //任务切换已随可靠变更应用，进度条只读取本帧对应的数值。
        for (id, value) in d.progress {
            if let Some(i) = world.citizens.index_of(id)
                && let Some(progress) = crate::protocol::activity_progress(&mut world.citizens[i].task) {
                *progress = value;
            }
        }

        //位置始终取最新帧，连续动作使用最近一次可靠送达的起手时刻。
        for pose in d.poses {
            let id = pose.0;
            if let Some(i) = world.citizens.index_of(id) {
                let c = &mut world.citizens[i];
                c.pos = pose.pos();
                c.yaw = pose.yaw();
                if let Some(&anchor) = self.animations.get(&id) {
                    let time = anchor.at(d.tick_count);
                    let state = AnimState::from_u8(anchor.state);
                    c.set_anim(state, c.anim_state == state && time + 0.016 < c.anim_time);
                    c.anim_time = time;
                }
                c.prev_anim_time += elapsed;
                c.anim_blend = (c.anim_blend + elapsed / 0.14).min(1.0);
            }
        }
        Ok(())
    }

    //只有完整名册才能移除居民。分组校正复用已有的编号索引。
    fn apply_citizen_roster(&mut self, world: &mut GameWorld, roster: Vec<NetCitizenMeta>, complete: bool) {
        if complete {
            let ids = roster.iter().map(|c| c.id).collect::<std::collections::HashSet<_>>();
            self.animations.retain(|id, _| ids.contains(id));
            world.citizens.retain(|c| ids.contains(&c.id));
        }
        for meta in roster {
            let Some(i) = world.citizens.index_of(meta.id) else {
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
            c.gender = if meta.female { CitizenGender::Female } else { CitizenGender::Male };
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
            c.job_xp_history = meta.job_xp_history.clone();
            c.allowed_jobs = meta.allowed_jobs.clone();
            c.gear = meta.gear;
            if c.traits != meta.traits || c.extra_traits != meta.extra_traits {
                c.trait_effects = sh_sim::entity::TraitEffects::collect(&world.resources, &meta.traits, &meta.extra_traits);
                c.traits = meta.traits;
                c.extra_traits = meta.extra_traits;
            }
            c.thoughts = meta.thoughts;
            if c.owner != self.local_player_id { c.journal.latest = None; }
            c.task = meta.task;
            c.path.clear();
            c.path.extend(meta.path);
            c.promotion_order = meta.promotion_order;
            c.social_satisfaction = meta.social_satisfaction;
            c.morale_target = meta.morale_target;
            //饱食、心情和困意随名册校正，不占用每次移动的带宽。
            c.food_energy = meta.food_energy;
            c.happiness = meta.happiness;
            c.sleepiness = meta.sleepiness;
            c.move_speed = meta.move_speed;
            c.appearance_id = meta.appearance_id;
            c.golem = meta.golem;
            c.preferences = meta.preferences;
            c.last_appeal_score = meta.last_appeal_score;
            c.buffs = meta.buffs;
            c.backpack = meta.backpack;
            c.craft_pack = meta.craft_pack;
            c.fertilizer_bags = meta.fertilizer_bags;
            c.haul_stops = meta.haul_stops;
            c.work_orders = meta.work_orders;
            c.avoid_taming = meta.avoid_taming;
            c.avoid_training = meta.avoid_training;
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
pub fn apply_world_snapshot(
    mut snap: WorldSnapshotPacket,
    resources: Arc<ResourceCatalog>,
    crops: Arc<CropCatalog>,
) -> Result<GameWorld, String> {
    if !GameWorld::valid_town_slots(&snap.towns, &snap.players) {
        return Err(lang::tr("net.client.online_updated_town_number_invalid").into());
    }
    let cfg = EmbarkConfig::from_snapshot(snap.world_seed, snap.town_name, snap.landing_norm, snap.map_options,
        snap.kingdom_idx, snap.biome_idx, snap.game_mode_idx, snap.date.season as u8, &resources)?;

    snap.domain.restore_completed_voxels(snap.completed_voxels).map_err(lang::tr)?;
    let mut world = GameWorld::new_empty_for_load(&cfg, resources, crops, &snap.domain)?;
    world.sim_time = snap.sim_time;
    world.tick_count = snap.tick_count;
    world.gold = snap.gold;
    world.is_camp_placed = snap.is_camp_placed;
    snap.date.apply(&mut world);
    world.calendar.set_hour(snap.calendar_hour);
    world.paused = snap.paused;
    world.time_scale = snap.time_scale;
    world.mp_settings = snap.mp_settings;
    world.players = snap.players;
    if let Some(host) = world.players.iter().find(|p| p.is_host) {
        world.camp_center = glam::Vec3::from(host.camp_center);
    }
    world.hostiles = snap.hostiles;
    world.projectiles = snap.projectiles;
    world.fireballs = snap.fireballs;
    world.orbit = snap.orbit;
    world.enemy_camps = snap.enemy_camps;
    world.campaigns = snap.campaigns;
    world.wild_critters = snap.wild_critters;
    world.travelers = snap.travelers;
    world.traders = snap.traders;
    world.weather_events = snap.weather.into();
    world.towns = snap.towns;
    world.resize_town_requests();
    world.town_progression = snap.town_progression;
    world.bulletins = snap.bulletins;
    world.chat_log = snap.chat_log;
    world.pending_trades = snap.pending_trades;

    crate::protocol::terrain::apply(&mut world, &snap.voxel_diffs)?;

    let rows = snap.citizens.iter().map(|m| citizen_from_meta(m, &world.resources)).collect();
    world.citizens = ironvoxel::ecs::Dense::from_rows(rows).map_err(|_| lang::tr("sim.save.invalid_expeditions").to_owned())?;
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
        job_xp_history: m.job_xp_history.clone(),
        allowed_jobs: m.allowed_jobs.clone(),
        work_orders: m.work_orders,
        avoid_taming: m.avoid_taming,
        avoid_training: m.avoid_training,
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
        path: m.path.iter().copied().collect(),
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
        fertilizer_bags: m.fertilizer_bags.clone(),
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
