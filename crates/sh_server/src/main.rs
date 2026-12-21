use sh_assets::i18n::{self as lang, ExpectText as _};
use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sh_assets::{AssetDatabase, AssetPaths};
use sh_net::HostNetworkServer;
use sh_mods::ModRuntime;
use sh_sim::{DEFAULT_SERVER_PORT, EmbarkConfig, GameModeKind, GameWorld};

// 无头独立联机服务器（零 GPU/音频/窗口依赖，固定 20Hz 权威模拟 + 10Hz 压缩增量广播）
fn main() -> Result<(), String> {
    let root = resolve_project_root();
    let _log = sh_assets::logger::init_logger(&root, true);
    serve(root).inspect_err(|e| log::error!("{}", lang::trf("server.main.server_exited_abnormally", &[format_args!("{e}")])))
}

//服务端与房主共享内容加载和模拟入口。
fn serve(root: PathBuf) -> Result<(), String> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let language = args.windows(2).find(|pair| pair[0] == "--language")
        .map(|pair| pair[1].clone()).unwrap_or_else(|| "zh-CN".to_owned());
    lang::bootstrap(&root, &language);
    let mut port = DEFAULT_SERVER_PORT;
    let mut max_players: u8 = 0;
    let mut seed: u32 = 20260401;
    let mut biome = None;
    let mut kingdom = None;
    let mut difficulty = GameModeKind::Normal;
    let mut map_options = sh_assets::map_options::MapSettings::new();
    let mut room_name = lang::tr("server.main.stonehearth_dedicated_server").to_string();
    let mut anarchy = false;
    let mut market_history = false;

    let cli = AssetPaths::take_game_assets_arg(&mut args).map_err(|e| e.to_string())?;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--language" => i += 2,
            "--port" if i + 1 < args.len() => {
                port = args[i + 1].parse().unwrap_or(DEFAULT_SERVER_PORT);
                i += 2;
            }
            "--max-players" => {
                max_players = args.get(i + 1).and_then(|n| n.parse().ok())
                    .ok_or(lang::tr("server.main.invalid_player_limit"))?;
                i += 2;
            }
            "--seed" if i + 1 < args.len() => {
                seed = args[i + 1].parse().unwrap_or(20260401);
                i += 2;
            }
            "--biome" if i + 1 < args.len() => {
                biome = Some(args[i + 1].as_str());
                i += 2;
            }
            "--kingdom" => {
                kingdom = Some(args.get(i + 1).ok_or(lang::tr("server.main.kingdom_needs_kingdom_s_full"))?);
                i += 2;
            }
            "--difficulty" => {
                difficulty = match args.get(i + 1).map(String::as_str) {
                    Some("peaceful") => GameModeKind::Peaceful,
                    Some("normal") => GameModeKind::Normal,
                    Some("hard") => GameModeKind::Hard,
                    _ => return Err(lang::tr("server.main.difficulty_needs_specify_peaceful_normal").into()),
                };
                i += 2;
            }
            "--map-option" => {
                let (key, value) = args.get(i + 1).and_then(|s| s.split_once('='))
                    .ok_or(lang::tr("server.main.map_option_needs_provide_namespace"))?;
                map_options.insert(key.to_owned(), value.parse().map_err(|_| lang::trf("server.main.map_options_non_negative_integer", &[format_args!("{key}")]))?);
                i += 2;
            }
            "--room" if i + 1 < args.len() => {
                room_name = args[i + 1].clone();
                i += 2;
            }
            "--anarchy" => {
                anarchy = true;
                i += 1;
            }
            "--market-history" => {
                market_history = true;
                i += 1;
            }
            _ => i += 1,
        }
    }

    log::info!("{}", lang::trf("server.main.sh_server_loading_core_asset", &[format_args!("{}", root.display())]));
    let paths = AssetPaths::resolve(root, cli).map_err(|e| e.to_string())?;
    let assets = AssetDatabase::open(&paths, &language).map_err(|e| e.to_string())?;

    let mut cfg = EmbarkConfig::new(seed, 7);
    if let Some(id) = kingdom {
        let slot = assets.vanilla.ecology.kingdoms.iter().map(|k| &k.kingdom_uri)
            .chain(assets.vanilla.kingdoms.iter().map(|k| &k.id))
            .position(|key| key == id).ok_or_else(|| lang::trf("server.main.unknown_kingdom", &[format_args!("{id}")]))?;
        cfg.select_kingdom(slot, &assets.vanilla, false);
    }
    cfg.game_mode = difficulty;
    cfg.map_options = map_options;
    if let Some(biome) = biome {
        cfg.biome = assets.resources.biomes.iter()
            .find(|b| b.id == biome || b.kind.slot < 3 && b.kind.key().eq_ignore_ascii_case(biome))
            .ok_or_else(|| lang::trf("server.main.unknown_group_system", &[format_args!("{biome}")]))?.kind;
    }
    cfg.starting_season = assets.vanilla.ecology.biome(cfg.biome).default_starting_season;
    cfg.town_name = room_name.clone();
    let mut world = GameWorld::new_from_embark(
        &cfg,
        assets.resources.clone(),
        assets.crops.clone(),
        |pct, stage| log::info!("{}", lang::trf("server.main.sh_server_initialization_world", &[format_args!("{:3.0}", pct * 100.0), format_args!("{stage}")])),
    )?;
    world.mp_settings.allow_remote_connections = true;
    world.mp_settings.dedicated = true;
    world.mp_settings.max_players = max_players;
    world.mp_settings.game_speed_anarchy = anarchy;
    world.mp_settings.server_port = port;
    world.mp_settings.room_name = room_name.clone();

    //独立服务端自动在可用陆地落营并解除暂停。
    let camp_cell = world.initial_camp_cell()?;
    world.finalize_camp_placement(camp_cell, 0, 0);
    if !world.is_camp_placed { return Err(lang::tr("server.main.owner_s_camping_failed_check").into()); }

    let mut scripts = ModRuntime::load(&assets);
    scripts.fire_world_init(&mut world);
    if market_history {
        world.apply_player_command(0, sh_sim::PlayerCommand::SetMarketPreference {
            choice: sh_sim::shop::MarketChoice::History(true),
        });
    }

    let mut net = HostNetworkServer::bind(port).expect_text("server.main.failed_start_independent_server_listening");
    log::info!(
        "{}", lang::trf("server.main.sh_server_port_started_room", &[format_args!("{port}"),
            format_args!("{room_name}"),
            format_args!("{}", world.mp_settings.player_limit_label()),
            format_args!("{}", assets.resources.biome_label(cfg.biome)),
            format_args!("{seed}")]));
    log::info!("{}", lang::trf("server.main.sh_server_clients_enter_online", &[format_args!("{port}"), format_args!("{port}")]));

    let tick_dur = Duration::from_millis(50);
    let mut stat_timer = Instant::now();
    let mut ticks_in_window = 0u32;
    let mut tick_ms_sum = 0.0f32;

    loop {
        let frame_start = Instant::now();
        net.poll_commands(&mut world);
        if market_history { world.service_market_history(&paths.root); }
        scripts.advance(&mut world, sh_sim::calendar::FIXED_TICK_DT, |_| {});
        net.broadcast(&mut world, sh_sim::calendar::FIXED_TICK_DT);
        world.events.clear();

        let work_ms = frame_start.elapsed().as_secs_f32() * 1000.0;
        ticks_in_window += 1;
        tick_ms_sum += work_ms;

        if stat_timer.elapsed() >= Duration::from_secs(10) {
            let avg_ms = tick_ms_sum / (ticks_in_window.max(1) as f32);
            log::info!(
                "{}", lang::trf("server.main.sh_server_i_don_t", &[format_args!("{}", world.calendar.day),
                    format_args!("{}", world.calendar.clock_text()),
                    format_args!("{}", net.peer_count()),
                    format_args!("{}", world.citizens.len()),
                    format_args!("{}", world.hostiles.len()),
                    format_args!("{}", world.weather.label()),
                    format_args!("{:.2}", avg_ms)]));
            stat_timer = Instant::now();
            ticks_in_window = 0;
            tick_ms_sum = 0.0;
        }

        if let Some(rem) = tick_dur.checked_sub(frame_start.elapsed()) {
            thread::sleep(rem);
        }
    }
}

//服务端和客户端都允许通过环境变量指定项目目录。
fn resolve_project_root() -> PathBuf {
    if let Some(root) = std::env::var_os("STONEHEARTH_ROOT") {
        return PathBuf::from(root);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        if dir.join("assets").is_dir() {
            return dir.to_path_buf();
        }
        if let Some(p1) = dir.parent().and_then(|p| p.parent())
            && p1.join("assets").is_dir()
        {
            return p1.to_path_buf();
        }
    }
    std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
}
