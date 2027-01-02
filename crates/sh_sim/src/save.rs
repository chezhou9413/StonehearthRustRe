use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, VecDeque};
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ironvoxel_io::archive::{Archive, ArchiveError};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::defs::{CropCatalog, ResourceCatalog};

use crate::campaigns::{CampaignState, EnemyCamp};
use crate::combat::HostileUnit;
use crate::ecology::{BulletinItem, TownProgression, TraderVisit, WeatherKind};
use crate::embark::EmbarkConfig;
use crate::entity::Citizen;
use crate::multiplayer::{ConnectedPlayer, MultiplayerSettings};
use crate::save_types::WorldDomainSnapshot;
use crate::survival::compute_town_net_worth;
use crate::town::TownState;
use crate::world::GameWorld;

//主存档头记录版本和校验值，主体提交当前使用的区域版本。
pub const SAVE_MAGIC: [u8; 4] = *b"SHSV";
pub const SAVE_FORMAT_VERSION: u32 = 15;
const FORMAT: Archive = Archive { magic: SAVE_MAGIC, version: SAVE_FORMAT_VERSION };

//存档列表只读取文件头部的元数据区，载入时才解压世界载荷。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSlotMeta {
    pub slot_id: String,
    #[serde(default)] pub world_seed: Option<u32>,
    pub version: u32,
    pub town_name: String,
    pub kingdom_idx: u8,
    #[serde(default)] pub kingdom_name: Option<String>,
    pub biome_idx: u8,
    pub biome_label: String,
    pub season_idx: u8,
    pub day: u32,
    pub clock_text: String,
    pub date_text: String,
    pub workers: usize,
    pub crafters: usize,
    pub soldiers: usize,
    pub citizen_count: usize,
    pub net_worth: u32,
    pub town_tier: u8,
    pub saved_unix_secs: u64,
    pub is_autosave: bool,
    //只在文件头保存一份缩略图，列表无需解压地图。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thumbnail: Vec<u8>,
    #[serde(default)]
    pub mods: Vec<sh_assets::mod_manager::ModVersion>,
}

//任务、在途物品和预约来自同一次模拟快照，读档时无需再次领取或归还物资。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedWorldBlob {
    meta: SaveSlotMeta,
    catalog: sh_assets::defs::CatalogKeys,
    mod_state: crate::ModState,
    #[serde(default, skip_serializing_if = "crate::orbital::State::is_empty")]
    orbit: crate::orbital::State,
    //扩展产生的后续事件只交给下一模拟步，不重放声音或网络通知。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pending_mod_events: Vec<crate::SimEvent>,
    sim_time: f32,
    tick_count: u64,
    tick_accum: f32,
    time_scale: f32,
    paused: bool,
    rng_state: u32,
    next_entity_id: u32,
    next_order_id: u32,
    dispatch_cursor: usize,
    job_requests: Vec<crate::jobs::JobSet>,
    farm_requests: Vec<bool>,
    cooldowns: crate::nav::FailureCooldowns,
    survival_sample_timer: f32,
    raid_timer: f32,
    wave_counter: u32,
    water_mass: Vec<(IVec3, u8)>,
    water_queue: VecDeque<IVec3>,
    water_tick_accum: f32,
    water_ticks: u64,
    wetting: Vec<([i32; 3], u64)>,
    terrain_patches: Vec<crate::geomancy::TerrainPatch>,
    world_seed: u32,
    game_mode_idx: u8,
    landing_norm: [f32; 2],
    map_options: sh_assets::map_options::MapSettings,
    is_camp_placed: bool,
    pending_embark: Option<crate::world::PendingEmbarkData>,
    gold: u32,
    calendar: crate::calendar::GameCalendar,
    weather_idx: u8,
    weather_forecast: [u8; 3],
    weather_events: crate::weather_events::WeatherEvents,
    camp_center: [f32; 3],
    town_progression: TownProgression,
    tutorial: crate::tutorial::IntroTutorial,
    towns: Vec<TownState>,
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    remote_crews: HashMap<u8, crate::ReEmbarkCrew>,
    journal_deck: crate::town::journal::JournalDeck,
    mp_settings: MultiplayerSettings,
    players: Vec<ConnectedPlayer>,
    //只用于传给后台写盘线程，实际体素变化存入区域文件。
    #[serde(skip)]
    voxel_diffs: crate::world::TerrainEdits,
    citizens: ironvoxel::ecs::Dense<Citizen>,
    domain: WorldDomainSnapshot,
    hostiles: ironvoxel::ecs::Dense<HostileUnit>,
    melee_strikes: Vec<crate::melee::MeleeStrike>,
    enemy_memory: crate::nav::FastIdMap<crate::combat::defense::EnemyMemory>,
    enemy_camps: Vec<EnemyCamp>,
    campaigns: CampaignState,
    wild_critters: Vec<crate::ecology::WildCritter>,
    wildlife: crate::wildlife::Wildlife,
    #[serde(default)]
    travelers: Vec<crate::traveler::Traveler>,
    traders: Vec<TraderVisit>,
    bulletins: Vec<BulletinItem>,
    pending_trades: Vec<crate::multiplayer::PlayerTradeOffer>,
}

mod regions;
mod slots;
pub use slots::{delete_save_slot, list_save_slots, new_slot_id, saves_dir};
use slots::validate_slot;

//把引擎的存档诊断转换为游戏界面和服务端日志使用的语言。
fn archive_error(error: ArchiveError) -> String {
    use ArchiveError::*;
    let (key, detail) = match error {
        Magic => return lang::tr("sim.save.could_close_temporary_folder_s").into(),
        Version(ver) => return lang::trf("sim.save.archiving_format_current_format_new", &[format_args!("{ver}"), format_args!("{SAVE_FORMAT_VERSION}")]),
        MetaLength => return lang::tr("sim.save.invalid_length_archived_header_metadata").into(),
        MetaLimit => return lang::tr("sim.save.archiving_header_metadata_above_maximum").into(),
        Empty => return lang::tr("sim.save.save_file_incomplete_subject_data").into(),
        Checksum(actual, expected) => return lang::trf("sim.save.archived_file_corrupted_crc32_verification", &[format_args!("{actual:#010x}"), format_args!("{expected:#010x}")]),
        PayloadLimit => return lang::tr("sim.save.archival_decompression_volume_above_safety").into(),
        Open(e) => ("sim.save.failed_open_archive", e),
        ReadHeader(e) => ("sim.save.failed_read_archive_header", e),
        ReadMeta(e) => ("sim.save.failed_read_archived_metadata", e),
        ParseMeta(e) => ("sim.save.failed_parse_archived_metadata", e),
        EncodeMeta(e) => ("sim.save.sequenced_archive_header_failed", e),
        EncodeBody(e) => ("sim.save.sequenced_archive_load_failed", e),
        FlushEncoder(e) => ("sim.save.failed_submit_archived_compression_data", e),
        Compress(e) => ("sim.save.failed_compress_archive_load", e),
        Create(e) => ("sim.save.failed_create_archive_temporary_file", e),
        WriteMagic(e) => ("sim.save.failed_write_archive_header", e),
        WriteVersion(e) => ("sim.save.writing_version_number_failed", e),
        WriteLength(e) => ("sim.save.writing_header_length_failed", e),
        WriteChecksum(e) => ("sim.save.writing_checksum_failed", e),
        WriteMeta(e) => ("sim.save.writing_metadata_failed", e),
        WriteBody(e) => ("sim.save.failed_write_compression_subject", e),
        Sync(e) => ("sim.save.failed_refresh_archived_disk", e),
        Commit(e) => ("sim.save.failed_submit_save_file", e),
        ReadBody(e) => ("sim.save.failed_read_save_file", e),
        Decompress(e) => ("sim.save.unpressure_archive_failed", e),
        ParseBody(e) => ("sim.save.failed_parse_archive_contents", e),
    };
    lang::trf(key, &[format_args!("{detail}")])
}

//存档列表只读取头部，实际加载时继续读取相同的文件。
fn read_save_header(path: &Path) -> Result<(SaveSlotMeta, u32, fs::File), String> {
    FORMAT.read_header(path).map_err(archive_error)
}

//反馈包只选择主文件索引引用的区域，排除旧版本和目录中的其他文件。
pub fn feedback_regions(path: &Path) -> Result<Vec<String>, String> {
    let (_, crc, file) = read_save_header(path)?;
    let (_, regions): (SavedWorldBlob, Vec<ironvoxel_io::regions::Revision>) =
        FORMAT.read_payload(file, crc).map_err(archive_error)?;
    Ok(regions.into_iter().map(|(key, revision)| {
        let [x, y, z] = key.0;
        format!("map-{}/r.{x}.{y}.{z}.{revision:016x}.ivregion", ironvoxel::MapId::HOME.0)
    }).collect())
}

//主线程只采集自有数据，序列化和压缩由写入线程执行。
pub fn prepare_save_payload(
    world: &GameWorld,
    slot_id: &str,
    is_autosave: bool,
) -> SavedWorldBlob {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);

    //最近城镇卡的统计口径与主城面板一致，只含房主自己的居民。
    let (mut workers, mut crafters, mut soldiers) = (0, 0, 0);
    for citizen in world.citizens.iter().filter(|citizen| citizen.owner == 0) {
        if citizen.job.is_combat() {
            soldiers += 1;
        } else if citizen.job.is_crafter(&world.resources) {
            crafters += 1;
        } else {
            workers += 1;
        }
    }
    let meta = SaveSlotMeta {
        slot_id: slot_id.to_string(),
        version: SAVE_FORMAT_VERSION,
        world_seed: Some(world.world_seed),
        town_name: world.town_name.clone(),
        kingdom_idx: world.kingdom as u8,
        kingdom_name: world.kingdom_profile(0).map(|p| p.name.clone()),
        biome_idx: world.biome.slot,
        biome_label: world.resources.biome_label(world.biome).into(),
        season_idx: world.season as u8,
        day: world.calendar.total_day(),
        clock_text: world.calendar.clock_text(),
        date_text: world.formatted_date(),
        workers,
        crafters,
        soldiers,
        citizen_count: world.citizens.len(),
        net_worth: compute_town_net_worth(world),
        town_tier: world.town_progression.tier,
        saved_unix_secs: now,
        is_autosave,
        thumbnail: Vec::new(),
        mods: world.resources.active_mods.clone(),
    };

    SavedWorldBlob {
        meta,
        catalog: sh_assets::defs::CatalogKeys::capture(&world.resources, &world.crops),
        mod_state: world.mod_state.clone(),
        orbit: world.orbit.clone(),
        pending_mod_events: world.pending_mod_events.clone(),
        sim_time: world.sim_time,
        tick_count: world.tick_count,
        tick_accum: world.tick_accum,
        time_scale: world.time_scale,
        paused: world.paused,
        dispatch_cursor: world.dispatch_cursor,
        job_requests: world.job_requests.clone(),
        farm_requests: world.farm_requests.clone(),
        cooldowns: world.cooldowns.clone(),
        survival_sample_timer: world.survival_sample_timer,
        rng_state: world.rng_state,
        next_entity_id: world.next_entity_id,
        next_order_id: world.next_order_id,
        raid_timer: world.raid_timer,
        wave_counter: world.wave_counter,
        water_mass: world.water_mass.iter().map(|(&cell, &mass)| (cell, mass)).collect(),
        water_queue: world.water_queue.clone(),
        water_tick_accum: world.water_tick_accum,
        water_ticks: world.water_ticks,
        wetting: world.wetting.iter().map(|(&p, &time)| (p, time)).collect(),
        terrain_patches: world.terrain_patches.clone(),
        world_seed: world.world_seed,
        game_mode_idx: world.game_mode as u8,
        landing_norm: world.landing_norm,
        map_options: world.map_options.clone(),
        is_camp_placed: world.is_camp_placed,
        gold: world.gold,
        pending_embark: world.pending_embark.clone(),
        calendar: world.calendar.clone(),
        weather_idx: world.weather as u8,
        weather_forecast: world.weather_forecast.map(|w| w as u8),
        weather_events: world.weather_events,
        camp_center: world.camp_center.to_array(),
        town_progression: world.town_progression.clone(),
        tutorial: world.tutorial,
        towns: world.towns.clone(),
        remote_crews: world.remote_crews.clone(),
        journal_deck: world.journal_deck.clone(),
        mp_settings: world.mp_settings.clone(),
        players: world.players.clone(),
        voxel_diffs: world.voxel_diffs.clone(),
        citizens: world.citizens.clone(),
        domain: world.capture_domain_snapshot(),
        hostiles: world.hostiles.clone(),
        melee_strikes: world.melee_strikes.clone(),
        enemy_memory: world.enemy_memory.clone(),
        enemy_camps: world.enemy_camps.clone(),
        campaigns: world.campaigns.clone(),
        wild_critters: world.wild_critters.clone(),
        wildlife: world.wildlife.snapshot(),
        travelers: world.travelers.clone(),
        traders: world.traders.clone(),
        bulletins: world.bulletins.clone(),
        pending_trades: world.pending_trades.clone(),
    }
}

//先在内存中分批压缩并校验，临时文件落盘后再提交。
pub fn write_save_files_atomic(
    project_root: &Path,
    blob: &SavedWorldBlob,
    thumbnail: Vec<u8>,
) -> Result<(), String> {
    let meta = SaveSlotMeta { thumbnail, ..blob.meta.clone() };
    let slot_id = &meta.slot_id;
    validate_slot(slot_id)?;
    let dir = saves_dir(project_root);
    fs::create_dir_all(&dir).map_err(|e| lang::trf("sim.save.failed_create_archive_directory", &[format_args!("{e}")]))?;

    let storage = regions::store(&dir, slot_id, blob.world_seed);
    let index = regions::write(&storage, blob)?;
    FORMAT.write_atomic(&dir.join(format!("{slot_id}.shsave")), &meta, &(blob, &index)).map_err(archive_error)?;
    //主索引已经提交，清理失败只留下未引用的旧版本。
    if let Err(e) = storage.retain_snapshots(&index) {
        log::warn!("{}", regions::diagnostic(e));
    }
    Ok(())
}

//先校验压缩数据和内容目录，再按存档恢复世界。
pub fn load_world_from_slot(
    project_root: &Path,
    slot_id: &str,
    resources: Arc<ResourceCatalog>,
    crops: Arc<CropCatalog>,
) -> Result<GameWorld, String> {
    load_world_with_catalog(project_root, slot_id, resources, crops, |_| {
        Err("需要按存档中的物品目录重新编译资源".into())
    })
}

//只解压和校验一次存档。在旧编号已偏移时，交由加载方从当前内容包重建有序目录。
pub fn load_world_with_catalog(
    project_root: &Path,
    slot_id: &str,
    mut resources: Arc<ResourceCatalog>,
    mut crops: Arc<CropCatalog>,
    recompile: impl FnOnce(&[String]) -> Result<(Arc<ResourceCatalog>, Arc<CropCatalog>), String>,
) -> Result<GameWorld, String> {
    validate_slot(slot_id)?;
    let path = saves_dir(project_root).join(format!("{slot_id}.shsave"));
    let (meta, expected_crc, file) = read_save_header(&path)?;
    if meta.slot_id != slot_id {
        return Err(lang::tr("sim.save.save_header_slot_name_does").into());
    }
    let (mut blob, regions): (SavedWorldBlob, Vec<ironvoxel_io::regions::Revision>) =
        FORMAT.read_payload(file, expected_crc).map_err(archive_error)?;
    if blob.meta.slot_id != slot_id || blob.meta.version != SAVE_FORMAT_VERSION {
        return Err(lang::tr("sim.save.archiving_main_metadata_failed").into());
    }
    //物品和作物在多个子系统中以数字编号保存，不能用重排后的模组目录解释。
    if let Some(order) = blob.catalog.saved_item_order(&resources) {
        (resources, crops) = recompile(&order)?;
    }
    let work_slots = blob.catalog
        .check_save(&resources, &crops)
        .map_err(|e| lang::trf("sim.save.compared_archive_please_check_archived", &[format_args!("{}", e.trim_end_matches('。'))]))?;
    //在途任务与尚未派发的完成事件共用存档中的工作编号。
    let restore_slot = |slot: &mut usize| -> Result<(), String> {
        *slot = *work_slots.get(*slot).ok_or_else(|| format!("存档中的工作编号 {slot} 超出工作目录范围"))?;
        Ok(())
    };
    for citizen in blob.citizens.iter_mut() {
        if let crate::entity::CitizenTask::ModWork { slot, .. } = &mut citizen.task {
            restore_slot(slot)?;
        }
    }
    for event in &mut blob.pending_mod_events {
        if let crate::SimEvent::ModWorkFinished { slot, .. } = event {
            restore_slot(slot)?;
        }
    }
    if !GameWorld::valid_town_slots(&blob.towns, &blob.players)
        || blob.job_requests.len() != blob.towns.len() || blob.farm_requests.len() != blob.towns.len() {
        return Err(lang::tr("sim.save.invalid_town_slots").into());
    }
    for player in &blob.players {
        if let Some(index) = player.kingdom_profile && !resources.vanilla.as_ref()
            .and_then(|v| v.kingdoms.get(index as usize)).is_some_and(|k| k.base == player.kingdom_idx) {
            return Err(lang::trf("sim.save.town_kingdom_line_catalogue", &[format_args!("{}", player.town_name)]));
        }
    }
    blob.mod_state.check_maps(&resources)?;
    if !blob.campaigns.valid_expeditions(&blob.citizens, &blob.mod_state.maps)
        || blob.mod_state.maps.iter().any(|link| {
            !blob.players.iter().any(|player| player.player_id == link.owner)
                || blob.domain.mod_text.get(&link.state_key()).is_none_or(String::is_empty)
        }) {
        return Err(lang::tr("sim.save.invalid_expeditions").into());
    }
    let cfg = EmbarkConfig::from_snapshot(blob.world_seed, blob.meta.town_name, blob.landing_norm, blob.map_options,
        blob.meta.kingdom_idx, blob.meta.biome_idx, blob.game_mode_idx, blob.meta.season_idx, &resources)
        .map_err(|e| lang::trf("sim.save.save_game", &[format_args!("{e}")]))?;

    //读档和联机快照用同一组地层与矿床规则重建基础地形。
    let mut world = GameWorld::new_empty_for_load(&cfg, resources, crops, &blob.domain)?;
    world.gold = blob.gold;
    world.is_camp_placed = blob.is_camp_placed;
    world.pending_embark = blob.pending_embark;
    world.calendar = blob.calendar;
    world.time_scale = blob.time_scale;
    world.paused = blob.paused;
    world.weather = WeatherKind::from_index(blob.weather_idx);
    world.weather_forecast = blob.weather_forecast.map(WeatherKind::from_index);
    world.weather_events = blob.weather_events;
    world.camp_center = Vec3::from_array(blob.camp_center);
    world.town_progression = blob.town_progression;
    world.tutorial = blob.tutorial;
    world.towns = blob.towns;
    world.job_requests = blob.job_requests;
    world.farm_requests = blob.farm_requests;
    world.resize_town_requests();
    world.remote_crews = blob.remote_crews;
    world.journal_deck = blob.journal_deck;
    world.mp_settings = blob.mp_settings;
    world.players = blob.players;
    //存档恢复城镇归属，网络连接不能随存档复活。
    for player in &mut world.players {
        player.online = player.is_host;
    }

    let storage = regions::store(&saves_dir(project_root), slot_id, blob.world_seed);
    regions::read(&storage, world.terrain.grid(), &regions, |c, mat, color| {
        world.terrain.set_voxel(c, mat);
        world.terrain.set_landmark_color(c, color);
        world.voxel_diffs.insert(c, (mat, color));
    })?;

    //重建门洞时需要知道龙王营地的闸门是否已被击毁。
    world.campaigns = blob.campaigns;
    world.mod_state = blob.mod_state;
    if world.resources.orbit.is_some() { world.orbit = blob.orbit; }
    world.apply_domain_snapshot(blob.domain)?;

    world.pending_mod_events = blob.pending_mod_events;
    world.sim_time = blob.sim_time;
    world.tick_count = blob.tick_count;
    world.rng_state = blob.rng_state;
    world.next_order_id = blob.next_order_id;
    world.raid_timer = blob.raid_timer;
    world.wave_counter = blob.wave_counter;
    //读档时销毁在途飞行物，附属于它们的防御预约随之结束。
    world.projectiles.clear();
    world.water_mass = blob.water_mass.into_iter().collect();
    world.water_queue = blob.water_queue;
    world.water_queued = world.water_queue.iter().copied().collect();
    world.water_tick_accum = blob.water_tick_accum;
    world.water_ticks = blob.water_ticks;
    world.wetting = blob.wetting.into_iter().collect();
    world.terrain_patches = blob.terrain_patches;
    world.next_entity_id = blob.next_entity_id;
    world.dispatch_cursor = blob.dispatch_cursor;
    world.cooldowns = blob.cooldowns;
    world.survival_sample_timer = blob.survival_sample_timer;
    world.tick_accum = blob.tick_accum;
    world.citizens = blob.citizens;
    //只在读档时移除非持久的受击状态，联机快照仍传递正在生效的怒气。
    let hothead = world.resources.vanilla.as_ref().expect_text("sim.save.file_requires_definition_combat").constants.battle.hothead;
    for c in &mut world.citizens {
        //只解析仍为词条的兔人姓名，保留玩家起的名字。
        if c.race == crate::CitizenRace::Rabbit && c.name.starts_with("i18n(") {
            c.name = lang::label(&c.name).to_owned();
        }
        c.move_speed = if c.golem.is_some() { world.resources.careers.golem_move_speed } else { world.resources.careers.hearthling_move_speed };
        c.refresh_trait_effects(&world.resources);
        c.buffs.active.retain(|b| match b.kind {
            crate::buffs::BuffKind::Furious => hothead.keep_furious,
            crate::buffs::BuffKind::Winded => hothead.keep_winded,
            _ => true,
        });
    }
    for i in 0..world.players.len() {
        let owner = world.players[i].player_id;
        world.sync_town_shrine(owner);
        world.sync_scout_gong_recipe(owner);
    }
    world.wild_critters = blob.wild_critters;
    world.wildlife = blob.wildlife;
    world.index_scenery()?;
    world.travelers = blob.travelers;
    world.hostiles = blob.hostiles;
    world.melee_strikes = blob.melee_strikes;
    world.enemy_memory = blob.enemy_memory;
    world.enemy_camps = blob.enemy_camps;
    world.traders = blob.traders;
    world.bulletins = blob.bulletins;
    world.pending_trades = blob.pending_trades;
    world.restore_fixture_storage();
    world.settle_loose_furniture();
    world.topology.ensure_fresh(&mut world.terrain);
    world.terrain.mark_all_dirty();
    world.refresh_player_summaries();
    Ok(world)
}
