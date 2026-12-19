use std::path::PathBuf;
use std::thread;
use std::time::{Duration, Instant};

use sh_assets::{AssetDatabase, AssetPaths};
use sh_net::HostNetworkServer;
use sh_mods::ModRuntime;
use sh_sim::{DEFAULT_SERVER_PORT, EmbarkConfig, GameWorld};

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
    let mut biome = "temperate";
    let mut room_name = "石炉独立联机服务器".to_string();
    let mut anarchy = false;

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
                biome = &args[i + 1];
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
            _ => i += 1,
        }
    }

    log::info!("[sh_server] 正在加载核心资产目录: {}", root.display());
    let paths = AssetPaths::resolve(root, cli).map_err(|e| e.to_string())?;
    let assets = AssetDatabase::open(&paths, "zh-CN").map_err(|e| e.to_string())?;

    let mut cfg = EmbarkConfig::new(seed, 7);
    cfg.biome = assets.resources.biomes.iter()
        .find(|b| b.id == biome || b.kind.slot < 3 && b.kind.key().eq_ignore_ascii_case(biome))
        .ok_or_else(|| format!("未知群系 {biome}"))?.kind;
    cfg.starting_season = assets.vanilla.ecology.biome(cfg.biome).default_starting_season;
    cfg.town_name = room_name.clone();
    let mut world = GameWorld::new_from_embark(
        &cfg,
        assets.resources.clone(),
        assets.crops.clone(),
        |pct, stage| log::info!("[sh_server] 世界初始化 {:3.0}% - {stage}", pct * 100.0),
    );
    world.mp_settings.allow_remote_connections = true;
    world.mp_settings.max_players = max_players;
    world.mp_settings.game_speed_anarchy = anarchy;
    world.mp_settings.server_port = port;
    world.mp_settings.room_name = room_name.clone();

    // 独立服务器启动时自动在地图中心附近搜索安全陆地完成房主落营并解除暂停，避免永久冻结
    let (cx0, cz0) = (world.terrain.size_x() / 2, world.terrain.size_z() / 2);
    let mut camp_cell = None;
    'find_center: for r in 0..=48i32 {
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs().max(dz.abs()) != r { continue; }
                let x = (cx0 + dx).clamp(24, world.terrain.size_x() - 25);
                let z = (cz0 + dz).clamp(24, world.terrain.size_z() - 25);
                if let Some(sy) = world.terrain.surface_y(x, z)
                    && sy > world.terrain.water_level + 1
                    && world.camp_hearth_cell(glam::IVec3::new(x, sy + 1, z), 0).is_ok()
                {
                    camp_cell = Some(glam::IVec3::new(x, sy + 1, z));
                    break 'find_center;
                }
            }
        }
    }
    world.finalize_camp_placement(camp_cell.ok_or("地图中心没有能安置旗帜和炉火的陆地")?, 0, 0);
    if !world.is_camp_placed { return Err("房主落营失败，请检查初始物资包".into()); }

    let mut scripts = ModRuntime::load(&assets);
    scripts.fire_world_init(&mut world);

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
