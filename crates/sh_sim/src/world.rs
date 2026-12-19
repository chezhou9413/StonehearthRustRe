use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::building_template::CompiledBlueprint;
use sh_assets::defs::{CropCatalog, CropId, ResourceCatalog, ResourceId};
use sh_assets::event_rules::Trigger;
use sh_assets::palette::{BiomeKind, Season};

use crate::build_scheduler::update_construction_phases;
use crate::building::{ConstructionPhase, ConstructionSite, PlacedFurniture};
use crate::calendar::{FIXED_TICK_DT, GameCalendar};
use crate::campaigns::{CampaignState, EnemyCamp};
use crate::combat::{
    CombatProjectile, DefenseStructure, EquippedGear, HostileUnit, citizen_max_hp,
};
use crate::crafting::WorkshopQueue;
use crate::ecology::{
    BulletinItem, LivestockAnimal, PastureZone, TownProgression, TraderVisit, WeatherKind,
    WildCritter,
};
use crate::embark::{
    CitizenGender, EmbarkConfig, GameModeKind, KingdomKind, LoadoutKind, RosterMember, TraitId,
};
use crate::reembark::ReEmbarkCrew;
use crate::entity::{
    APPEARANCE_PRESETS, AnimState, Citizen, CitizenRace, CitizenTask, OutfitStyle, PropKind,
    WorldProp,
};
use crate::farming::{FarmPlotCell, FarmPlotState, FarmZone, GrowthIndex};
use crate::jobs::{JobId, WorkOrderFlags};
use crate::mining::{MiningZone, StandaloneLadder, TrappingZone};
use crate::multiplayer::{
    ChatMessage, ConnectedPlayer, MapSignalPing, MultiplayerSettings, PlayerTradeOffer,
};
use crate::nav::{FailureCooldowns, SpatialGrid, TopologyRegions};
use crate::pathfinder::find_path;
use crate::resources::{
    DroppedItem, HarvestKind, HarvestNode, SimEvent, StockpileFilter, StockpileSlot,
    StockpileZone, TownInventory,
};
use crate::scheduler::{interrupt_citizen_task, spawn_drops_around, step_citizens_and_jobs};
use crate::storage::TownInventoryLedger;
use crate::town::{GrowingSapling, MAX_TOWNS, TownState};
use crate::voxel_world::{
    FEAT_H, FEAT_W, FEATURE_BLOCK_SIZE, FeatureCell, VanillaWorldBlueprint, VoxelMaterial,
    VoxelWorld,
};

// 开局等待 3D 落营旗帜确认前的待部署营地配置
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PendingEmbarkData {
    pub roster: Vec<RosterMember>,
    pub loadout: LoadoutKind,
    #[serde(default)]
    pub loadout_key: String,
    pub colony_scale: usize,
    pub banner_buff_idx: u8,
    pub reembark_crew: Option<ReEmbarkCrew>,
}

// 无头模拟世界根状态（持有只读共享数据注册表，支持多派系/多生态/自定义开拓名册）
pub struct GameWorld {
    pub resources: Arc<ResourceCatalog>,
    pub recipe_book: crate::crafting::RecipeBook,
    pub(crate) job_levels: crate::job_benefits::JobLevels,
    pub crops: Arc<CropCatalog>,
    pub kingdom: KingdomKind,
    pub tutorial: crate::tutorial::IntroTutorial,
    pub biome: BiomeKind,
    pub game_mode: GameModeKind,
    pub town_name: String,
    pub world_seed: u32,
    pub gold: u32,
    pub terrain: VoxelWorld,
    pub props: Vec<WorldProp>,
    pub harvest_nodes: Vec<HarvestNode>,
    pub(crate) harvest_index: crate::harvest::HarvestIndex,
    pub dropped_items: Vec<DroppedItem>,
    pub stockpile_zones: Vec<StockpileZone>,
    pub stockpile_slots: Vec<StockpileSlot>,
    pub farm_zones: Vec<FarmZone>,
    pub farm_plots: Vec<FarmPlotCell>,
    //到期顺序由田格恢复，待派农活只由房主消费。
    pub(crate) crop_growth: GrowthIndex,
    pub(crate) farm_requests: [bool; MAX_TOWNS],
    pub growing_saplings: Vec<GrowingSapling>,
    pub buildings: Vec<ConstructionSite>,
    pub furniture: Vec<PlacedFurniture>,
    pub citizens: Vec<Citizen>,
    pub events: Vec<SimEvent>,
    pub(crate) rule_progress: HashMap<String, u32>,
    pub mod_counters: HashMap<String, i64>,
    pub mod_state: crate::ModState,
    pub pending_mod_events: Vec<SimEvent>,
    pub calendar: GameCalendar,
    //仅供客户端显示本地城镇，服务端归属始终取命令发送人。
    pub viewer: u8,
    pub crafted_items: HashMap<String, u32>,
    //署名只追加不覆盖，居民改名、离开或去世不会改变旧物品。
    pub(crate) maker_names: Vec<crate::storage::ItemAuthor>,
    pub workshops: Vec<WorkshopQueue>,
    pub mining_zones: Vec<MiningZone>,
    pub standalone_ladders: Vec<StandaloneLadder>,
    pub trapping_zones: Vec<TrappingZone>,
    //每座客机城镇保留最后一次派出的队伍，只随房主存档保存。
    pub(crate) remote_crews: HashMap<u8, ReEmbarkCrew>,
    //联机多城镇、聊天、地图信号与玩家间交易状态
    pub towns: [TownState; MAX_TOWNS],
    pub(crate) journal_deck: crate::town::journal::JournalDeck,
    pub mp_settings: MultiplayerSettings,
    pub players: Vec<ConnectedPlayer>,
    pub chat_log: Vec<ChatMessage>,
    pub signal_pings: Vec<MapSignalPing>,
    pub pending_trades: Vec<PlayerTradeOffer>,
    pub voxel_diffs: HashMap<IVec3, VoxelMaterial>,
    pub pending_net_voxel_diffs: Vec<(IVec3, VoxelMaterial)>,
    pub net_broadcast_active: bool,
    // 战斗小队、怪物波次、飞行弹丸与防御箭塔
    pub hostiles: Vec<HostileUnit>,
    pub enemy_camps: Vec<EnemyCamp>,
    pub campaigns: CampaignState,
    pub gm: crate::gm::GmGraphRunner,
    pub projectiles: Vec<CombatProjectile>,
    pub flight_removals: crate::world_gameplay::FlightRemovals,
    pub(crate) melee_strikes: Vec<crate::melee::MeleeStrike>,
    pub(crate) enemy_memory: crate::nav::FastIdMap<crate::combat::defense::EnemyMemory>,
    pub defenses: Vec<DefenseStructure>,
    // 天气与未来 3 日权威预报队列、野生动物、牧场畜牧、来访商队、城镇等级、公告栏与每日报告
    pub weather: WeatherKind,
    pub weather_forecast: [WeatherKind; 3],
    pub weather_events: crate::weather_events::WeatherEvents,
    pub wild_critters: Vec<WildCritter>,
    pub(crate) wildlife: crate::wildlife::Wildlife,
    pub travelers: Vec<crate::traveler::Traveler>,
    pub pasture_zones: Vec<PastureZone>,
    pub livestock: Vec<LivestockAnimal>,
    pub(crate) herd_rows: crate::animal_work::HerdRows,
    pub traders: Vec<TraderVisit>,
    pub town_progression: TownProgression,
    pub bulletins: Vec<BulletinItem>,
    pub(crate) survival_sample_timer: f32,
    pub(crate) raid_timer: f32,
    pub(crate) wave_counter: u32,
    pub(crate) water_queue: VecDeque<IVec3>,
    pub(crate) water_queued: HashSet<IVec3>,
    pub(crate) water_mass: HashMap<IVec3, u8>,
    pub(crate) water_tick_accum: f32,
    pub(crate) water_ticks: u64,
    pub(crate) wetting: HashMap<IVec3, u64>,
    pub(crate) terrain_patches: Vec<crate::geomancy::TerrainPatch>,
    pub(crate) installation_site_revision: Option<u64>,
    pub season: Season,
    //只在本地炮楼压测期间生效，不写入存档或联机状态。
    pub(crate) tower_test: bool,
    pub paused: bool,
    pub time_scale: f32,
    pub sim_time: f32,
    pub tick_count: u64,
    pub(crate) tick_accum: f32,
    pub landing_norm: [f32; 2],
    pub is_camp_placed: bool,
    pub pending_embark: Option<PendingEmbarkData>,
    pub camp_center: Vec3,
    pub ledger: TownInventoryLedger,
    pub equipment_dirty: bool,
    pub(crate) gear_requests: crate::equipment::Requests,
    pub topology: TopologyRegions,
    pub spatial: SpatialGrid,
    pub cooldowns: FailureCooldowns,
    pub(crate) failed_scratch: Vec<bool>,
    pub rev_world_state: u64,
    pub(crate) stockpile_lookup: crate::pathfinder::FastMap<IVec3, usize>,
    pub(crate) farm_lookup: HashSet<(i32, i32)>,
    pub dispatch_cursor: usize,
    //每座城只保留一份等待重新派工的职业集合，由下一轮派工取走。
    pub(crate) job_requests: [crate::jobs::JobSet; crate::MAX_TOWNS],
    pub(crate) next_entity_id: u32,
    pub(crate) next_order_id: u32,
    pub(crate) rng_state: u32,
}

impl GameWorld {
    //开局、读档和联机入房都使用已加载的生态参数。
    fn blueprint(cfg: &EmbarkConfig, resources: &ResourceCatalog) -> VanillaWorldBlueprint {
        let data = resources.vanilla.as_ref().expect("生成世界需要生态目录");
        VanillaWorldBlueprint::generate(cfg.world_seed, cfg.biome, data.terrain[cfg.biome as usize])
    }

    //读档和客机入房只重建地形，居民与营地从快照恢复。
    pub fn new_empty_for_load(
        cfg: &EmbarkConfig,
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
    ) -> Self {
        let bp = Self::blueprint(cfg, &resources);
        Self::new_from_blueprint(cfg, resources, crops, &bp).0
    }

    //读档和开局都复用蓝图重建地形，只有新局需要按标记生成地标实体。
    fn new_from_blueprint(
        cfg: &EmbarkConfig,
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
        bp: &VanillaWorldBlueprint,
    ) -> (Self, Vec<crate::geomancy::Marker>) {
        let chunks = crate::voxel_world::SETTLEMENT_WIDTH / crate::CHUNK_SIZE;
        let vertical = (bp.profile.peak() as usize + 33).div_ceil(crate::CHUNK_SIZE);
        let offset = cfg.landing_world_offset();
        let mut terrain = VoxelWorld::generate_from_blueprint(chunks, vertical, chunks, bp, offset);
        let data = resources.vanilla.as_ref().expect("生成地标需要生态目录");
        let markers = terrain.place_scenery(offset, bp, &data.landmarks);
        (Self::with_terrain(cfg, resources, crops, terrain), markers)
    }

    //菜单只持有界面需要的小地形，新局选址后再生成完整地图。
    pub fn menu_world(cfg: &EmbarkConfig, resources: Arc<ResourceCatalog>, crops: Arc<CropCatalog>) -> Self {
        Self::with_terrain(cfg, resources, crops, VoxelWorld::generate_superflat(2, 1, 2))
    }

    //初始化与地形尺寸无关的城镇状态。
    pub(crate) fn with_terrain(cfg: &EmbarkConfig, resources: Arc<ResourceCatalog>, crops: Arc<CropCatalog>, terrain: VoxelWorld) -> Self {
        let cx = terrain.size_x() / 2;
        let cz = terrain.size_z() / 2;
        let camp_y = terrain.surface_y(cx, cz).unwrap_or(13) + 1;
        let camp_center = Vec3::new(cx as f32 + 0.5, camp_y as f32, cz as f32 + 0.5);

        let resolved_town = if cfg.town_name.trim().is_empty() {
            "晨光壁炉".to_string()
        } else {
            cfg.town_name.clone()
        };
        let kidx = cfg.kingdom as usize;
        let starting_gold = resources
            .vanilla
            .as_ref()
            .and_then(|v| {
                let packs = &v.ecology.loadouts_by_kingdom[kidx];
                packs
                    .iter()
                    .find(|p| p.key == cfg.loadout_key)
                    .or_else(|| packs.iter().find(|p| p.key == cfg.loadout.key()))
                    .or_else(|| packs.first())
            })
            .map(|pack| pack.starting_gold())
            .unwrap_or_else(|| cfg.loadout.starting_gold());

        let host_player = ConnectedPlayer::host_default(
            resolved_town.clone(),
            cfg.kingdom,
            camp_center.to_array(),
            starting_gold,
        );

        let rng_state = cfg.world_seed.wrapping_mul(1664525).wrapping_add(1013904223);
        let mut towns: [TownState; MAX_TOWNS] = std::array::from_fn(|i| TownState::new(i as u8));
        towns[0].init_kingdom_crops(&resources, cfg.kingdom);

        let mut world = Self {
            recipe_book: crate::crafting::RecipeBook::compile(&resources),
            job_levels: crate::job_benefits::JobLevels::compile(&resources, &crops),
            resources: resources.clone(),
            crops,
            kingdom: cfg.kingdom,
            tutorial: crate::tutorial::IntroTutorial::new(cfg.kingdom),
            biome: cfg.biome,
            game_mode: cfg.game_mode,
            town_name: resolved_town,
            world_seed: cfg.world_seed,
            gold: starting_gold,
            terrain,
            props: Vec::new(),
            harvest_nodes: Vec::new(),
            harvest_index: Default::default(),
            dropped_items: Vec::new(),
            stockpile_zones: Vec::new(),
            stockpile_slots: Vec::new(),
            farm_zones: Vec::new(),
            farm_plots: Vec::new(),
            crop_growth: GrowthIndex::default(),
            farm_requests: [false; MAX_TOWNS],
            growing_saplings: Vec::new(),
            buildings: Vec::new(),
            furniture: Vec::new(),
            citizens: Vec::new(),
            events: Vec::new(),
            rule_progress: HashMap::new(),
            mod_counters: HashMap::new(),
            mod_state: Default::default(),
            pending_mod_events: Vec::new(),
            calendar: GameCalendar::new_for_biome(cfg.biome, cfg.starting_season),
            viewer: 0,
            crafted_items: HashMap::new(),
            maker_names: Vec::new(),
            workshops: vec![WorkshopQueue::default(); JobId::count(&resources)],
            mining_zones: Vec::new(),
            standalone_ladders: Vec::new(),
            trapping_zones: Vec::new(),
            towns,
            remote_crews: HashMap::new(),
            journal_deck: Default::default(),
            mp_settings: MultiplayerSettings::default(),
            players: vec![host_player],
            chat_log: Vec::new(),
            signal_pings: Vec::new(),
            pending_trades: Vec::new(),
            voxel_diffs: HashMap::new(),
            pending_net_voxel_diffs: Vec::new(),
            net_broadcast_active: false,
            hostiles: Vec::new(),
            enemy_camps: Vec::new(),
            campaigns: CampaignState::default(),
            gm: Default::default(),
            projectiles: Vec::new(),
            flight_removals: Default::default(),
            melee_strikes: Vec::new(),
            enemy_memory: Default::default(),
            defenses: Vec::new(),
            weather: WeatherKind::Sunny,
            weather_forecast: [WeatherKind::Sunny; 3],
            weather_events: Default::default(),
            wild_critters: Vec::new(),
            wildlife: Default::default(),
            travelers: Vec::new(),
            pasture_zones: Vec::new(),
            livestock: Vec::new(),
            herd_rows: Default::default(),
            traders: Vec::new(),
            town_progression: TownProgression::default(),
            bulletins: Vec::new(),
            survival_sample_timer: 0.0,
            raid_timer: 0.0,
            wave_counter: 0,
            water_queue: VecDeque::new(),
            water_queued: HashSet::new(),
            water_mass: HashMap::new(),
            water_tick_accum: 0.0,
            water_ticks: 0,
            wetting: HashMap::new(),
            terrain_patches: Vec::new(),
            installation_site_revision: None,
            season: cfg.starting_season,
            tower_test: false,
            paused: false,
            time_scale: 1.0,
            sim_time: 0.0,
            tick_count: 0,
            tick_accum: 0.0,
            landing_norm: cfg.landing_norm,
            is_camp_placed: false,
            pending_embark: None,
            camp_center,
            ledger: TownInventoryLedger { dirty: true, ..Default::default() },
            equipment_dirty: true,
            gear_requests: Default::default(),
            topology: TopologyRegions::default(),
            spatial: SpatialGrid::default(),
            cooldowns: FailureCooldowns::default(),
            failed_scratch: Vec::new(),
            rev_world_state: 1,
            stockpile_lookup: Default::default(),
            farm_lookup: HashSet::new(),
            dispatch_cursor: 0,
            job_requests: Default::default(),
            next_entity_id: 1,
            next_order_id: 1,
            rng_state,
        };
        let starts = world.season_starts();
        for day in 1..=3 {
            world.weather_forecast[day as usize - 1] = world.forecast_for_day(day, starts);
        }
        world
    }

    //抽取预报日所在季节的天气，跨年由日历处理。
    fn forecast_for_day(&mut self, offset: u32, starts: [u32; 4]) -> WeatherKind {
        let season = crate::calendar::season_for_day_in_year(self.calendar.day_in_year + offset, starts);
        self.roll_weather_for_biome(season)
    }

    //开局预报和每日换季使用同一份群系日历。
    pub(crate) fn season_starts(&self) -> [u32; 4] {
        self
            .resources
            .vanilla
            .as_ref()
            .map(|v| {
                let s = &v.ecology.biome(self.biome).seasons;
                [s[0].start_day, s[1].start_day, s[2].start_day, s[3].start_day]
            })
            .unwrap_or(match self.biome {
                BiomeKind::Temperate => [0, 21, 42, 63],
                BiomeKind::Desert => [0, 14, 42, 70],
                BiomeKind::Arctic => [0, 7, 28, 35],
            })
    }

    // 根据开局配置生成完整自然地形并等待玩家点击选定 3D 营地旗帜落点（对齐原版落营流程）
    pub fn new_from_embark(
        cfg: &EmbarkConfig,
        resources: Arc<ResourceCatalog>,
        crops: Arc<CropCatalog>,
        on_progress: impl Fn(f32, &'static str),
    ) -> Self {
        on_progress(0.08, "正在按生态地貌生成体素山谷与水系...");
        let bp = Self::blueprint(cfg, &resources);
        let (mut world, markers) = Self::new_from_blueprint(cfg, resources, crops, &bp);
        world.place_landmark_entities(0, markers);
        world.is_camp_placed = false;
        world.paused = true;
        world.players[0].is_camp_placed = false;
        world.pending_embark = Some(PendingEmbarkData {
            roster: cfg.roster.clone(),
            loadout: cfg.loadout,
            loadout_key: cfg.loadout_key.clone(),
            colony_scale: cfg.colony_scale,
            banner_buff_idx: cfg.banner_buff_idx,
            reembark_crew: cfg.reembark_crew.clone(),
        });
        let cx = world.terrain.size_x() / 2;
        let cz = world.terrain.size_z() / 2;

        on_progress(0.55, "正在按生态气候散布林木、浆果、丝绸草与岩石矿藏...");
        world.populate_natural_resources(
            cx,
            cz,
            &bp,
            cfg.landing_world_offset(),
            cfg.game_mode.resource_density_mult(),
        );

        world.place_wildlife_nests(&bp, cfg.landing_world_offset());
        on_progress(0.90, "正在建立山谷的可通行区域…");
        world.topology.ensure_fresh(&mut world.terrain);
        on_progress(1.0, "山谷已就绪，请点击地面选择营地旗帜落址！");
        world
    }

    pub fn alloc_entity_id(&mut self) -> u32 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }

    //世界事件和战斗选招共用存档中的随机序列。
    pub fn next_rand_u32(&mut self) -> u32 {
        Self::draw_u32(&mut self.rng_state)
    }

    //遍历怪物时只借用随机状态，不占用世界的其他字段。
    pub(crate) fn draw_u32(state: &mut u32) -> u32 {
        *state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        *state
    }

    pub fn next_rand_f32(&mut self) -> f32 {
        (self.next_rand_u32() >> 8) as f32 / ((1u32 << 24) as f32)
    }

    //季节表在载入时按实际群系编译。一天抽取一次，不在模拟中解析天气名称。
    pub fn roll_weather_for_biome(&mut self, season: Season) -> WeatherKind {
        let roll = self.next_rand_u32();
        let ecology = &self.resources.vanilla.as_ref().expect("生成预报需要生态目录").ecology;
        ecology.biome(self.biome).season_config(season).forecast.choose(roll)
    }

    //使用王国基础属性和可分配点数生成居民属性。
    pub fn roll_kingdom_attributes(&mut self, kingdom: KingdomKind) -> (u8, u8, u8) {
        let dist = crate::embark::distribution(kingdom, self.resources.vanilla.as_deref());
        crate::embark::roll_attributes(dist, || self.next_rand_u32())
    }

    // 按当前王国原版姓名池生成居民姓名
    pub fn roll_kingdom_citizen_name(&mut self, kingdom: KingdomKind, gender: CitizenGender) -> String {
        let kidx = KingdomKind::ALL.iter().position(|k| *k == kingdom).unwrap_or(0);
        let r = self.next_rand_u32() as usize;
        if let Some(vanilla) = self.resources.vanilla.as_ref() {
            let k = &vanilla.ecology.kingdoms[kidx];
            let pool = match gender {
                CitizenGender::Male => &k.male_names,
                CitizenGender::Female => &k.female_names,
            };
            if !pool.is_empty() {
                return pool[r % pool.len()].clone();
            }
        }
        const FALLBACK: [&str; 10] = ["晨曦", "松风", "铁砧", "麦穗", "白羽", "橡木", "星火", "林溪", "琥珀", "霜叶"];
        FALLBACK[r % FALLBACK.len()].to_string()
    }
}

impl GameWorld {

    //选址提示和落营结算共用同一次地形判断，炉火从旗帜南侧开始找整块平地。
    pub fn camp_hearth_cell(&self, cell: IVec3) -> Result<IVec3, &'static str> {
        let (cx, cz) = (cell.x, cell.z);
        if cx < 12 || cz < 12 || cx >= self.terrain.size_x() - 12 || cz >= self.terrain.size_z() - 12 {
            return Err("离地图边缘太近，请往内侧移动");
        }
        if self.terrain.surface_y(cx, cz).map(|y| y + 1) != Some(cell.y) || !self.terrain.is_dry_ground(cx, cz) {
            return Err("请在干燥的地表放置营旗");
        }
        if !self.terrain.is_walkable(cx, cell.y, cz) || self.is_plot_blocked_by_obstacle(cell) {
            return Err("营旗位置有障碍，请选择空地");
        }
        let mut problem = "附近没有能容纳炉火的 3×3 平地";
        for radius in 0..=8i32 {
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    if dx.abs().max(dz.abs()) != radius { continue; }
                    let (x, z) = (cx + dx, cz + 5 + dz);
                    if (x - cx).abs().max((z - cz).abs()) < 2 || z >= self.terrain.size_z() - 2 { continue; }
                    let Some(y) = self.terrain.surface_y(x, z) else { continue };
                    let hearth = IVec3::new(x, y + 1, z);
                    //炉火会占用九格，任一格悬空、积水或压住采集物都要换位置。
                    if !(z - 1..=z + 1).all(|pz| (x - 1..=x + 1).all(|px| {
                        self.terrain.surface_y(px, pz) == Some(y) && self.terrain.is_dry_ground(px, pz)
                            && self.terrain.is_walkable(px, y + 1, pz)
                            && !self.is_plot_blocked_by_obstacle(IVec3::new(px, y + 1, pz))
                    })) { continue; }
                    if self.props.iter().any(|p| {
                        let offset = (p.pos.floor().as_ivec3() - hearth).abs();
                        offset.x.max(offset.z) <= if p.kind == PropKind::Firepit { 2 } else { 1 }
                    }) { continue; }
                    if self.has_camp_entry(cell, hearth) { return Ok(hearth); }
                    problem = "旗帜附近没有居民能站立的空地";
                }
            }
        }
        Err(problem)
    }

    //为每位玩家创建独立的旗帜和炉火，晋升时按所有者替换。
    pub(crate) fn populate_camp_props(&mut self, owner: u8, banner: IVec3, hearth: IVec3) {
        for (kind, cell, radius, height) in [(PropKind::CampStandard, banner, 0, 4), (PropKind::Firepit, hearth, 1, 2)] {
            let id = self.alloc_entity_id();
            self.terrain.add_collision_box(cell - IVec3::new(radius, 0, radius),
                cell + IVec3::new(radius + 1, height, radius + 1));
            self.props.push(WorldProp {
                id, owner, kind, hearth_uri: None,
                fire: if kind == PropKind::Firepit {
                    crate::firepit::FireState::from_entity(&self.resources, "stonehearth:decoration:firepit")
                } else { crate::firepit::FireState::None },
                pos: cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
                yaw: std::f32::consts::PI,
                scale: 0.1,
            });
        }
    }

    fn populate_natural_resources(
        &mut self,
        cx: i32,
        cz: i32,
        bp: &VanillaWorldBlueprint,
        landing_offset: IVec2,
        mode_mult: f32,
    ) {
        let sx = self.terrain.size_x();
        let sz = self.terrain.size_z();
        let biome = bp.biome;
        let step = FEATURE_BLOCK_SIZE as i32;
        let max_trees = ((2100.0 * mode_mult).round() as usize).max(120);
        let max_berries = ((850.0 * mode_mult).round() as usize).max(60);
        let max_boulders = ((950.0 * mode_mult).round() as usize).max(80);
        let max_plants = ((720.0 * mode_mult).round() as usize).max(50);

        let mut trees = 0usize;
        let mut berries = 0usize;
        let mut boulders = 0usize;
        let mut plants = 0usize;
        let mut near_berries = 0usize;
        let mut near_trees = 0usize;

        let fx_min = landing_offset.x.div_euclid(step).clamp(0, FEAT_W as i32 - 1) as usize;
        let fx_max = (landing_offset.x + sx - 1).div_euclid(step).clamp(0, FEAT_W as i32 - 1) as usize;
        let fz_min = landing_offset.y.div_euclid(step).clamp(0, FEAT_H as i32 - 1) as usize;
        let fz_max = (landing_offset.y + sz - 1).div_euclid(step).clamp(0, FEAT_H as i32 - 1) as usize;

        for fz in fz_min..=fz_max {
            for fx in fx_min..=fx_max {
                let feat = bp.feature_map[fx + fz * FEAT_W];
                if matches!(feat, FeatureCell::None | FeatureCell::WaterShallow | FeatureCell::WaterDeep) {
                    continue;
                }
                let base_x = fx as i32 * step - landing_offset.x;
                let base_z = fz as i32 * step - landing_offset.y;

                match feat {
                    FeatureCell::Tree(density, size_tier) => {
                        if trees >= max_trees {
                            continue;
                        }
                        // 按原版密度与游戏难度决定当前 16×16 森林格内生长 1~2 棵树（沙漠绿洲稀疏自然）
                        let count = if density >= 3 && biome != BiomeKind::Desert && self.next_rand_f32() < 0.55 * mode_mult {
                            2
                        } else if self.next_rand_f32() <= (0.72 * mode_mult).min(1.0) {
                            1
                        } else {
                            0
                        };
                        for k in 0..count {
                            let ox = if count == 2 { if k == 0 { 2 } else { 9 } } else { 2 };
                            let span = if count == 2 { 5 } else { 12 };
                            let x = base_x + ox + (self.next_rand_u32() as i32).rem_euclid(span);
                            let z = base_z + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                            if x < 12 || z < 12 || x >= sx - 12 || z >= sz - 12 {
                                continue;
                            }
                            if (x - cx).pow(2) + (z - cz).pow(2) < 14 * 14 || self.surface_stockpile_at(x, z) {
                                continue;
                            }
                            if !self.terrain.is_dry_ground(x, z) {
                                continue;
                            }
                            let Some(y) = self.terrain.surface_y(x, z) else { continue; };
                            let ground = self.terrain.get(x, y, z);
                            let valid_soil = match biome {
                                // 沙漠金合欢与仙人掌可同时生长于沙地、沙谷盆地与绿洲岸边
                                BiomeKind::Desert => matches!(
                                    ground,
                                    VoxelMaterial::Grass
                                        | VoxelMaterial::GrassEdge1
                                        | VoxelMaterial::GrassEdge2
                                        | VoxelMaterial::GrassHills
                                        | VoxelMaterial::GrassHillsEdge1
                                        | VoxelMaterial::GrassHillsEdge2
                                        | VoxelMaterial::Dirt
                                        | VoxelMaterial::DirtEdge
                                ),
                                _ => matches!(
                                    ground,
                                    VoxelMaterial::Grass
                                        | VoxelMaterial::GrassEdge1
                                        | VoxelMaterial::GrassEdge2
                                        | VoxelMaterial::GrassHills
                                        | VoxelMaterial::GrassHillsEdge1
                                        | VoxelMaterial::GrassHillsEdge2
                                ),
                            };
                            if !valid_soil {
                                continue;
                            }
                            let variant = match size_tier {
                                2 => if self.next_rand_f32() < 0.7 { 0 } else { 2 },
                                1 => (self.next_rand_u32() % 3) as u8,
                                _ => if self.next_rand_f32() < 0.6 { 1 } else { 2 },
                            };
                            let yaw = ((self.next_rand_u32() % 4) as f32) * std::f32::consts::FRAC_PI_2;
                            let scale = 0.78 + self.next_rand_f32() * 0.24;
                            if self.try_spawn_harvest_node(HarvestKind::OakTree(variant), IVec3::new(x, y + 1, z), yaw, scale) {
                                trees += 1;
                                if (x - cx).pow(2) + (z - cz).pow(2) < 68 * 68 {
                                    near_trees += 1;
                                }
                            }
                        }
                    }
                    FeatureCell::Berry => {
                        if berries >= max_berries {
                            continue;
                        }
                        let count = if self.next_rand_f32() < 0.45 * mode_mult { 2 } else { 1 };
                        for _ in 0..count {
                            let x = base_x + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                            let z = base_z + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                            if x < 12 || z < 12 || x >= sx - 12 || z >= sz - 12 {
                                continue;
                            }
                            if (x - cx).pow(2) + (z - cz).pow(2) < 12 * 12 || self.surface_stockpile_at(x, z) {
                                continue;
                            }
                            if !self.terrain.is_dry_ground(x, z) {
                                continue;
                            }
                            let Some(y) = self.terrain.surface_y(x, z) else { continue; };
                            if !self.terrain.is_walkable(x, y + 1, z) {
                                continue;
                            }
                            let yaw = self.next_rand_f32() * std::f32::consts::TAU;
                            if self.try_spawn_harvest_node(HarvestKind::BerryBush, IVec3::new(x, y + 1, z), yaw, 0.16) {
                                berries += 1;
                                if (x - cx).pow(2) + (z - cz).pow(2) < 68 * 68 {
                                    near_berries += 1;
                                }
                            }
                        }
                    }
                    FeatureCell::Plant => {
                        if plants >= max_plants || self.next_rand_f32() > (0.42 * mode_mult).min(1.0) {
                            continue;
                        }
                        let x = base_x + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                        let z = base_z + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                        if x < 12 || z < 12 || x >= sx - 12 || z >= sz - 12 {
                            continue;
                        }
                        if (x - cx).pow(2) + (z - cz).pow(2) < 14 * 14 || self.surface_stockpile_at(x, z) {
                            continue;
                        }
                        if !self.terrain.is_dry_ground(x, z) {
                            continue;
                        }
                        let Some(y) = self.terrain.surface_y(x, z) else { continue; };
                        if !self.terrain.is_walkable(x, y + 1, z) {
                            continue;
                        }
                        let yaw = self.next_rand_f32() * std::f32::consts::TAU;
                        if self.try_spawn_harvest_node(HarvestKind::Silkweed, IVec3::new(x, y + 1, z), yaw, 0.11) {
                            plants += 1;
                        }
                    }
                    FeatureCell::Boulder(tier) => {
                        if boulders >= max_boulders || self.next_rand_f32() > (0.58 * mode_mult).min(1.0) {
                            continue;
                        }
                        let x = base_x + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                        let z = base_z + 2 + (self.next_rand_u32() as i32).rem_euclid(12);
                        if x < 12 || z < 12 || x >= sx - 12 || z >= sz - 12 {
                            continue;
                        }
                        if (x - cx).pow(2) + (z - cz).pow(2) < 16 * 16 || self.surface_stockpile_at(x, z) {
                            continue;
                        }
                        if !self.terrain.is_dry_ground(x, z) {
                            continue;
                        }
                        let Some(y) = self.terrain.surface_y(x, z) else { continue; };
                        if !self.terrain.is_walkable(x, y + 1, z) {
                            continue;
                        }
                        if self.try_spawn_harvest_node(HarvestKind::Boulder(tier), IVec3::new(x, y + 1, z), 0.0, 1.0) {
                            boulders += 1;
                        }
                    }
                    _ => {}
                }
            }
        }

        // 若选址落在沙漠纯沙原等极端位置，在营地附近补充少量起步浆果/仙人掌与枯木保障前 2 天生存
        if near_berries < 8 {
            self.spawn_scatter_nodes(cx, cz, 8 - near_berries, 14, HarvestKind::BerryBush, 0.16);
        }
        if near_trees < 4 {
            self.spawn_scatter_nodes(cx, cz, 4 - near_trees, 18, HarvestKind::OakTree(1), 0.85);
        }
        if plants < 30 {
            self.spawn_scatter_nodes(cx, cz, 30 - plants, 16, HarvestKind::Silkweed, 0.11);
        }
    }

    fn spawn_scatter_nodes(
        &mut self,
        cx: i32,
        cz: i32,
        target: usize,
        min_camp_dist: i32,
        kind: HarvestKind,
        scale: f32,
    ) {
        let sx = self.terrain.size_x();
        let sz = self.terrain.size_z();
        let mut count = 0usize;
        for _ in 0..(target * 16) {
            if count >= target {
                break;
            }
            let angle = self.next_rand_f32() * std::f32::consts::TAU;
            let dist = min_camp_dist as f32 + self.next_rand_f32() * 48.0;
            let x = (cx as f32 + angle.cos() * dist).round() as i32;
            let z = (cz as f32 + angle.sin() * dist).round() as i32;
            if x < 14 || z < 14 || x >= sx - 14 || z >= sz - 14 {
                continue;
            }
            if (x - cx).pow(2) + (z - cz).pow(2) < min_camp_dist * min_camp_dist
                || self.surface_stockpile_at(x, z)
            {
                continue;
            }
            if !self.terrain.is_dry_ground(x, z) {
                continue;
            }
            let Some(y) = self.terrain.surface_y(x, z) else { continue; };
            if !self.terrain.is_walkable(x, y + 1, z) {
                continue;
            }
            let yaw = self.next_rand_f32() * std::f32::consts::TAU;
            if self.try_spawn_harvest_node(kind, IVec3::new(x, y + 1, z), yaw, scale) {
                count += 1;
            }
        }
    }

    //按本城名册依次落位，方向与旗帜一致。
    pub(crate) fn spawn_member_at(&mut self, owner: u8, cell: IVec3, member: &RosterMember) {
        let baseline = self.happiness_baseline();
        let id = self.alloc_entity_id();
        let yaw = std::f32::consts::PI;
        let anim_time = self.next_rand_f32() * 4.0;
        let idle_timer = 0.2 + self.next_rand_f32() * 1.5;
        let outfit_style = if member.outfit_style == OutfitStyle::JobDefault {
            Self::default_kingdom_outfit(self.player_kingdom(owner))
        } else {
            member.outfit_style
        };
        let mut hist = vec![0u8; self.workshops.len()];
        hist[JobId::Worker.index()] = 1;
        let attributes = self.roll_attributes();
        let max_hp = citizen_max_hp(member.body, &hist, attributes, 0.0) * Citizen::appetite(&member.extra_traits);
        self.add_pioneer(Citizen {
            id,
            owner,
            name: member.name.clone(),
            role: JobId::Worker.label().to_string(),
            race: member.race,
            outfit_style,
            job: JobId::Worker,
            job_level: 1,
            job_xp: 0.0,
            attributes,
            protection_ticks: vec![0; hist.len()],
            job_levels_history: hist,
            allowed_jobs: None,
            work_orders: WorkOrderFlags::default(),
            working_for: None,
            saved_work_orders: Default::default(),
            promotion_order: None,
            gender: member.gender,
            mind: member.mind,
            body: member.body,
            spirit: member.spirit,
            trait_effects: crate::entity::TraitEffects::collect(&self.resources, &member.traits, &member.extra_traits),
            traits: member.traits.clone(),
            work_speed: 1.0,
            appearance_id: member.appearance_id(),
            golem: None,
            home_cell: cell,
            pos: cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
            yaw,
            anim_state: AnimState::Idle,
            anim_time,
            prev_anim_state: AnimState::Idle,
            prev_anim_time: anim_time,
            anim_blend: 1.0,
            path: Default::default(),
            move_speed: crate::embark::RosterMember::move_speed_for_body(member.body),
            idle_timer,
            path_fail_streak: 0,
            idle_rounds: 0,
            carrying: None,
            carrying_quality: Default::default(),
            carrying_maker: None,
            carrying_component: None,
            carrying_food: Default::default(),
            carrying_voxels: 0,
            carrying_reserve: None,
            backpack: Vec::new(),
            craft_pack: Vec::new(),
            haul_stops: Vec::new(),
            held_tool: None,
            task: CitizenTask::Idle,
            party: None,
            hp: max_hp,
            max_hp,
            guts_ticks: 0,
            guts: self.resources.max_guts(),
            rescue_reserved_by: None,
            rescue_requested: false,
            recuperating_on_ground: false,
            gear: EquippedGear::default(),
            attack_cd: 0.0,
            cleric: Default::default(),
            food_energy: self.resources.meal_rules().initial,
            sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
            happiness: baseline,
            morale_target: baseline,
            journal: Default::default(),
            environment: Default::default(),
            teleport_day: None,
            thoughts: Vec::new(),
            bubble: None,
            extra_traits: member.extra_traits.clone(),
            social_satisfaction: self.resources.social_rules().human.initial(id),
            prayer_need: 0,
            social_timer: 0.0,
            prayer_timer: 1.0,
            preferences: crate::survival::ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761)),
            last_appeal_pos: [0.0; 3],
            last_appeal_score: 0.0,
            conversation: None,
            buffs: Default::default(),
            melee: Default::default(),
            attack_recovery: 0.0,
            courage_pulse: None,
            tonic_cd_hours: 0.0,
        });
    }

    //扩编队员使用名册和老兵落位后剩余的站位。
    pub(crate) fn spawn_extra_colonists(&mut self, cells: &[IVec3]) {
        let baseline = self.happiness_baseline();
        const FIRST_NAMES: [&str; 16] = [
            "阿伦", "布兰", "塞德里克", "多林", "埃里克", "芬恩", "加雷斯", "哈罗德",
            "伊万", "乔纳", "凯尔", "莱昂", "马库斯", "诺亚", "奥利弗", "罗兰",
        ];

        for (spawned, &home_cell) in cells.iter().enumerate() {
            let id = self.alloc_entity_id();
            let name = format!("{} #{}", FIRST_NAMES[spawned % FIRST_NAMES.len()], spawned + 1);
            let gender = if (spawned & 1) == 0 {
                CitizenGender::Male
            } else {
                CitizenGender::Female
            };
            let appearance_id = match gender {
                CitizenGender::Male => spawned % 8,
                CitizenGender::Female => 8 + (spawned % 8),
            };
            let (mind, body, spirit) = self.roll_kingdom_attributes(self.kingdom);
            let tr = TraitId::ALL[(self.next_rand_u32() as usize) % TraitId::ALL.len()];
            let yaw = std::f32::consts::PI;
            let speed = 3.2 + (body as f32 - 3.0) * 0.14;
            let work_speed = 1.0;
            let anim_time = self.next_rand_f32() * 4.0;
            let idle_timer = 0.2 + self.next_rand_f32() * 4.0;
            let race = match spawned % 10 {
                7 => CitizenRace::Rabbit,
                8 => CitizenRace::Orc,
                9 => CitizenRace::Goblin,
                _ => CitizenRace::Human,
            };
            let job = JobId::Worker;
            let outfit_style = if job == JobId::Worker {
                match spawned % 5 {
                    0 => Self::default_kingdom_outfit(self.kingdom),
                    1 => OutfitStyle::Fine,
                    2 => OutfitStyle::Winter,
                    _ => OutfitStyle::JobDefault,
                }
            } else {
                OutfitStyle::JobDefault
            };
            let mut hist = vec![0u8; self.workshops.len()];
            hist[JobId::Worker.index()] = 1;
            hist[job.index()] = 1;

            let attributes = self.roll_attributes();
            let max_hp = citizen_max_hp(body, &hist, attributes, self.benefits_at(0, job, hist[job.index()]).battle.stamina);
            self.add_pioneer(Citizen {
                id,
                owner: 0,
                name,
                role: job.label().to_string(),
                race,
                outfit_style,
                job,
                job_level: 1,
                job_xp: 0.0,
                attributes,
                protection_ticks: vec![0; hist.len()],
                job_levels_history: hist,
                allowed_jobs: None,
                work_orders: WorkOrderFlags::default(),
                working_for: None,
                saved_work_orders: Default::default(),
                promotion_order: None,
                gender,
                mind,
                body,
                spirit,
                trait_effects: crate::entity::TraitEffects::collect(&self.resources, &[tr], &[]),
                traits: vec![tr],
                work_speed,
                appearance_id,
                golem: None,
                home_cell,
                pos: home_cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5),
                yaw,
                anim_state: AnimState::Idle,
                anim_time,
                prev_anim_state: AnimState::Idle,
                prev_anim_time: anim_time,
                anim_blend: 1.0,
                path: Default::default(),
                move_speed: speed,
                idle_timer,
                path_fail_streak: 0,
                idle_rounds: 0,
                carrying: None,
                carrying_quality: Default::default(),
                carrying_maker: None,
                carrying_component: None,
                carrying_food: Default::default(),
                carrying_voxels: 0,
                carrying_reserve: None,
                backpack: Vec::new(),
                craft_pack: Vec::new(),
                haul_stops: Vec::new(),
                held_tool: None,
                task: CitizenTask::Idle,
                party: if job.is_combat() { Some(0) } else { None },
                hp: max_hp,
                max_hp,
                guts_ticks: 0,
                guts: self.resources.max_guts(),
                rescue_reserved_by: None,
                rescue_requested: false,
                recuperating_on_ground: false,
                gear: EquippedGear::default(),
                attack_cd: 0.0,
                cleric: Default::default(),
                food_energy: self.resources.meal_rules().initial,
                sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
                happiness: baseline,
                morale_target: baseline,
                journal: Default::default(),
                environment: Default::default(),
                teleport_day: None,
                thoughts: Vec::new(),
                bubble: None,
                extra_traits: Vec::new(),
                social_satisfaction: self.resources.social_rules().human.initial(id),
                prayer_need: 0,
                social_timer: 0.0,
                prayer_timer: 1.0,
                preferences: crate::survival::ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761)),
                last_appeal_pos: [0.0; 3],
                last_appeal_score: 0.0,
                conversation: None,
                buffs: Default::default(),
                melee: Default::default(),
                attack_recovery: 0.0,
                courage_pulse: None,
                tonic_cd_hours: 0.0,
            });
        }
    }

    //给指定的可用采集点派发任务。
    pub fn request_harvest_node(&mut self, owner: u8, node_id: u32) -> bool {
        let Some(i) = self.harvest_index.ids.get(node_id) else { return false; };
        let node = &mut self.harvest_nodes[i];
        if !node.can_harvest(&self.resources) || node.harvest_owner.is_some() { return false; }
        self.harvest_index.set_marked(node, Some(owner));
        true
    }

    //撤销指定采集点的标记和预约。
    pub fn cancel_harvest_node(&mut self, owner: u8, node_id: u32) -> bool {
        let Some(i) = self.harvest_index.ids.get(node_id) else { return false; };
        let node = &mut self.harvest_nodes[i];
        if node.harvest_owner != Some(owner) { return false; }
        if node.clear_permanently { self.installation_site_revision = None; }
        self.harvest_index.set_marked(node, None);
        true
    }

    //框选只标记已能产出资源的植株或矿石。
    pub fn mark_harvest_rect(&mut self, owner: u8, a: IVec2, b: IVec2) -> usize {
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_z = a.y.min(b.y);
        let max_z = a.y.max(b.y);
        let mut marked = 0usize;
        for node in &mut self.harvest_nodes {
            if node.can_harvest(&self.resources)
                && node.harvest_owner.is_none()
                && node.cell.x >= min_x
                && node.cell.x <= max_x
                && node.cell.z >= min_z
                && node.cell.z <= max_z
            {
                self.harvest_index.set_marked(node, Some(owner));
                marked += 1;
            }
        }
        marked
    }

    // 框选取消采集指令
    pub fn cancel_orders_rect(&mut self, owner: Option<u8>, a: IVec2, b: IVec2) -> usize {
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_z = a.y.min(b.y);
        let max_z = a.y.max(b.y);
        let mut cleared = 0usize;
        for node in &mut self.harvest_nodes {
            if node.harvest_owner.is_some_and(|id| owner.is_none_or(|o| id == o))
                && node.cell.x >= min_x
                && node.cell.x <= max_x
                && node.cell.z >= min_z
                && node.cell.z <= max_z
            {
                if node.clear_permanently { self.installation_site_revision = None; }
                self.harvest_index.set_marked(node, None);
                cleared += 1;
            }
        }
        cleared
    }

    //地面分区按地表楼层互斥，地下和楼上的仓位不占用这块地。
    pub(crate) fn surface_stockpile_at(&self, x: i32, z: i32) -> bool {
        !self.stockpile_lookup.is_empty() && self.terrain.surface_y(x, z)
            .is_some_and(|y| self.stockpile_lookup.contains_key(&IVec3::new(x, y + 1, z)))
    }

    //按收货规则释放已入库物资，以及正在前往本仓库的失效预约。
    pub fn update_stockpile_filter(&mut self, zone_id: u32, filter: StockpileFilter) {
        let Some(zone) = self.stockpile_zones.iter_mut().find(|z| z.id == zone_id) else { return };
        let owner = zone.owner;
        let previous = std::mem::replace(&mut zone.filter, filter);
        if previous == filter { return; }
        if filter.mask & !previous.mask != 0 { self.stockpile_opened(owner, filter); }
        for item in &mut self.dropped_items {
            if filter.accepts(item.kind, &self.resources) {
                continue;
            }
            if let Some(idx) = item.stored_slot
                && self.stockpile_slots[idx].zone_id == zone_id
            {
                self.stockpile_slots[idx].occupied_by = None;
                item.harvest_owner = Some(owner);
                item.haul_retry_at = 0.0;
                item.stored_slot = None;
            }
        }
        for i in 0..self.citizens.len() {
            let citizen = &mut self.citizens[i];
            if let Some(&mut idx) = citizen.task.haul_slot_mut()
                && !crate::hauling::is_container_slot(idx)
                && self.stockpile_slots[idx].zone_id == zone_id
            {
                if let CitizenTask::CraftDelivery(dest) = citizen.task {
                    dest.recheck(self, i);
                } else {
                    crate::hauling::recheck(self, i, idx);
                }
            }
        }
        self.restock_ground_in_zone(zone_id);
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //箱柜和堆场被移除时，工匠重选货源或目的地。普通搬运还需解除沿途的取货预约。
    fn storage_removed(&mut self, i: usize) {
        match self.citizens[i].task {
            CitizenTask::CraftDelivery(dest) => dest.reroute(self, i),
            CitizenTask::WorkSupply(trip) => trip.reroute(self, i),
            CitizenTask::HaulPickup { slot_idx, .. } | CitizenTask::PickingUp { slot_idx, .. }
            | CitizenTask::HaulDeliver { slot_idx } | CitizenTask::PuttingDown { slot_idx, .. } => {
                crate::hauling::reroute(self, i, slot_idx);
            }
            _ => interrupt_citizen_task(self, i, false),
        }
    }

    //主动撤销时整区放开，物资留在原地并保留所属城镇。
    pub fn remove_stockpile_zone(&mut self, zone_id: u32) {
        if !self.stockpile_zones.iter().any(|z| z.id == zone_id) { return; }
        self.remove_stockpile_slots(|_, slot| slot.zone_id == zone_id);
    }

    //先用旧下标退还整趟预约，再一起重排货位、居民行程和存货下标。
    pub(crate) fn remove_stockpile_slots(&mut self, remove: impl Fn(usize, &StockpileSlot) -> bool) {
        let mut next = 0;
        let mut remaining = HashSet::new();
        let remap: Vec<_> = self.stockpile_slots.iter().enumerate().map(|(i, slot)| {
            if remove(i, slot) { return None; }
            remaining.insert(slot.zone_id);
            let index = next;
            next += 1;
            Some(index)
        }).collect();
        for i in 0..self.citizens.len() {
            let c = &mut self.citizens[i];
            let Some(slot) = c.task.haul_slot_mut() else { continue };
            if crate::hauling::is_container_slot(*slot) { continue; }
            if let Some(new_idx) = remap[*slot] && c.haul_stops.iter().all(|s| remap[s.slot_idx].is_some()) {
                *slot = new_idx;
                for stop in &mut c.haul_stops {
                    stop.slot_idx = remap[stop.slot_idx].expect("所有顺路货位仍在");
                }
            } else {
                self.storage_removed(i);
            }
        }
        for item in &mut self.dropped_items {
            let Some(idx) = item.stored_slot else { continue };
            item.stored_slot = remap[idx];
            if item.stored_slot.is_none() {
                let zone = self.stockpile_slots[idx].zone_id;
                item.harvest_owner = Some(self.stockpile_zones.iter().find(|z| z.id == zone).expect("货位所属堆场").owner);
                item.haul_retry_at = 0.0;
            }
        }
        self.stockpile_zones.retain(|zone| remaining.contains(&zone.id));
        let mut i = 0;
        self.stockpile_slots.retain(|_| {
            let keep = remap[i].is_some();
            i += 1;
            keep
        });
        self.rebuild_stockpile_lookup();
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //货位使用物品所在格，楼下或楼上的同一列属于另一块分区。
    pub fn stockpile_zone_at(&self, cell: IVec3) -> Option<u32> {
        self.stockpile_lookup.get(&cell).map(|&i| self.stockpile_slots[i].zone_id)
    }

    //牧场与猎场只占用划区时的平面，避免开挖后占用下层空地。
    pub(crate) fn animal_zone_at(&self, cell: IVec3) -> bool {
        self.pasture_zones.iter().any(|p| p.contains(cell))
            || self.trapping_zones.iter().any(|p| cell.y == p.floor_y
                && cell.x >= p.min_xz.x && cell.x <= p.max_xz.x && cell.z >= p.min_xz.y && cell.z <= p.max_xz.y)
    }

    //猎场可以覆盖岩地，牧场仍限草地和泥土。树木和动物不妨碍划区。
    pub fn animal_zone_floor(&self, x: i32, z: i32, trapping: bool) -> Option<i32> {
        let y = self.terrain.surface_y(x, z)?;
        let ground = self.terrain.get(x, y, z);
        (self.terrain.is_dry_ground(x, z) && (is_farmable_terrain(ground) || trapping && is_rock_material(ground))
            && !self.surface_stockpile_at(x, z) && !self.farm_lookup.contains(&(x, z))
            && !self.animal_zone_at(IVec3::new(x, y + 1, z))).then_some(y + 1)
    }

    //预览和服务器创建共用整块检查，禁止把高低不同的地表拼成一个围栏。
    pub fn animal_zone_center(&self, a: IVec2, b: IVec2, trapping: bool) -> Option<IVec3> {
        if !(9..=49).contains(&a.x.abs_diff(b.x)) || !(9..=49).contains(&a.y.abs_diff(b.y)) {
            return None;
        }
        let (lo, hi) = (a.min(b), a.max(b));
        let y = self.animal_zone_floor(lo.x, lo.y, trapping)?;
        for z in lo.y..=hi.y {
            for x in lo.x..=hi.x {
                if self.animal_zone_floor(x, z, trapping) != Some(y) { return None; }
            }
        }
        let center = lo + (hi - lo) / 2;
        Some(IVec3::new(center.x, y, center.y))
    }

    //依次统计岩、草、土，占地相同时保留先达到最高数的地表。
    pub(crate) fn rocky_trapping_ground(&self, lo: IVec2, hi: IVec2, y: i32) -> bool {
        let mut counts = [0; 3];
        let (mut max, mut rocky) = (0, false);
        for x in lo.x..=hi.x {
            for z in lo.y..=hi.y {
                let ground = self.terrain.get(x, y, z);
                let kind = if is_rock_material(ground) { 0 } else if is_grass_material(ground) { 1 } else { 2 };
                counts[kind] += 1;
                if counts[kind] > max { max = counts[kind]; rocky = kind == 0; }
            }
        }
        rocky
    }

    //只允许在干燥且上方无实体碰撞的草地和泥土上划田。
    pub fn farm_floor(&self, x: i32, z: i32) -> Option<i32> {
        let y = self.terrain.surface_y(x,z)?;
        let blocked = self.props.iter().any(|p| {
            let px = p.pos.x.floor() as i32;
            let pz = p.pos.z.floor() as i32;
            match p.kind {
                PropKind::Firepit => (x-px).abs() <= 1 && (z-pz).abs() <= 1,
                PropKind::CampStandard => x == px && z == pz,
            }
        });
        (self.terrain.is_dry_ground(x, z) && !self.surface_stockpile_at(x, z)
            && !self.farm_lookup.contains(&(x,z)) && !self.animal_zone_at(IVec3::new(x, y + 1, z)) && !blocked
            && is_farmable_terrain(self.terrain.get(x,y,z)) && !self.terrain.is_blocked(x,y+1,z))
            .then_some(y+1)
    }

    //为本城登记一块完整的矩形农田。
    pub fn create_farm_rect(&mut self, a: IVec2, b: IVec2) -> Option<u32> {
        self.create_farm_rect_owned(0, a, b)
    }

    //服务器重新检查整块矩形，防止另一名玩家先占用了其中一格。
    pub fn create_farm_rect_owned(&mut self, owner: u8, a: IVec2, b: IVec2) -> Option<u32> {
        if self.farm_endpoint(a, b)? != b { return None; }
        let y = self.farm_floor(a.x, a.y)?;
        let min_x = a.x.min(b.x);
        let max_x = a.x.max(b.x);
        let min_z = a.y.min(b.y);
        let max_z = a.y.max(b.y);

        //只有未阻塞选区的低矮植被需要在翻土前清理。
        self.clear_harvest_obstacles(owner, IVec3::new(min_x, y, min_z), IVec3::new(max_x, y, max_z));

        let zone_id = self.alloc_entity_id();
        let zone_num = self.farm_zones.len() + 1;
        self.farm_zones.push(FarmZone {
            owner,
            id: zone_id,
            name: format!("农田 #{zone_num}"),
            crop: None,
            has_set_crop: false,
            origin_xz: IVec2::new(min_x, min_z),
            size_xz: IVec2::new(max_x - min_x + 1, max_z - min_z + 1),
        });

        self.spatial.layout.plots += 1;
        for z in min_z..=max_z {
            for x in min_x..=max_x {
                self.farm_lookup.insert((x, z));
                self.farm_plots.push(FarmPlotCell {
                    owner,
                    zone_id,
                    cell: IVec3::new(x, y, z),
                    is_furrow: (x - min_x) % 2 == 1,
                    state: FarmPlotState::Untilled,
                    reserved_by: None,
                });
            }
        }
        self.farm_requests[owner as usize] = true;
        Some(zone_id)
    }

    //挥锄翻土时将表层草皮体素清理转为裸露泥土，并记录地形差分
    pub fn clear_surface_grass_to_dirt(&mut self, plot_cell: IVec3) {
        let ground = IVec3::new(plot_cell.x, plot_cell.y - 1, plot_cell.z);
        if is_grass_material(self.terrain.get(ground.x, ground.y, ground.z)) {
            self.set_terrain_voxel(ground, VoxelMaterial::Dirt);
        }
    }

    //移民也只抽一至两项特质，允许移民专属条目且不占用开拓者的首选特质。
    pub(crate) fn immigrant_traits(&mut self, gender: CitizenGender) -> (Vec<crate::embark::TraitId>, Vec<String>) {
        let vanilla = self.resources.vanilla.clone();
        crate::embark::roll_traits(gender, vanilla.as_deref(), None, || self.next_rand_u32())
    }

    //记录地形差分，挖开的承重格留到本步结束后统一处理。
    pub fn set_terrain_voxel(&mut self, cell: IVec3, mat: VoxelMaterial) -> bool {
        let prior = crate::hydrology::get_mass(self, cell);
        let removed = !mat.is_solid() && self.terrain.get(cell.x, cell.y, cell.z).is_solid();
        if self.terrain.set_voxel(cell, mat) {
            if removed { self.spatial.opened_floors.insert(cell + IVec3::Y); }
            self.record_voxel_diff(cell, mat);
            crate::hydrology::terrain_changed(self, cell, mat, prior);
            true
        } else {
            false
        }
    }

    //按农田编号设置作物，直接创建城镇时也要检查解锁条件。
    pub fn set_farm_crop(&mut self, zone_id: u32, crop: Option<CropId>) -> bool {
        self.farm_zones.iter().position(|z| z.id == zone_id)
            .is_some_and(|idx| self.set_field_choice(idx, crop).is_ok())
    }

    //换种和休耕只撤回本田的播种预约，保留已长出的植株和进行中的采收。
    pub(crate) fn set_field_choice(&mut self, idx: usize, crop: Option<CropId>) -> Result<(), crate::farming::FarmChangeError> {
        let zone_id = self.farm_zones[idx].id;
        if let Some(cid) = crop {
            self.check_crop(self.farm_zones[idx].owner, cid)?;
        }
        if self.farm_zones[idx].crop != crop {
            for i in 0..self.citizens.len() {
                if let CitizenTask::FarmWork { plot_idx, kind: crate::FarmWorkKind::Plant, .. } = self.citizens[i].task
                    && self.farm_plots[plot_idx].zone_id == zone_id {
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                }
            }
            self.farm_zones[idx].crop = crop;
            if crop.is_some() { self.farm_requests[self.farm_zones[idx].owner as usize] = true; }
        }
        self.farm_zones[idx].has_set_crop = true;
        Ok(())
    }

    //拆田前放下已采的货物，随后重排其余田地的预约下标。
    pub fn remove_farm_zone(&mut self, zone_id: u32) {
        for i in 0..self.citizens.len() {
            if let CitizenTask::FarmWork { plot_idx, .. } = self.citizens[i].task
                && self.farm_plots[plot_idx].zone_id == zone_id {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
        self.farm_zones.retain(|z| z.id != zone_id);
        let mut old_to_new: Vec<Option<usize>> = Vec::with_capacity(self.farm_plots.len());
        let mut kept = Vec::with_capacity(self.farm_plots.len());
        for plot in self.farm_plots.drain(..) {
            if plot.zone_id == zone_id {
                self.farm_lookup.remove(&(plot.cell.x, plot.cell.z));
                old_to_new.push(None);
            } else {
                old_to_new.push(Some(kept.len()));
                kept.push(plot);
            }
        }
        self.farm_plots = kept;
        self.crop_growth.rebuild(&self.farm_plots);
        self.spatial.layout.plots += 1;

        for c in &mut self.citizens {
            if let CitizenTask::FarmWork { plot_idx, .. } = &mut c.task {
                *plot_idx = old_to_new[*plot_idx].expect("已撤销农田的任务应先释放");
            }
        }
    }

    // 查询指定格所属的农田 ID
    pub fn farm_zone_at(&self, cell: IVec3) -> Option<u32> {
        self.farm_plots
            .iter()
            .find(|p| p.cell.x == cell.x && p.cell.z == cell.z)
            .map(|p| p.zone_id)
    }

    //按地表中心确定模板基准高度，供预置城镇建造使用。
    pub fn place_building_blueprint(&mut self, bp: &CompiledBlueprint, origin_xz: IVec2) -> Option<u32> {
        let y = self.terrain.surface_y(origin_xz.x + bp.size.x / 2, origin_xz.y + bp.size.z / 2)?;
        let origin = IVec3::new(origin_xz.x, y + i32::from(!bp.sunk_floor), origin_xz.y);
        self.plan_blueprint(0, bp, origin).ok()
    }


    //清障期间暂停后重新核对地形与植株，只恢复现场作业，不重复提交工坊订单。
    pub fn toggle_building_pause(&mut self, owner: u8, site_id: u32) -> bool {
        let Some(index) = self.building_index(site_id).filter(|&i| self.buildings[i].owner == owner) else {
            return false;
        };
        let site = &mut self.buildings[index];
        match site.phase {
            ConstructionPhase::Paused => {
                site.phase = site.paused_resume_phase.take().unwrap_or(ConstructionPhase::Building);
                site.plan.request_workers = true;
                site.missing_reason = None;
                site.unreachable_cells.clear();
                if site.phase == ConstructionPhase::Clearing {
                    self.prepare_blueprint_ground(index);
                }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                true
            }
            ConstructionPhase::Clearing
            | ConstructionPhase::Building
            | ConstructionPhase::PlacingFixtures
            | ConstructionPhase::TeardownScaffolding => {
                site.paused_resume_phase = Some(site.phase);
                site.phase = ConstructionPhase::Paused;
                //工人归还预约后，原来的缺料和断路位置不再代表现场。
                site.missing_reason = None;
                site.unreachable_cells.clear();
                crate::build_scheduler::cancel_site_jobs(self, site_id);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                true
            }
            _ => false,
        }
    }

    //登记待安装的实体，并标记落点上的植株供工人清理。
    pub fn place_furniture_blueprint(
        &mut self,
        owner: u8,
        uri: String,
        cell: IVec3,
        yaw: f32,
        blocks_walk: bool,
    ) -> u32 {
        let id = self.alloc_entity_id();
        let mut furn = PlacedFurniture::new(id, uri, cell, yaw, false, blocks_walk, None);
        furn.owner = owner;
        self.clear_installation_plants(&furn);
        furn.init_storage(&self.resources);
        self.furniture.push(furn);
        self.spatial.layout.furniture += 1;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        id
    }

    //安全移除指定下标的家具并同步重映射所有箱柜搬运槽位下标，避免移除后越界崩溃
    pub(crate) fn remove_furniture_raw(&mut self, idx: usize) -> PlacedFurniture {
        let id = self.furniture[idx].id;
        crate::work_supplies::release_workbench(self, id);
        let mut to_interrupt = Vec::new();
        let mut changed_sources = Vec::new();
        for (ci, c) in self.citizens.iter_mut().enumerate() {
            //取货前移走箱柜时直接换货源，已经领到的材料继续送往工地。
            if let CitizenTask::WorkSupply(trip) = c.task && c.carrying.is_none()
                && trip.box_pickup().is_some_and(|(source, _, _)| source == id) {
                to_interrupt.push(ci);
                continue;
            }
            if let CitizenTask::ModWork { activity, .. } = c.task
                && (activity.station == Some(id) || activity.box_pickup().is_some_and(|(source, _, _)| source == id)) {
                to_interrupt.push(ci);
                continue;
            }
            //防御设施被摧毁时，立即取消在途和已经开工的维修。
            if matches!(c.task, CitizenTask::RepairSiege { furniture_id, .. } if furniture_id == id) {
                to_interrupt.push(ci);
                continue;
            }
            //取消安装时同步停止取件和回程，避免居民继续走向已删除的蓝图。
            if self.furniture[idx].reserved_by == Some(c.id) && matches!(c.task, crate::CitizenTask::BuildWork {
                kind: crate::building::BuildWorkKind::BuildStandaloneFurniture { furn_id }, ..
            } if furn_id == id) {
                to_interrupt.push(ci);
                continue;
            }
            if c.haul_sources().any(|s| match s {
                crate::entity::HaulSource::Box { id: from, .. } => from == id,
                //正常收起时已交接预约，只有外部移除才会丢失货源。
                crate::entity::HaulSource::Deployed { id: from, .. } =>
                    from == id && self.furniture[idx].reserved_by == Some(c.id),
                _ => false,
            }) {
                changed_sources.push(ci);
            }
            if let Some(slot_idx) = c.task.haul_slot_mut()
                && crate::hauling::is_container_slot(*slot_idx)
            {
                let fidx = crate::hauling::decode_container_idx(*slot_idx);
                if fidx == idx {
                    to_interrupt.push(ci);
                } else if fidx > idx {
                    *slot_idx = crate::hauling::CONTAINER_DEST_FLAG | (fidx - 1);
                    for stop in &mut c.haul_stops { stop.slot_idx = *slot_idx; }
                }
            }
        }
        for ci in to_interrupt {
            self.storage_removed(ci);
        }
        //原预约释放后再删除箱柜，防止占用数误扣到后一只箱子。
        let removed = self.furniture.remove(idx);
        removed.sync_occupancy(&mut self.terrain, &self.resources, false);
        //新下标生效后再剔除消失的取货点，避免释放相邻箱柜的容量。
        for ci in changed_sources {
            if let Some(&mut slot) = self.citizens[ci].task.haul_slot_mut() {
                crate::hauling::recheck(self, ci, slot);
            }
        }
        //突发移除没有搬迁预告，在实体离开列表后再挑选替代床位或货源。
        if removed.built && (removed.is_bed || removed.storage.is_some()) {
            crate::survival_tasks::redirect_furniture_users(self, |target| target == removed.id);
        }
        //床位腾空后再检查落脚点，避免伤员被留在半空或床的占地内。
        if removed.is_bed && let Some(id) = removed.occupant_citizen
            && let Some(i) = self.citizens.iter().position(|c| c.id == id && c.is_incapacitated()) {
            crate::survival_tasks::evacuate_patient(self, i, &removed);
        }
        if removed.built {
            //原件在取货前被收起或损毁时一并取消搬迁，不能凭空再掉落一个成品。
            if let Some(to) = self.furniture.iter().position(|f|
                f.delivery == crate::installation::Delivery::Relocating(removed.id)) {
                self.remove_furniture_raw(to);
            }
        }
        self.spatial.layout.furniture += 1;
        removed
    }

    //取消蓝图归还预约，拆除已交付的家具则在现场留下对应成品。
    pub fn remove_furniture(&mut self, furn_id: u32) {
        if self.summoner_locked(furn_id) { return; }
        if let Some(idx) = self.furniture.iter().position(|f| f.id == furn_id) {
            if self.furniture[idx].treasure.is_some() { return; }
            if let crate::installation::Delivery::Carrying(who) = self.furniture[idx].delivery {
                self.return_installation(furn_id, who);
            }
            let mut f = self.remove_furniture_raw(idx);
            if matches!(f.delivery, crate::installation::Delivery::AwaitingReplacement
                | crate::installation::Delivery::Relocating(_) | crate::installation::Delivery::Carrying(_)) {
                self.ledger.mark_dirty();
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                return;
            }
            if let crate::installation::Delivery::Waiting(source) = f.delivery {
                //搬迁中途取消时，原件已落在工人脚边，箱中物品仍和原件在一起。
                if f.storage.is_some() && let Some(cell) = self.delivery_cell(source) { f.cell = cell; }
                self.cancel_installation(f.id, source);
            } else if let Some(id) = self.resources.find(&f.uri) {
                let at = crate::scheduler::place_owned_resource(self, id, f.cell, None, Some(f.owner));
                let item = &mut self.dropped_items[at];
                item.quality = f.quality;
                item.maker = f.maker;
                item.component_id = f.component_id.or(item.component_id);
            } else {
                *self.reserve_entry(f.owner, &crate::crafting::craft_key_for_uri(&f.uri)) += 1;
            }
            self.empty_removed_storage(f);
            self.ledger.mark_dirty();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    // 供外部命令或 Lua 脚本在指定坐标周围投放资源掉落物
    pub fn spawn_resource_drops(&mut self, center_xz: IVec2, kind: ResourceId, count: usize) {
        let y = self.terrain.surface_y(center_xz.x, center_xz.y).unwrap_or(13) + 1;
        spawn_drops_around(self, IVec3::new(center_xz.x, y, center_xz.y), kind, count);
    }

    // 供外部命令或 Lua 脚本在营地旁招募新居民
    pub fn spawn_single_citizen(&mut self, name: String, role: String) -> Option<u32> {
        let baseline = self.happiness_baseline();
        let cx = self.camp_center.x.floor() as i32;
        let cz = self.camp_center.z.floor() as i32;
        for r in 2..=12i32 {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs() != r && dz.abs() != r {
                        continue;
                    }
                    let x = cx + dx;
                    let z = cz + dz;
                    if let Some(sy) = self.terrain.surface_y(x, z)
                        && self.terrain.is_walkable(x, sy + 1, z)
                    {
                        let id = self.alloc_entity_id();
                        let appearance_id = (self.next_rand_u32() as usize) % APPEARANCE_PRESETS.len();
                        let gender = if APPEARANCE_PRESETS[appearance_id].is_female {
                            CitizenGender::Female
                        } else {
                            CitizenGender::Male
                        };
                        let tr = TraitId::ALL[(self.next_rand_u32() as usize) % TraitId::ALL.len()];
                        let yaw = self.next_rand_f32() * std::f32::consts::TAU;
                        let mut hist = vec![0u8; self.workshops.len()];
                        hist[JobId::Worker.index()] = 1;
                        let attributes = self.roll_attributes();
                        let max_hp = citizen_max_hp(4, &hist, attributes, 0.0);
                        self.add_pioneer(Citizen {
                            id,
                            owner: 0,
                            name,
                            role,
                            race: CitizenRace::Human,
                            outfit_style: Self::default_kingdom_outfit(self.kingdom),
                            job: JobId::Worker,
                            job_level: 1,
                            job_xp: 0.0,
                            attributes,
                            protection_ticks: vec![0; hist.len()],
                            job_levels_history: hist,
                            allowed_jobs: None,
                            work_orders: WorkOrderFlags::default(),
                            working_for: None,
                            saved_work_orders: Default::default(),
                            promotion_order: None,
                            gender,
                            mind: 4,
                            body: 4,
                            spirit: 4,
                            trait_effects: crate::entity::TraitEffects::collect(&self.resources, &[tr], &[]),
                            traits: vec![tr],
                            work_speed: 1.0,
                            appearance_id,
                            golem: None,
                            home_cell: IVec3::new(cx, sy + 1, cz),
                            pos: Vec3::new(x as f32 + 0.5, (sy + 1) as f32, z as f32 + 0.5),
                            yaw,
                            anim_state: AnimState::Idle,
                            anim_time: 0.0,
                            prev_anim_state: AnimState::Idle,
                            prev_anim_time: 0.0,
                            anim_blend: 1.0,
                            path: Default::default(),
                            move_speed: 3.3,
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
                            backpack: Vec::new(),
                            craft_pack: Vec::new(),
                            haul_stops: Vec::new(),
                            held_tool: None,
                            task: CitizenTask::Idle,
                            party: None,
                            hp: max_hp,
                            max_hp,
                            guts_ticks: 0,
                            guts: self.resources.max_guts(),
                            rescue_reserved_by: None,
                            rescue_requested: false,
                            recuperating_on_ground: false,
                            gear: EquippedGear::default(),
                            attack_cd: 0.0,
                            cleric: Default::default(),
                            food_energy: self.resources.meal_rules().initial,
                            sleepiness: self.resources.sleep_rules().initial_sleepiness(id),
                            happiness: baseline,
                            morale_target: baseline,
                            journal: Default::default(),
                            environment: Default::default(),
                            teleport_day: None,
                            thoughts: Vec::new(),
                            bubble: None,
                            extra_traits: Vec::new(),
                            social_satisfaction: self.resources.social_rules().human.initial(id),
                            prayer_need: 0,
                            social_timer: 0.0,
                            prayer_timer: 1.0,
                            preferences: crate::survival::ItemPreferences::generate(&self.resources, self.world_seed ^ id.wrapping_mul(2654435761)),
                            last_appeal_pos: [0.0; 3],
                            last_appeal_score: 0.0,
                            conversation: None,
                            buffs: Default::default(),
                            melee: Default::default(),
                            attack_recovery: 0.0,
                            courage_pulse: None,
                            tonic_cd_hours: 0.0,
                        });
                        return Some(id);
                    }
                }
            }
        }
        None
    }

    pub fn set_season(&mut self, season: Season) {
        if self.season != season {
            self.season = season;
            self.events.push(SimEvent::SeasonChanged { season });
        }
    }

    //确认目标可达后释放旧工作的预约，再执行玩家的移动指令。
    pub fn command_move_citizen(&mut self, citizen_id: u32, target_cell: IVec3) -> bool {
        let Some(idx) = self.citizens.iter().position(|c| c.id == citizen_id) else {
            return false;
        };
        let Some(start) = self.departure_cell(idx) else { return false };
        if let Some(path) = find_path(&self.terrain, start, target_cell) {
            interrupt_citizen_task(self, idx, false);
            self.citizens[idx].path = path.into();
            self.citizens[idx].task = CitizenTask::MoveTo;
            return true;
        }
        false
    }

    //统计已入库且未过期的资源。
    pub fn town_inventory(&self) -> TownInventory {
        let mut inv = TownInventory::default();
        self.refresh_inventory(&mut inv);
        inv
    }

    //脚本连续读取库存时复用上一批计数数组。
    pub fn refresh_inventory(&self, inv: &mut TownInventory) {
        let mut counts = std::mem::take(&mut inv.counts);
        counts.clear();
        counts.resize(self.resources.len(), 0);
        *inv = TownInventory { counts, ..Default::default() };
        for item in &self.dropped_items {
            if item.build_voxels == 0 && item.stored_slot.is_some() && !item.food.expired(self.tick_count) {
                inv.add(item.kind, &self.resources, 1, item.food.portions as usize);
            }
        }
        for storage in self.furniture.iter().filter(|f| f.built).filter_map(|f| f.storage.as_ref()) {
            for item in &storage.items {
                if item.build_voxels == 0 && !item.food.expired(self.tick_count) {
                    let count = item.stacks_left as usize;
                    inv.add(item.resource_id(), &self.resources, count, count * item.food.portions as usize);
                }
            }
        }
    }

    //直接读取采集标记数量。
    pub fn marked_harvest_count(&self) -> usize {
        self.marked_harvest_nodes().len()
    }

    //无外部脚本时按固定步长推进模拟。
    pub fn tick(&mut self, raw_dt: f32) -> usize {
        self.tick_observed(raw_dt, |_| {}, |_| {})
    }

    //每步开始前采样显示姿态，结束后结算模组，让下一步能看到已经提交的结果。
    pub fn tick_observed(
        &mut self, raw_dt: f32, mut before_tick: impl FnMut(&Self), mut after_tick: impl FnMut(&mut Self),
    ) -> usize {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::tick_observed"));
        if self.paused || !self.is_camp_placed {
            return 0;
        }
        let added = (raw_dt * self.time_scale).clamp(0.0, 4.0);
        self.tick_accum = (self.tick_accum + added).min(FIXED_TICK_DT * 24.0);

        let frame_start = Instant::now();
        let mut ticks = 0usize;
        while self.tick_accum >= FIXED_TICK_DT {
            self.tick_accum -= FIXED_TICK_DT;
            before_tick(self);
            self.step_one_tick();
            after_tick(self);
            ticks += 1;
            //模拟积压时预留渲染时间，避免刚做完一个重步又挤进第二个。剩余时间留到下一帧。
            if self.tick_accum < FIXED_TICK_DT { break; }
            let elapsed = frame_start.elapsed().as_micros();
            if ticks >= 24 || elapsed + elapsed / ticks as u128 > 12_000 { break; }
        }
        ticks
    }

    //已到期而尚未执行的完整模拟步。
    pub fn pending_ticks(&self) -> u32 { (self.tick_accum / FIXED_TICK_DT) as u32 }

    //当前显示帧位于最近两个固定步之间的比例。
    pub fn tick_fraction(&self) -> f32 {
        (self.tick_accum / FIXED_TICK_DT).clamp(0.0, 1.0)
    }

    //执行一次确定性模拟步。
    pub fn step_one_tick(&mut self) {
        let _timing = sh_assets::profile::subsystem("固定模拟步", concat!(module_path!(), "::step_one_tick"));
        let dt = FIXED_TICK_DT;
        self.tick_count += 1;
        self.sim_time += dt;
        self.flight_removals.clear();

        let first_event = self.events.len();
        //增量刷新连通域与城镇库存总账。
        self.topology.ensure_fresh(&mut self.terrain);
        if self.tick_count % 20 == 1 {
            self.recheck_installation_sites();
            self.supply_gizmo_replacements();
        }
        let stock_changed = self.ledger.dirty;
        self.ledger.ensure_fresh(
            &self.resources,
            &self.dropped_items,
            &self.furniture,
            self.spatial.buildings.worth.iter().sum(),
            self.gold,
        );
        if stock_changed || self.tick_count % 20 == 1 { self.refresh_player_summaries(); }
        if self.tick_count.is_multiple_of(200) {
            self.prune_mod_components();
            self.mod_state.work_cooldowns.retain(|_, timers| {
                timers.retain(|_, until| *until > self.tick_count);
                !timers.is_empty()
            });
        }
        if self.tick_count % 60 == 0 {
            self.cooldowns.prune(self.tick_count);
        }

        // 2. 推进原版生态日历（32.4s/h，84天/年，每日 04:30 按持久化三日队列切换天气）
        let season_starts = self.season_starts();
        if self.calendar.hour + dt / crate::calendar::SIM_SECONDS_PER_HOUR >= 24.0 {
            self.close_journal_day();
        }
        let (day_phase, nat_season, crossed_weather_hour) = self.calendar.advance_with_biome(dt, season_starts);
        if let Some(is_night) = day_phase {
            self.events.push(SimEvent::DayPhaseChanged { is_night });
        }
        if let Some(next_season) = nat_season {
            self.set_season(next_season);
        }
        if crossed_weather_hour && !self.tower_test {
            let today_weather = self.weather_forecast[0];
            let next_roll = self.forecast_for_day(3, season_starts);
            self.weather_forecast[0] = self.weather_forecast[1];
            self.weather_forecast[1] = self.weather_forecast[2];
            self.weather_forecast[2] = next_roll;
            if self.campaigns.titan_gary != crate::campaigns::TitanGaryStage::Active && !self.defer_titan_sunshine(today_weather) {
                self.set_weather(today_weather);
            }
        }

        //农田面板和实际生长共用天气、节日和群系倍率。
        let growth_rate = self.crop_clock_rate();
        self.step_crop_growth(growth_rate);
        self.step_growing_saplings(growth_rate);
        self.harvest_index.step_regrow(&mut self.harvest_nodes, dt);
        update_construction_phases(self);
        self.mining_zones.retain(|z| z.remaining_count() > 0);
        self.step_weather_effects(dt);
        self.step_extended_gameplay(dt);

        // 4. 刷新连通域拓扑与外露矿区前沿，再以恒定配额派发居民寻路与作业
        self.topology.ensure_fresh(&mut self.terrain);
        self.step_workshop_handoffs();
        let large_colony = self.citizens.len() >= 200;
        let mut pathfind_budget: usize = if large_colony { 24 } else { 16 };
        self.resume_promotions(&mut pathfind_budget);
        self.failed_scratch.clear();
        self.failed_scratch.resize(self.citizens.len(), false);
        let mut failed = std::mem::take(&mut self.failed_scratch);
        step_citizens_and_jobs(self, dt, &mut pathfind_budget, &mut failed);
        self.failed_scratch = failed;
        if !self.spatial.opened_floors.is_empty() {
            let mut floors = std::mem::take(&mut self.spatial.opened_floors);
            self.settle_ground_items(&floors, self.next_entity_id);
            floors.clear();
            self.spatial.opened_floors = floors;
        }
        if !self.resources.event_rules.is_empty() && self.events.len() > first_event {
            self.apply_event_rules(first_event);
        }
        if self.tick_count % 5 == 0 { self.advance_tutorial(); }
        if self.tick_count % 20 == 0 && self.events.len() > first_event {
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //每个固定步只处理本步产生的事件，渲染帧数和事件队列的排空频率不影响奖励。
    fn apply_event_rules(&mut self, first: usize) {
        for i in first..self.events.len() {
            let (event, pos, crop) = match self.events[i] {
                SimEvent::HarvestComplete { pos, .. } => (Trigger::HarvestComplete, pos, None),
                SimEvent::FarmCropHarvested { pos, crop, .. } => (Trigger::CropHarvested, pos, Some(crop)),
                SimEvent::FarmCropGrown { pos, crop, mature: true } => (Trigger::CropGrown, pos, Some(crop)),
                SimEvent::BuildingCompleted { pos, .. } => (Trigger::BuildingCompleted, pos, None),
                SimEvent::FurnitureBuilt { pos, .. } => (Trigger::FurnitureBuilt, pos, None),
                SimEvent::ItemCrafted { pos, .. } => (Trigger::ItemCrafted, pos, None),
                _ => continue,
            };
            self.grant_event_drops(event, pos, crop);
        }
    }

    //指令结算可能发生在模拟步之间。业务事件在成功时直接发放，避免从动画或通知反推奖励。
    pub(crate) fn grant_event_drops(&mut self, event: Trigger, pos: Vec3, crop: Option<CropId>) {
        if self.resources.event_rules.is_empty() { return; }
        let resources = Arc::clone(&self.resources);
        let Some(rules) = resources.event_rules.get(&event) else { return; };
        for rule in rules {
            if rule.crop.is_some() && crop != rule.crop { continue; }
            if rule.every > 1 {
                let progress = match self.rule_progress.get_mut(&rule.key) {
                    Some(n) => n,
                    None => self.rule_progress.entry(rule.key.clone()).or_insert(0),
                };
                *progress = progress.saturating_add(1);
                if *progress < rule.every { continue; }
                *progress = 0;
            }
            spawn_drops_around(self, pos.floor().as_ivec3(), rule.resource, rule.count as usize);
        }
    }
}

//六种岩层在猎场计数时属于同一种地表。
fn is_rock_material(mat: VoxelMaterial) -> bool {
    (VoxelMaterial::Rock1 as u8..=VoxelMaterial::Rock6 as u8).contains(&(mat as u8))
}

//不同高度和边缘颜色的草皮共用一种地表分类。
fn is_grass_material(mat: VoxelMaterial) -> bool {
    matches!(
        mat,
        VoxelMaterial::Grass
            | VoxelMaterial::GrassHills
            | VoxelMaterial::GrassEdge1
            | VoxelMaterial::GrassEdge2
            | VoxelMaterial::GrassHillsEdge1
            | VoxelMaterial::GrassHillsEdge2
    )
}

//草皮和不同边缘样式的泥土均可支持农田。
pub(crate) fn is_farmable_terrain(mat: VoxelMaterial) -> bool {
    is_grass_material(mat)
        || matches!(
            mat,
            VoxelMaterial::Dirt
                | VoxelMaterial::DirtEdge
                | VoxelMaterial::SoilLight
                | VoxelMaterial::SoilDark
        )
}
