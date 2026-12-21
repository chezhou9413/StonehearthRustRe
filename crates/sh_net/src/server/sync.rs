use super::*;
use glam::IVec3;
use sh_sim::{VoxelMaterial, WorldDomainSnapshot};

//每半秒轮换一组，常规名册仍在两秒内全部更新。
const ROSTER_PARTS: usize = 4;
const ALL_PARTS: u8 = (1 << ROSTER_PARTS) - 1;

//每条连接只保留一份待追赶状态。地图按格覆盖，经营和名册在恢复时直接读取最新值。
pub(super) struct Pending {
    pub(super) window: usize,
    pub(super) date: crate::protocol::NetDate,
    pub(super) weather: sh_sim::weather_events::WeatherView,
    pub(super) citizens: sh_sim::nav::FastIdMap<frame::LastCitizen>,
    pub(super) pose_tick: u64,
    pub(super) hostiles: Vec<frame::LastPose<crate::protocol::HostilePose>>,
    pub(super) last_hostiles: u32,
    pub(super) animals: Vec<frame::LastPose<crate::protocol::AnimalPose>>,
    pub(super) wild_count: usize,
    pub(super) last_animals: u32,
    pub(super) paused: bool,
    cells: HashMap<IVec3, VoxelMaterial>,
    pub(super) towns: bool,
    roster: u8,
    players: bool,
    pub(super) mail: mail::Mailbox,
}

impl Pending {
    //新客机先确认入房后第一帧，加载地图期间不连续推送模拟数据。
    pub(super) fn new(world: &GameWorld, tick: u32, mail: mail::Mailbox) -> Self {
        Self {
            date: crate::protocol::NetDate::capture(world), weather: world.weather_events.view(),
            window: 1, citizens: Default::default(), animals: Vec::new(), wild_count: 0, last_animals: 0, paused: false,
            pose_tick: world.tick_count, hostiles: world.hostiles.iter().map(frame::LastPose::hostile).collect(), last_hostiles: tick,
            cells: HashMap::new(), towns: false, roster: 0, players: false,
            mail,
        }
    }
}

//已收到相同增量的客机共用一个比较基准，只有部分连接停发时才分开。
pub(super) struct DomainGroup {
    pub(super) peers: PlayerSet,
    snapshot: WorldDomainSnapshot,
    revision: u64,
    dirty: bool,
}

impl DomainGroup {
    //新玩家使用自己的入房时刻作为起点。
    pub(super) fn new(pid: PlayerId, snapshot: WorldDomainSnapshot) -> Self {
        Self { peers: PlayerSet::single(pid), snapshot, revision: 0, dirty: true }
    }
}

impl HostNetworkServer {
    //一次确认覆盖前面的全部可靠状态。未确认窗口已满时不再向 TCP 追加过时数据。
    pub(super) fn sync_frame(&mut self, world: &mut GameWorld) {
        let mut ready = PlayerSet::default();
        let mut expired = Vec::new();
        for (&pid, peer) in &self.peers {
            if peer.frames.front().is_some_and(|(_, sent)| sent.elapsed() >= Duration::from_secs(90)) {
                log::warn!("联机玩家 {pid} 超过 90 秒未确认画面，连接已关闭");
                expired.push(pid);
            } else if peer.frames.len() < peer.pending.window {
                ready.insert(pid);
            }
        }
        for pid in expired { self.disconnect_peer(world, pid); }
        if self.peers.is_empty() {
            world.pending_net_voxel_diffs.clear();
            world.net_broadcast_active = false;
            return;
        }
        let terrain_changed = !world.pending_net_voxel_diffs.is_empty();
        self.sync_terrain(world, ready);
        self.sync_summary(world, ready);
        self.sync_domains(world, ready, terrain_changed);
        self.send_frames(world, ready);
        self.confirm_inputs(world, ready);
    }

    //同一轮水位变化只传最终结果。正常连接共用压缩包，停发连接只合并改过的格子。
    fn sync_terrain(&mut self, world: &mut GameWorld, ready: PlayerSet) {
        let mut changed = std::mem::take(&mut world.pending_net_voxel_diffs);
        changed.sort_by_key(|(p, _)| (p.y, p.z, p.x));
        changed.reverse();
        changed.dedup_by_key(|(p, _)| *p);
        let mut shared = PlayerSet::default();
        let mut catch_up = Vec::new();
        for (&pid, peer) in &mut self.peers {
            let cells = &mut peer.pending.cells;
            if !ready.contains(pid) {
                cells.extend(changed.iter().copied());
            } else if cells.is_empty() {
                shared.insert(pid);
            } else {
                cells.extend(changed.iter().copied());
                let mut merged: Vec<_> = cells.drain().collect();
                merged.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
                catch_up.push((pid, merged));
            }
        }
        if !shared.is_empty() && !changed.is_empty() {
            self.send_shared(world, shared, terrain_packet(world, &changed));
        }
        for (pid, cells) in catch_up {
            self.send_shared(world, PlayerSet::single(pid), terrain_packet(world, &cells));
        }
        changed.clear();
        world.pending_net_voxel_diffs = changed;
    }

    //延迟单独随画面更新，姓名、营地、库存和在线状态发生变化时才发送玩家资料。
    fn sync_summary(&mut self, world: &mut GameWorld, ready: PlayerSet) {
        for (old, player) in self.last_players.iter_mut().zip(&world.players) { old.rtt_ms = player.rtt_ms; }
        let players_changed = self.last_players != world.players;
        if players_changed { self.last_players.clone_from(&world.players); }
        let ids = world.citizens.iter().map(|c| c.id);
        let roster = if std::mem::take(&mut self.roster_dirty) || self.citizen_ids.iter().copied().ne(ids.clone()) {
            self.citizen_ids.clear();
            self.citizen_ids.extend(ids);
            ALL_PARTS
        } else if world.paused {
            //暂停时不随分组重复发送城镇资料，保留两秒一次的名册校正。
            if self.server_tick % 20 == 2 { ALL_PARTS } else { 0 }
        } else if self.server_tick % 5 == 2 {
            1 << ((self.server_tick as usize / 5) % ROSTER_PARTS)
        } else { 0 };
        let towns = std::mem::take(&mut self.town_dirty) || roster != 0;
        let mut summaries = PlayerSet::default();
        let mut batches = [PlayerSet::default(); 1 << ROSTER_PARTS];
        for (&pid, peer) in &mut self.peers {
            let p = &mut peer.pending;
            p.players |= players_changed;
            p.towns |= towns;
            p.roster |= roster;
            if !ready.contains(pid) { continue; }
            if std::mem::take(&mut p.players) { summaries.insert(pid); }
            if p.towns {
                batches[std::mem::take(&mut p.roster) as usize].insert(pid);
            }
        }
        if !summaries.is_empty() { self.send_shared(world, summaries, ServerPacket::Players(world.players.clone())); }
        for (parts, recipients) in batches.into_iter().enumerate() {
            if !recipients.is_empty() { self.sync_towns(world, recipients, parts as u8); }
        }
    }

    //公共包不携带日志，个人和本城的内容单独随可靠变更发送。
    fn sync_towns(&mut self, world: &mut GameWorld, recipients: PlayerSet, roster: u8) {
        let towns = world.players.iter().map(|p| {
            let i = p.player_id as usize;
            let town = &mut world.towns[i];
            let journal = std::mem::take(&mut town.journal);
            let copy = town.clone();
            town.journal = journal;
            copy
        }).collect();
        let citizen_roster = (roster != 0).then(|| world.citizens.iter().enumerate()
            .filter(|(i, _)| roster & (1 << (i % ROSTER_PARTS)) != 0)
            .map(|(_, c)| NetCitizenMeta::from_citizen(c, world.resources.max_guts())).collect());
        self.send_shared(world, recipients, ServerPacket::TownSync(Box::new(TownSyncPacket {
            towns, citizen_roster, complete_roster: roster == ALL_PARTS,
            enemy_camps: world.enemy_camps.clone(), campaigns: world.campaigns.clone(),
            traders: world.traders.clone(),
        })));
    }

    //落后者追赶时从它最后收到的列表直接比对当前世界，包含交换删除和期间新增的条目。
    fn sync_domains(&mut self, world: &mut GameWorld, ready: PlayerSet, terrain_changed: bool) {
        let force = self.server_tick % 20 == 0 || terrain_changed || self.domains.len() > 1
            || self.peers.iter().any(|(&pid, p)| ready.contains(pid) && p.inputs.after_map);
        let mut aligned: Option<DomainGroup> = None;
        let mut packets = Vec::new();
        for i in (0..self.domains.len()).rev() {
            let group = &mut self.domains[i];
            group.dirty |= force || group.revision != world.rev_world_state;
            let recipients = group.peers.intersection(ready);
            if !group.dirty || recipients.is_empty() { continue; }
            let mut current = if recipients == group.peers {
                self.domains.swap_remove(i)
            } else {
                group.peers.exclude(ready);
                DomainGroup { peers: recipients, snapshot: group.snapshot.change_baseline(), revision: group.revision, dirty: true }
            };
            if let Some(changes) = current.snapshot.take_changes(world) {
                packets.push((recipients, ServerPacket::WorldDomainSync {
                    rev: world.rev_world_state, changes: Box::new(changes),
                }));
            }
            if let Some(previous) = &mut aligned {
                previous.peers.extend(recipients);
            } else {
                current.revision = world.rev_world_state;
                current.dirty = false;
                aligned = Some(current);
            }
        }
        if let Some(group) = aligned { self.domains.push(group); }
        for (recipients, packet) in packets { self.send_shared(world, recipients, packet); }
    }
}

//地形与水量在同一时刻取值，确保矿区进度在相应地形之后应用。
fn terrain_packet(world: &GameWorld, cells: &[(IVec3, VoxelMaterial)]) -> ServerPacket {
    let voxel_diffs = cells.iter().map(|&(p, mat)| {
        let mass = if mat.is_water() { sh_sim::hydrology::stored_mass(world, p) } else { 0 };
        (p.to_array(), mat as u8, mass, world.terrain.landmark_color(p))
    }).collect();
    ServerPacket::TickUpdates(Box::new(TickUpdates { voxel_diffs, ..Default::default() }))
}
