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
    serve(root).inspect_err(|e| log::error!("服务器异常退出，{e}"))
}

//服务端与房主共享内容加载和模拟入口。
fn serve(root: PathBuf) -> Result<(), String> {

    let mut port = DEFAULT_SERVER_PORT;
    let mut max_players: u8 = 8;
    let mut seed: u32 = 20260401;
    let mut biome = None;
    let mut kingdom = None;
    let mut difficulty = GameModeKind::Normal;
    let mut map_options = sh_assets::map_options::MapSettings::new();
    let mut room_name = "石炉独立联机服务器".to_string();
    let mut anarchy = false;
    let mut market_history = false;

    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let cli = AssetPaths::take_game_assets_arg(&mut args).map_err(|e| e.to_string())?;
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--port" if i + 1 < args.len() => {
                port = args[i + 1].parse().unwrap_or(DEFAULT_SERVER_PORT);
                i += 2;
            }
            "--max-players" if i + 1 < args.len() => {
                max_players = args[i + 1].parse::<u8>().unwrap_or(8).clamp(2, 8);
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
                kingdom = Some(args.get(i + 1).ok_or("--kingdom 需要王国完整标识")?);
                i += 2;
            }
            "--difficulty" => {
                difficulty = match args.get(i + 1).map(String::as_str) {
                    Some("peaceful") => GameModeKind::Peaceful,
                    Some("normal") => GameModeKind::Normal,
                    Some("hard") => GameModeKind::Hard,
                    _ => return Err("--difficulty 需要指定 peaceful、normal 或 hard".into()),
                };
                i += 2;
            }
            "--map-option" => {
                let (key, value) = args.get(i + 1).and_then(|s| s.split_once('='))
                    .ok_or("--map-option 需要提供 命名空间:选项=整数")?;
                map_options.insert(key.to_owned(), value.parse().map_err(|_| format!("地图选项 {key} 需要非负整数"))?);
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

    log::info!("[sh_server] 正在加载核心资产目录: {}", root.display());
    let paths = AssetPaths::resolve(root, cli).map_err(|e| e.to_string())?;
    let assets = AssetDatabase::open(&paths, "zh-CN").map_err(|e| e.to_string())?;

    let mut cfg = EmbarkConfig::new(seed, 7);
    if let Some(id) = kingdom {
        let slot = assets.vanilla.ecology.kingdoms.iter().map(|k| &k.kingdom_uri)
            .chain(assets.vanilla.kingdoms.iter().map(|k| &k.id))
            .position(|key| key == id).ok_or_else(|| format!("未知王国 {id}"))?;
        cfg.select_kingdom(slot, &assets.vanilla, false);
    }
    cfg.game_mode = difficulty;
    cfg.map_options = map_options;
    if let Some(biome) = biome {
        cfg.biome = assets.resources.biomes.iter()
            .find(|b| b.id == biome || b.kind.slot < 3 && b.kind.key().eq_ignore_ascii_case(biome))
            .ok_or_else(|| format!("未知群系 {biome}"))?.kind;
    }
    cfg.starting_season = assets.vanilla.ecology.biome(cfg.biome).default_starting_season;
    cfg.town_name = room_name.clone();
    let mut world = GameWorld::new_from_embark(
        &cfg,
        assets.resources.clone(),
        assets.crops.clone(),
        |pct, stage| log::info!("[sh_server] 世界初始化 {:3.0}% - {stage}", pct * 100.0),
    )?;
    world.mp_settings.allow_remote_connections = true;
    world.mp_settings.max_players = max_players;
    world.mp_settings.game_speed_anarchy = anarchy;
    world.mp_settings.server_port = port;
    world.mp_settings.room_name = room_name.clone();

    //独立服务端自动在可用陆地落营并解除暂停。
    let camp_cell = world.initial_camp_cell()?;
    world.finalize_camp_placement(camp_cell, 0, 0);
    if !world.is_camp_placed { return Err("房主落营失败，请检查初始物资包".into()); }

    let mut scripts = ModRuntime::load(&assets);
    scripts.fire_world_init(&mut world);
    if market_history {
        world.apply_player_command(0, sh_sim::PlayerCommand::SetMarketPreference {
            choice: sh_sim::shop::MarketChoice::History(true),
        });
    }

    let mut net = HostNetworkServer::bind(port).expect("启动独立服务器监听失败");
    log::info!(
        "[sh_server] 已启动！端口: {port} | 房间: {room_name} | 上限: {max_players} 人 | 生态: {} | 种子: {seed}",
        assets.resources.biome_label(cfg.biome)
    );
    log::info!("[sh_server] 客户端可在首页「多人联机」输入 127.0.0.1:{port} 或服务器 IP:{port} 加入。");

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
                "[sh_server] 第{}天 {} | 在线客机: {} | 总居民: {} | 怪物: {} | 天气: {} | 平均Tick: {:.2}ms",
                world.calendar.day,
                world.calendar.clock_text(),
                net.peer_count(),
                world.citizens.len(),
                world.hostiles.len(),
                world.weather.label(),
                avg_ms
            );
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
