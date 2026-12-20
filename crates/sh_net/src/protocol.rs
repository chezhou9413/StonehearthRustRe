use sh_assets::i18n as lang;
use std::io::{Read, Write};
use std::net::TcpStream;

use flate2::Compression;
use flate2::read::DeflateDecoder;
use flate2::write::DeflateEncoder;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_sim::{
    BulletinItem, CampaignState, ChatMessage, Citizen, CitizenRace, CombatProjectile,
    ConnectedPlayer, EnemyCamp, HostileUnit, JobId,
    LivestockAnimal, MapSignalPing, MultiplayerSettings, OutfitStyle, PlayerCommand,
    PlayerId, PlayerTradeOffer, TownProgression, TraderVisit, WildCritter,
};

//客户端与服务端在进入同一世界前核对协议。
pub const NET_PROTOCOL_VERSION: u32 = 18;
//常规姿态快照的发送间隔，以实际时间计。
pub const SNAPSHOT_SECS: f32 = 0.10;
const MAX_PACKET_BYTES: usize = 8 * 1024 * 1024;
const MAX_DECOMPRESSED_BYTES: u64 = 16 * 1024 * 1024;

//初次加入、低频名册和近处姿态共用伤员状态。健康居民无需反复发送空预约。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct NetCare {
    pub guts_ticks: u16,
    pub guts: f32,
    pub rescuer: Option<u32>,
    pub requested: bool,
    pub on_ground: bool,
    pub cooldown: f32,
    //安置后先同步仍穿戴的槽位，完整装备信息沿用低频名册。
    pub equipped_slots: u8,
}

impl NetCare {
    //保留小数意志值，临近康复时仍能区分等待与已起身状态。
    fn capture(c: &Citizen, max_guts: f32) -> Option<Self> {
        (c.is_incapacitated() || c.tonic_cd_hours > 0.0 || c.guts != max_guts).then(|| Self {
            guts_ticks: c.guts_ticks, guts: c.guts, rescuer: c.rescue_reserved_by,
            requested: c.rescue_requested, on_ground: c.recuperating_on_ground, cooldown: c.tonic_cd_hours,
            equipped_slots: c.gear.slots.iter().enumerate().fold(0, |mask, (i, item)| mask | (u8::from(item.is_some()) << i)),
        })
    }

    //移除状态的快照也要清掉上次的护理记录。
    pub(crate) fn apply(care: Option<Self>, c: &mut Citizen, max_guts: f32) {
        c.guts_ticks = care.map_or(0, |s| s.guts_ticks);
        c.guts = care.map_or(max_guts, |s| s.guts);
        c.rescue_reserved_by = care.and_then(|s| s.rescuer);
        c.rescue_requested = care.is_some_and(|s| s.requested);
        c.recuperating_on_ground = care.is_some_and(|s| s.on_ground);
        c.tonic_cd_hours = care.map_or(0.0, |s| s.cooldown);
        if let Some(state) = care.filter(|s| s.guts_ticks > 0) {
            let mut removed = false;
            for (index, slot) in c.gear.slots.iter_mut().enumerate() {
                if state.equipped_slots & (1 << index) == 0 && slot.take().is_some() {
                    if index == sh_sim::GearSlot::Torso as usize { c.outfit_style = OutfitStyle::JobDefault; }
                    removed = true;
                }
            }
            if removed { c.gear.sync_summary(); }
        }
    }
}

//高频姿态包同步手持实物、背包及会影响模型和工位演出的短动作。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactCitizenPose {
    pub id: u32,
    pub owner: PlayerId,
    pub x_q: i16,
    pub y_q: i16,
    pub z_q: i16,
    pub yaw_q: u8,
    pub anim_q: u8,
    //玩家切换过的箭袋随下一帧姿态反馈，无需重发全镇名册。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrows: Option<(sh_sim::ResourceId, sh_assets::vanilla::jobs::ArrowMode)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble: Option<(sh_sim::BubbleKind, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<sh_sim::survival::ConversationState>,
    pub anim_time: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<sh_sim::HeldTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<sh_sim::storage::CarriedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<sh_sim::CitizenTask>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub path_end: Option<glam::IVec3>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_order: Option<sh_sim::promotion_pickup::PromotionOrder>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub backpack: Vec<sh_sim::storage::CarriedItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub craft_pack: Vec<sh_sim::storage::CarriedItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub haul_stops: Vec<sh_sim::entity::HaulStop>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parcel: Option<String>,
    pub hp: f32,
    pub food_energy: f32,
    pub happy_pct: u8,
    #[serde(default)]
    pub sleepiness: f32,
    pub teleport_day: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub care: Option<NetCare>,
}

impl CompactCitizenPose {
    //健康居民省略护理数据，客机按相同的定义恢复意志上限。
    pub fn from_citizen(c: &Citizen, max_guts: f32) -> Self {
        let food_energy = c.food_energy;
        let happy_pct = c.happiness.clamp(0.0, 100.0) as u8;
        let yaw_norm = c.yaw.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        Self {
            id: c.id,
            owner: c.owner,
            x_q: (c.pos.x * 16.0).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            y_q: (c.pos.y * 16.0).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            z_q: (c.pos.z * 16.0).round().clamp(i16::MIN as f32, i16::MAX as f32) as i16,
            yaw_q: (yaw_norm * 255.0).round() as u8,
            anim_q: c.anim_state as u8,
            arrows: c.gear.slot(sh_sim::GearSlot::Accessory).and_then(|slot| slot.arrow_mode.map(|mode| (slot.resource, mode))),
            bubble: c.bubble,
            conversation: c.conversation,
            anim_time: c.anim_time,
            tool: c.held_tool,
            held: c.hand_cargo(),
            promotion_order: c.promotion_order,
            activity: c.task.sync_with_pose().then_some(c.task),
            path_end: c.path.back().copied(),
            backpack: c.backpack.clone(),
            craft_pack: c.craft_pack.clone(),
            haul_stops: c.haul_stops.clone(),
            parcel: c.carrying_reserve.clone(),
            //取整百分比会提前跨过受伤、重伤和停止休养界线。
            hp: c.hp,
            food_energy,
            happy_pct,
            sleepiness: c.sleepiness,
            teleport_day: c.teleport_day,
            care: NetCare::capture(c, max_guts),
        }
    }

    pub fn pos(&self) -> Vec3 {
        Vec3::new(self.x_q as f32 / 16.0, self.y_q as f32 / 16.0, self.z_q as f32 / 16.0)
    }

    pub fn yaw(&self) -> f32 {
        (self.yaw_q as f32 / 255.0) * std::f32::consts::TAU
    }
}

// 居民全量元数据（仅在进房或属性/职业/服饰变更时发送）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NetCitizenMeta {
    pub id: u32,
    pub owner: PlayerId,
    pub name: String,
    pub race_idx: u8,
    pub outfit_idx: u8,
    pub occupation: JobId,
    pub job_level: u8,
    pub job_xp: f32,
    pub attributes: sh_sim::entity::AttributeRolls,
    pub protection_ticks: Vec<u32>,
    pub gear: sh_sim::EquippedGear,
    pub traits: Vec<sh_sim::TraitId>,
    pub extra_traits: Vec<String>,
    pub thoughts: Vec<sh_sim::survival::ThoughtEntry>,
    pub journal_page: Option<sh_sim::town::journal::JournalDay>,
    pub task: sh_sim::CitizenTask,
    pub path_end: Option<glam::IVec3>,
    pub promotion_order: Option<sh_sim::promotion_pickup::PromotionOrder>,
    pub social_satisfaction: f32,
    pub morale_target: f32,
    pub happiness: f32,
    pub food_energy: f32,
    pub sleepiness: f32,
    pub teleport_day: Option<u32>,
    pub move_speed: f32,
    pub preferences: sh_sim::survival::ItemPreferences,
    pub last_appeal_score: f32,
    pub buffs: sh_sim::buffs::BuffSet,
    pub backpack: Vec<sh_sim::storage::CarriedItem>,
    pub craft_pack: Vec<sh_sim::storage::CarriedItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fertilizer_bags: Vec<sh_sim::farming::FertilizerBag>,
    pub haul_stops: Vec<sh_sim::entity::HaulStop>,
    pub work_orders: sh_sim::WorkOrderFlags,
    pub avoid_taming: bool,
    pub avoid_training: bool,
    pub working_for: Option<u8>,
    pub work_speed: f32,
    pub job_levels_history: Vec<u8>,
    pub allowed_jobs: Option<Vec<JobId>>,
    pub female: bool,
    pub mind: u8,
    pub body: u8,
    pub spirit: u8,
    pub appearance_id: usize,
    pub golem: Option<sh_sim::DeployedGolem>,
    pub party: Option<u8>,
    pub pos: [f32; 3],
    pub hp: f32,
    pub max_hp: f32,
    pub yaw: f32,
    pub anim_q: u8,
    pub anim_time: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub care: Option<NetCare>,
}

impl NetCitizenMeta {
    //全量名册和移动快照采用相同的护理状态。
    pub fn from_citizen(c: &Citizen, max_guts: f32) -> Self {
        Self {
            id: c.id,
            owner: c.owner,
            name: c.name.clone(),
            race_idx: c.race.index(),
            outfit_idx: c.outfit_style as u8,
            occupation: c.job,
            job_level: c.job_level,
            job_xp: c.job_xp,
            attributes: c.attributes,
            protection_ticks: c.protection_ticks.clone(),
            gear: c.gear.clone(),
            traits: c.traits.clone(),
            extra_traits: c.extra_traits.clone(),
            thoughts: c.thoughts.clone(),
            journal_page: c.journal.latest.clone(),
            task: c.task,
            path_end: c.path.back().copied(),
            promotion_order: c.promotion_order,
            social_satisfaction: c.social_satisfaction,
            morale_target: c.morale_target,
            happiness: c.happiness,
            food_energy: c.food_energy,
            sleepiness: c.sleepiness,
            teleport_day: c.teleport_day,
            move_speed: c.move_speed,
            preferences: c.preferences.clone(),
            last_appeal_score: c.last_appeal_score,
            buffs: c.buffs.clone(),
            backpack: c.backpack.clone(),
            craft_pack: c.craft_pack.clone(),
            fertilizer_bags: c.fertilizer_bags.clone(),
            haul_stops: c.haul_stops.clone(),
            work_orders: c.work_orders,
            avoid_taming: c.avoid_taming,
            avoid_training: c.avoid_training,
            working_for: c.working_for,
            work_speed: c.work_speed,
            job_levels_history: c.job_levels_history.clone(),
            allowed_jobs: c.allowed_jobs.clone(),
            female: c.gender == sh_sim::CitizenGender::Female,
            mind: c.mind,
            body: c.body,
            spirit: c.spirit,
            appearance_id: c.appearance_id,
            golem: c.golem,
            party: c.party,
            pos: c.pos.to_array(),
            hp: c.hp,
            max_hp: c.max_hp,
            yaw: c.yaw,
            anim_q: c.anim_state as u8,
            anim_time: c.anim_time,
            care: NetCare::capture(c, max_guts),
        }
    }

    pub fn race(&self) -> CitizenRace {
        CitizenRace::from_index(self.race_idx)
    }

    pub fn outfit(&self) -> OutfitStyle {
        OutfitStyle::ALL.get(self.outfit_idx as usize).copied().unwrap_or(OutfitStyle::JobDefault)
    }

    pub fn job(&self) -> JobId {
        self.occupation
    }
}

//入房发送一次地形种子、差分和完整经营状态，由网络写线程统一压缩。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSnapshotPacket {
    pub weather_events: sh_sim::weather_events::WeatherEvents,
    pub towns: [sh_sim::TownState; sh_sim::MAX_TOWNS],
    pub tick_count: u64,
    pub world_seed: u32,
    pub sim_time: f32,
    pub biome_idx: u8,
    pub kingdom_idx: u8,
    pub game_mode_idx: u8,
    pub season_idx: u8,
    pub weather_idx: u8,
    #[serde(default)]
    pub weather_forecast: [u8; 3],
    pub town_name: String,
    pub gold: u32,
    pub landing_norm: [f32; 2],
    pub map_options: sh_assets::map_options::MapSettings,
    pub is_camp_placed: bool,
    pub calendar_day: u32,
    pub calendar_elapsed_days: u32,
    pub calendar_day_in_year: u32,
    pub calendar_year: u32,
    pub calendar_month: u8,
    pub calendar_day_of_month: u8,
    pub calendar_hour: f32,
    pub domain_rev: u64,
    pub domain: sh_sim::WorldDomainSnapshot,
    pub paused: bool,
    pub time_scale: f32,
    pub mp_settings: MultiplayerSettings,
    pub players: Vec<ConnectedPlayer>,
    pub voxel_diffs: Vec<([i32; 3], u8, u8, Option<[u8; 3]>)>,
    pub citizens: Vec<NetCitizenMeta>,
    pub hostiles: Vec<HostileUnit>,
    pub projectiles: Vec<CombatProjectile>,
    #[serde(default)]
    pub enemy_camps: Vec<EnemyCamp>,
    #[serde(default)]
    pub campaigns: CampaignState,
    pub wild_critters: Vec<WildCritter>,
    pub travelers: Vec<sh_sim::Traveler>,
    pub traders: Vec<TraderVisit>,
    pub town_progression: TownProgression,
    pub bulletins: Vec<BulletinItem>,
    pub chat_log: Vec<ChatMessage>,
    pub pending_trades: Vec<PlayerTradeOffer>,
}

//经营和名册不依赖各自的镜头，所有客机共享同一份压缩结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TownSyncPacket {
    pub towns: Vec<sh_sim::TownState>,
    pub reuse_journal: u8,
    pub town_progression: TownProgression,
    pub mp_settings: MultiplayerSettings,
    pub citizen_roster: Option<Vec<NetCitizenMeta>>,
    pub enemy_camps: Vec<EnemyCamp>,
    pub campaigns: CampaignState,
    pub bulletins: Vec<BulletinItem>,
    pub traders: Vec<TraderVisit>,
    pub pending_trades: Vec<PlayerTradeOffer>,
}

//即使跳过过时的画面，世界变更也要按原顺序送达。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickUpdates {
    pub events: Vec<sh_sim::SimEvent>,
    pub voxel_diffs: Vec<([i32; 3], u8, u8, Option<[u8; 3]>)>,
}

impl TickUpdates {
    //没有画面要发时，空的增量不占用网络帧。
    pub(crate) fn into_packet(self) -> Option<ServerPacket> {
        if self.events.is_empty() && self.voxel_diffs.is_empty() { return None; }
        Some(ServerPacket::TickUpdates(Box::new(self)))
    }
}

//漫步足点和模型朝向只在联机画面中使用，玩家编号由连接决定。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct WalkPose {
    pub feet: [f32; 3],
    pub yaw: f32,
}

pub type Walkers = [Option<WalkPose>; sh_sim::MAX_TOWNS];

//只有当前视野内的动作和时钟等连续状态需要高频刷新。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickDeltaPacket {
    pub weather_events: sh_sim::weather_events::WeatherEvents,
    pub tick_count: u64,
    pub updates: TickUpdates,
    pub server_tick: u32,
    pub sim_time: f32,
    pub is_camp_placed: bool,
    pub calendar_day: u32,
    pub calendar_elapsed_days: u32,
    pub calendar_day_in_year: u32,
    pub calendar_year: u32,
    pub calendar_month: u8,
    pub calendar_day_of_month: u8,
    pub calendar_hour: f32,
    pub season_idx: u8,
    pub weather_idx: u8,
    #[serde(default)]
    pub weather_forecast: [u8; 3],
    pub paused: bool,
    pub time_scale: f32,
    pub gold: u32,
    pub players: Vec<ConnectedPlayer>,
    pub walkers: Walkers,
    pub poses: Vec<CompactCitizenPose>,
    pub hostiles: Vec<HostileUnit>,
    pub projectiles: Vec<CombatProjectile>,
    pub wild_critters: Vec<WildCritter>,
    pub travelers: Vec<sh_sim::Traveler>,
    pub livestock: Vec<LivestockAnimal>,
    pub signal_pings: Vec<MapSignalPing>,
}

//分工、编队等可直接编辑的字段随指令回执同步，无需等待整张名册。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ResidentSettings {
    pub id: u32,
    pub name: String,
    pub work: sh_sim::WorkOrderFlags,
    pub employer: Option<PlayerId>,
    pub party: Option<u8>,
    pub avoid_training: bool,
    pub avoid_taming: bool,
    pub race: CitizenRace,
    pub outfit: OutfitStyle,
}

//同一玩家在一次结算前发来的指令共用一份最终结果。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InputReceipt {
    pub through: u64,
    pub residents: Vec<ResidentSettings>,
    pub placements: Vec<(u64, sh_sim::installation::PlacementResult)>,
    pub town_work: sh_sim::WorkOrderFlags,
    pub town_alert: bool,
    pub auto_rescue: bool,
    pub paused: bool,
    pub time_scale: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ClientPacket {
    Hello {
        protocol_version: u32,
        catalog: Box<crate::SessionCatalog>,
        player_name: String,
        town_name: String,
        kingdom_idx: u8,
    },
    Command(u64, PlayerCommand),
    ExportCrew { citizens: Vec<u32>, items: Vec<sh_sim::ReEmbarkItem> },
    FrameSeen { tick: u32, focus: [f32; 3], walk: Option<WalkPose> },
    Disconnect,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum ServerPacket {
    Welcome {
        assigned_player_id: PlayerId,
        room_name: String,
    },
    WorldSnapshot(Box<WorldSnapshotPacket>),
    TownSync(Box<TownSyncPacket>),
    TickDelta(Box<TickDeltaPacket>),
    TickUpdates(Box<TickUpdates>),
    Chat(Vec<ChatMessage>),
    Orders {
        owner: PlayerId,
        parties: Box<[sh_sim::CombatParty; sh_sim::PARTY_COUNT]>,
        orders: Box<sh_sim::TownOrders>,
    },
    InputReceipt(InputReceipt),
    WorldDomainSync {
        rev: u64,
        changes: Box<sh_sim::save_types::WorldDomainDelta>,
    },
    ExportedCrew(Result<sh_sim::ReEmbarkCrew, String>),
    PromotionDeclined { citizen_id: u32, reason: String },
    CampDeclined(String),
    BlueprintPlaced(Result<u32, String>),
    BuildingRestocked { site_id: u32, result: Result<String, String> },
    Kicked(String),
}

impl ServerPacket {
    //发送和接收积压时都只处理最新姿态，原位置保留地形和事件。
    pub(crate) fn for_latest_tick(self, latest: u32) -> Option<Self> {
        match self {
            Self::TickDelta(delta) if delta.server_tick != latest => delta.updates.into_packet(),
            packet => Some(packet),
        }
    }
}

//统一编码完整网络帧，同一份经营更新可由多条连接直接写出。
pub(crate) fn encode_packet<T: Serialize>(pkt: &T) -> std::io::Result<Vec<u8>> {
    let raw = serde_json::to_vec(pkt).map_err(std::io::Error::other)?;
    let mut frame = vec![0; 5];
    if raw.len() > 256 {
        frame[4] = 1;
        let mut enc = DeflateEncoder::new(frame, Compression::fast());
        enc.write_all(&raw)?;
        frame = enc.finish()?;
    } else {
        frame.extend_from_slice(&raw);
    }
    let len = frame.len() - 4;
    if len > MAX_PACKET_BYTES {
        return Err(std::io::Error::new(std::io::ErrorKind::InvalidData, lang::trf("net.protocol.s_too_big_network_bytes", &[format_args!("{len}")])));
    }
    frame[..4].copy_from_slice(&(len as u32).to_le_bytes());
    Ok(frame)
}

//单播包同样包含长度前缀和压缩标记。
pub fn write_packet<T: Serialize>(stream: &mut TcpStream, pkt: &T) -> std::io::Result<usize> {
    let frame = encode_packet(pkt)?;
    stream.write_all(&frame)?;
    Ok(frame.len())
}

// 阻塞式完整读包（用于独立读取线程，支持自动解压）
pub fn read_packet<T: for<'de> Deserialize<'de>>(stream: &mut TcpStream) -> std::io::Result<T> {
    let mut len_buf = [0u8; 4];
    stream.read_exact(&mut len_buf)?;
    let total_len = u32::from_le_bytes(len_buf) as usize;
    if total_len == 0 || total_len > MAX_PACKET_BYTES {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            lang::trf("net.protocol.anomalous_network_package_length", &[format_args!("{total_len}")]),
        ));
    }
    let mut buf = vec![0u8; total_len];
    stream.read_exact(&mut buf)?;
    let flag = buf[0];
    let body = &buf[1..];
    let decoded = if flag == 1 {
        let mut dec = DeflateDecoder::new(body).take(MAX_DECOMPRESSED_BYTES + 1);
        let mut out = Vec::new();
        dec.read_to_end(&mut out)?;
        if out.len() as u64 > MAX_DECOMPRESSED_BYTES {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                lang::tr("net.protocol.decompression_frame_above_security_limit"),
            ));
        }
        out
    } else {
        body.to_vec()
    };
    serde_json::from_slice(&decoded).map_err(std::io::Error::other)
}
