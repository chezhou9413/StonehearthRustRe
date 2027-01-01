use sh_assets::i18n as lang;
use std::io::{self, Write};
use std::net::TcpStream;

use ironvoxel_io::network::{self, FrameError};
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_sim::town::journal::JournalDay;
use sh_sim::{
    BulletinItem, CampaignState, ChatMessage, Citizen, CitizenRace, CombatProjectile,
    ConnectedPlayer, EnemyCamp, HostileUnit, JobId,
    LivestockAnimal, MapSignalPing, MultiplayerSettings, OutfitStyle, PlayerCommand,
    PlayerId, PlayerTradeOffer, TownProgression, TraderVisit, WildCritter,
};

//进入同一世界前核对指令编码和底图生成规则，避免不同版本误读玩家操作。
pub const NET_PROTOCOL_VERSION: u32 = 52;
pub mod terrain;
//常规姿态快照的发送间隔，以实际时间计。
pub const SNAPSHOT_SECS: f32 = 0.10;

//初次加入、低频名册和近处姿态共用伤员状态。健康居民无需反复发送空预约。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetCare {
    pub guts_ticks: u16,
    pub guts: f32,
    pub rescuer: Option<u32>,
    pub requested: bool,
    pub on_ground: bool,
    pub cooldown: f32,
    //安置后先同步仍穿戴的槽位，完整装备信息沿用低频名册。
    pub equipped_slots: u16,
}

impl NetCare {
    //保留小数意志值，临近康复时仍能区分等待与已起身状态。
    fn capture(c: &Citizen, max_guts: f32) -> Option<Self> {
        (c.is_incapacitated() || c.tonic_cd_hours > 0.0 || c.guts != max_guts).then(|| Self {
            guts_ticks: c.guts_ticks, guts: c.guts, rescuer: c.rescue_reserved_by,
            requested: c.rescue_requested, on_ground: c.recuperating_on_ground, cooldown: c.tonic_cd_hours,
            equipped_slots: c.gear.slots.iter().enumerate().fold(0, |mask, (i, item)| mask | (u16::from(item.is_some()) << i)),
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

//常规移动只传编号、十六分之一格坐标和朝向，省去每行重复的字段名。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompactCitizenPose(pub u32, [i16; 3], u8);

impl CompactCitizenPose {
    //模拟位置保持原精度，只对显示采样量化。
    pub fn from_citizen(c: &Citizen) -> Self {
        let angle = c.yaw.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
        Self(c.id, c.pos.to_array().map(|v| (v * 16.0).round() as i16), (angle * 255.0).round() as u8)
    }

    //还原脚底世界坐标。
    pub fn pos(&self) -> Vec3 {
        Vec3::from_array(self.1.map(|v| v as f32 / 16.0))
    }

    //还原弧度朝向。
    pub fn yaw(&self) -> f32 {
        (self.2 as f32 / 255.0) * std::f32::consts::TAU
    }
}

//以房主模拟步为基准，漏掉中间画面也能还原动作时钟。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub struct Animation {
    pub state: u8,
    pub tick: u64,
    pub time: f32,
    pub speed: u8,
}

impl Animation {
    //按定步时长推进，暂停时步号不变。
    pub(crate) fn at(self, tick: u64) -> f32 {
        self.time + tick.saturating_sub(self.tick) as f32 * sh_sim::calendar::FIXED_TICK_DT * self.speed as f32
    }
}

//手持物、工具、护理和路径终点只在变化时可靠发送。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CitizenState {
    pub id: u32,
    //玩家切换过的箭袋随下一帧姿态反馈，无需重发全镇名册。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arrows: Option<(sh_sim::ResourceId, sh_assets::vanilla::jobs::ArrowMode)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bubble: Option<(sh_sim::BubbleKind, f32)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub conversation: Option<sh_sim::survival::ConversationState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool: Option<sh_sim::HeldTool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub held: Option<sh_sim::storage::CarriedItem>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub activity: Option<sh_sim::CitizenTask>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<glam::IVec3>,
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
    pub teleport_day: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub care: Option<NetCare>,
}

//直线段只同步末格，保留拐角、台阶和梯子上的方向变化。
fn path_turns(c: &Citizen) -> Vec<glam::IVec3> {
    let mut turns = Vec::new();
    let mut prev = c.cell_pos();
    let mut direction = glam::IVec3::ZERO;
    for &next in &c.path {
        let step = next - prev;
        if direction != glam::IVec3::ZERO && step != direction {
            turns.push(prev);
        }
        direction = step;
        prev = next;
    }
    turns.extend(c.path.back().copied());
    turns
}

impl CitizenState {
    //健康居民省略护理数据，客机按相同的定义恢复意志上限。
    pub fn from_citizen(c: &Citizen, max_guts: f32) -> Self {
        Self {
            id: c.id,
            arrows: c.gear.slot(sh_sim::GearSlot::Accessory).and_then(|slot| slot.arrow_mode.map(|mode| (slot.resource, mode))),
            bubble: c.bubble,
            conversation: c.conversation,
            tool: c.held_tool,
            held: c.hand_cargo(),
            promotion_order: c.promotion_order,
            activity: c.task.sync_with_pose().then_some(c.task),
            path: path_turns(c),
            backpack: c.backpack.clone(),
            craft_pack: c.craft_pack.clone(),
            haul_stops: c.haul_stops.clone(),
            parcel: c.carrying_reserve.clone(),
            //取整百分比会提前跨过受伤、重伤和停止休养界线。
            hp: c.hp,
            teleport_day: c.teleport_day,
            care: NetCare::capture(c, max_guts),
        }
    }
}

//客机可见的任务进度只占一个数值，快照积压时可以直接用最新进度。
pub(crate) fn activity_progress(task: &mut sh_sim::CitizenTask) -> Option<&mut f32> {
    use sh_sim::CitizenTask::*;
    match task {
        CraftWork { elapsed, .. } | FarmWork { elapsed, .. } => Some(elapsed),
        Eat { remaining, .. } | RepairSiege { remaining, .. } | Rescue { remaining, .. }
        | HealPatient { remaining, .. } => Some(remaining),
        _ => None,
    }
}

//进房和低频名册同步居民的完整资料。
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
    #[serde(skip_serializing_if = "Option::is_none")]
    pub journal_page: Option<JournalDay>,
    pub task: sh_sim::CitizenTask,
    pub path: Vec<glam::IVec3>,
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
    pub job_xp_history: std::collections::BTreeMap<usize, f32>,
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
            journal_page: None,
            task: c.task,
            path: path_turns(c),
            promotion_order: c.promotion_order,
            social_satisfaction: c.social_satisfaction,
            morale_target: c.morale_target,
            happiness: c.happiness,
            food_energy: c.food_energy,
            sleepiness: c.sleepiness,
            teleport_day: c.teleport_day,
            move_speed: c.move_speed,
            preferences: c.preferences.for_display(),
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
            job_xp_history: c.job_xp_history.clone(),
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
        OutfitStyle::from_index(self.outfit_idx)
    }

    pub fn job(&self) -> JobId {
        self.occupation
    }
}

//钟点连续变化，日期、季节和预报只在实际改变时可靠同步。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct NetDate {
    elapsed: u32,
    day_in_year: u32,
    year: u32,
    month: u8,
    day: u8,
    pub season: sh_assets::palette::Season,
    weather: sh_sim::WeatherKind,
    forecast: [sh_sim::WeatherKind; 3],
}

impl NetDate {
    //首包和跨日更新取相同的日历数据。
    pub(crate) fn capture(world: &sh_sim::GameWorld) -> Self {
        let date = &world.calendar;
        Self { elapsed: date.elapsed_days, day_in_year: date.day_in_year, year: date.year, month: date.month,
            day: date.day, season: world.season, weather: world.weather, forecast: world.weather_forecast }
    }

    //客机按权威日期校正月份和季节。
    pub(crate) fn apply(self, world: &mut sh_sim::GameWorld) {
        world.calendar.elapsed_days = self.elapsed;
        world.calendar.day_in_year = self.day_in_year % 84;
        world.calendar.year = self.year.max(1000);
        world.calendar.month = self.month.clamp(1, 12);
        world.calendar.day = self.day.clamp(1, 7);
        world.season = self.season;
        world.weather = self.weather;
        world.weather_forecast = self.forecast;
    }
}

//入房发送一次地形种子、差分和完整经营状态，由网络写线程统一压缩。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WorldSnapshotPacket {
    pub weather: sh_sim::weather_events::WeatherView,
    pub towns: Vec<sh_sim::TownState>,
    pub tick_count: u64,
    pub world_seed: u32,
    pub sim_time: f32,
    pub biome_idx: u8,
    pub kingdom_idx: u8,
    pub game_mode_idx: u8,
    pub date: NetDate,
    pub town_name: String,
    pub gold: u32,
    pub landing_norm: [f32; 2],
    pub map_options: sh_assets::map_options::MapSettings,
    pub is_camp_placed: bool,
    pub calendar_hour: f32,
    pub domain_rev: u64,
    pub domain: sh_sim::WorldDomainSnapshot,
    pub completed_voxels: sh_sim::save_types::CompletedVoxels,
    pub paused: bool,
    pub time_scale: f32,
    pub mp_settings: MultiplayerSettings,
    pub players: Vec<ConnectedPlayer>,
    pub voxel_diffs: Vec<terrain::Batch>,
    pub citizens: Vec<NetCitizenMeta>,
    pub hostiles: ironvoxel::ecs::Dense<HostileUnit>,
    pub projectiles: Vec<CombatProjectile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fireballs: Vec<sh_sim::walk::mount::Fireball>,
    #[serde(default, skip_serializing_if = "sh_sim::orbital::State::is_empty")]
    pub orbit: sh_sim::orbital::State,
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
    pub citizen_roster: Option<Vec<NetCitizenMeta>>,
    pub complete_roster: bool,
    pub enemy_camps: Vec<EnemyCamp>,
    pub campaigns: CampaignState,
    pub traders: Vec<TraderVisit>,
}

//日志同一天只追加新条目，换日时同步滚动保留的页面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub(crate) enum JournalUpdate {
    Append { day: u32, from: usize, entries: Vec<sh_sim::town::journal::JournalEntry> },
    Replace(Vec<JournalDay>),
}

//本城面板只接收变化的栏目，空列表表示清空，缺省表示保留。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub(crate) struct TownChanges {
    pub bulletins: Option<Vec<BulletinItem>>,
    pub trades: Option<Vec<PlayerTradeOffer>>,
    pub journal: Option<JournalUpdate>,
    pub pages: Vec<(u32, Option<JournalDay>)>,
    pub settings: Option<MultiplayerSettings>,
    pub progression: Option<TownProgression>,
}

//即使跳过过时的画面，世界变更也要按原顺序送达。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TickUpdates {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) date: Option<NetDate>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) weather: Option<Box<sh_sim::weather_events::WeatherView>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) town: Option<Box<TownChanges>>,
    pub events: Vec<sh_sim::SimEvent>,
    pub voxel_diffs: Vec<terrain::Batch>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub citizens: Vec<CitizenState>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub animations: Vec<(u32, Animation)>,
}

impl TickUpdates {
    //没有画面要发时，空的增量不占用网络帧。
    pub(crate) fn into_packet(self) -> Option<ServerPacket> {
        if self.date.is_none() && self.weather.is_none() && self.town.is_none() && self.events.is_empty() && self.voxel_diffs.is_empty()
            && self.citizens.is_empty() && self.animations.is_empty() { return None; }
        Some(ServerPacket::TickUpdates(Box::new(self)))
    }
}

pub use sh_sim::walk::{WalkPose, Walkers};

mod hostiles;
pub use hostiles::{HostilePose, HostileUpdate};

//野生动物和家畜共用量化坐标、朝向及移动标记。
pub type AnimalPose = ([i16; 3], u8, bool);

//动物的成长、身份和牧场状态低频发送，移动时按名册顺序传坐标、朝向和动作时间。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum AnimalUpdate {
    Roster,
    Motion(Vec<(usize, AnimalPose, f32)>),
}

//只有当前视野内的动作和时钟等连续状态需要高频刷新。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TickDeltaPacket {
    pub tick_count: u64,
    pub updates: TickUpdates,
    pub server_tick: u32,
    pub sim_time: f32,
    pub is_camp_placed: bool,
    pub calendar_hour: f32,
    pub paused: bool,
    pub time_scale: f32,
    pub gold: u32,
    pub rtt_ms: Vec<u16>,
    #[serde(default, skip_serializing_if = "Walkers::is_empty")]
    pub walkers: Walkers,
    pub poses: Vec<CompactCitizenPose>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub progress: Vec<(u32, f32)>,
    pub hostiles: HostileUpdate,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projectiles: Vec<CombatProjectile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fireballs: Vec<sh_sim::walk::mount::Fireball>,
    #[serde(default, skip_serializing_if = "sh_sim::orbital::State::is_empty")]
    pub orbit: sh_sim::orbital::State,
    pub animals: AnimalUpdate,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub travelers: Vec<sh_sim::Traveler>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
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
    ItemOrder { protocol_version: u32, definition_stamp: u64 },
    Hello {
        protocol_version: u32,
        catalog: Box<crate::SessionCatalog>,
        player_name: String,
        town_name: String,
        kingdom_idx: u8,
    },
    Command(u64, PlayerCommand),
    ExportCrew { citizens: Vec<u32>, items: Vec<sh_sim::ReEmbarkItem> },
    FrameSeen {
        tick: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        walk: Option<WalkPose>,
    },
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
    HostileRoster(ironvoxel::ecs::Dense<HostileUnit>),
    AnimalRoster(Vec<WildCritter>, Vec<LivestockAnimal>),
    Players(Vec<ConnectedPlayer>),
    Idle {
        tick: u32,
        #[serde(default, skip_serializing_if = "Walkers::is_empty")]
        walkers: Walkers,
        rtt_ms: Vec<u16>,
    },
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
            Self::TickDelta(delta) if delta.server_tick != latest
                && matches!(delta.animals, AnimalUpdate::Motion(_))
                && matches!(delta.hostiles, HostileUpdate::Motion(_)) => delta.updates.into_packet(),
            packet => Some(packet),
        }
    }
}

//连接错误保留原始类型，帧格式错误使用游戏当前语言。
fn frame_error(error: FrameError) -> io::Error {
    let message = match error {
        FrameError::Io(e) => return e,
        FrameError::Oversize(len) => lang::trf("net.protocol.s_too_big_network_bytes", &[format_args!("{len}")]),
        FrameError::InvalidLength(n) => lang::trf("net.protocol.anomalous_network_package_length", &[format_args!("{n}")]),
        FrameError::DecompressedLimit => lang::tr("net.protocol.decompression_frame_above_security_limit").to_string(),
        FrameError::InvalidSegment => lang::tr("net.protocol.invalid_segment").to_string(),
        FrameError::MessageLimit => lang::tr("net.protocol.message_limit").to_string(),
    };
    io::Error::new(io::ErrorKind::InvalidData, message)
}

//房主的全量和增量同步共用分段编码。
pub(crate) fn encode_packet(pkt: &ServerPacket) -> io::Result<Vec<u8>> {
    let (frames, raw) = network::encode_message(pkt).map_err(frame_error)?;
    if let ServerPacket::WorldSnapshot(snapshot) = pkt {
        log::info!("联机初始快照，{} 个城镇，{} 名居民，原文 {} 字节，传输 {} 字节",
            snapshot.players.len(), snapshot.citizens.len(), raw, frames.len());
    }
    Ok(frames)
}

//客机收齐一个逻辑包后再更新可见帧号。
pub(crate) fn read_server_packet(stream: &mut TcpStream) -> io::Result<ServerPacket> {
    network::read_message(stream).map_err(frame_error)
}

//单播包同样包含长度前缀和压缩标记。
pub fn write_packet<T: Serialize>(stream: &mut TcpStream, pkt: &T) -> std::io::Result<usize> {
    let frame = network::encode_packet(pkt).map_err(frame_error)?;
    stream.write_all(&frame)?;
    Ok(frame.len())
}

//房主只接受单帧客户端请求。
pub fn read_packet<T: for<'de> Deserialize<'de>>(stream: &mut TcpStream) -> io::Result<T> {
    network::read_packet(stream).map_err(frame_error)
}
