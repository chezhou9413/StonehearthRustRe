pub mod common;

use sh_assets::vanilla::treasure::Reward;
use sh_mods::ModRuntime;
use sh_net::SessionCatalog;
use sh_sim::{EmbarkConfig, GameModeKind, GameWorld, save};

//指定安装目录时只接受玩家已经启用并授权的两份原生扩展。
fn installed_assets(root: &std::path::Path, language: &str) -> Result<sh_assets::AssetDatabase, Box<dyn std::error::Error>> {
    use sh_assets::{AssetDatabase, AssetPaths, loading::Progress, mod_manager::{CORE_ORDER, ModConfig}};
    let mut config = ModConfig::load(root)?;
    let extra = ["stonehearth_ace", "extra_map_options"];
    //即使本机同时安装了其他包，离线验证也只绑定指定组合的原生库。
    config.active_order.retain(|name| CORE_ORDER.contains(&name.as_str()) || extra.contains(&name.as_str()));
    config.trusted_native.retain(|name| extra.contains(&name.as_str()));
    if !config.active_order.iter().map(String::as_str).eq(CORE_ORDER.into_iter().chain(extra))
        || extra.iter().any(|ns| !config.trusted_native.iter().any(|name| name == ns)) {
        return Err("安装目录需要四个基础模组、ACE 和自定义地图，并已授权这两个扩展".into());
    }
    let paths = AssetPaths::resolve(root.to_owned(), None)?;
    let (assets, _) = AssetDatabase::load(&paths, language, Some(&config), None, &mut Progress::new(&mut |_, _| {}))?;
    Ok(assets)
}

//用独立服务端的落营流程验证现场遭遇、临时存档和两次独立加载的联机目录。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_world() -> Result<(), Box<dyn std::error::Error>> {
    let installed = std::env::var_os("SH_TEST_ACE_INSTALL").map(std::path::PathBuf::from);
    let extra = installed.is_some() || std::env::var("SH_TEST_ACE_EXTRA_MAP").as_deref() == Ok("1");
    let load = |language| match installed.as_deref() {
        Some(root) => installed_assets(root, language),
        None => common::ace_with_maps(language, extra),
    };
    let db = load("zh-CN")?;
    //按群系检查实际有权重的落点，避免其他地图登记过同名实体掩盖漏表。
    for (biome, herb, fungus, tree) in [
        ("stonehearth:biome:temperate", "sage", "bolete", "apple"),
        ("stonehearth:biome:desert", "parsley", "desert_truffle", "date"),
        ("stonehearth:biome:arctic", "rose", "winter_morel", "pear"),
        ("stonehearth_ace:biome:highlands", "rose", "chanterelle", "plum"),
    ] {
        let slot = db.resources.biomes.iter().position(|b| b.id == biome).unwrap();
        let table = &db.vanilla.vegetation[slot];
        let node = |id: u16| &db.vanilla.landmarks.flora[table.sites[id as usize].species as usize].node;
        let plants = || table.bands.iter().flat_map(|b| &b.plants).filter_map(|(_, id)| id.map(node));
        let flower = plants().find(|n| n.uri == format!("stonehearth_ace:plants:{herb}")).unwrap();
        assert_eq!(db.resources.get(flower.harvest.unwrap()).uri, format!("stonehearth_ace:resources:herb:{herb}"));
        let mushroom = plants().find(|n| n.uri == format!("stonehearth_ace:fungi:{fungus}")).unwrap();
        assert_eq!(db.resources.get(mushroom.transplant.unwrap()).uri, mushroom.uri);
        assert_ne!(mushroom.transplant, mushroom.harvest);
        assert!(table.bands.iter().flat_map(|b| &b.trees).flat_map(|(_, t)| &t.sizes)
            .filter_map(|(_, id)| id.map(node)).any(|n| n.uri == format!("stonehearth_ace:trees:{tree}:large")
                && n.timber.is_some() && n.harvest.is_some() && n.renewal_hours.is_some()), "{biome}");
    }
    assert_eq!(db.resources.active_mods.len(), if extra { 6 } else { 5 });
    if extra { assert!(!db.resources.map_options.is_empty()); }
    let catalog = SessionCatalog::capture(&db.resources, &db.crops);
    let mut cfg = EmbarkConfig::new(1702, 2);
    cfg.game_mode = GameModeKind::Normal;
    let mut world = GameWorld::new_from_embark(&cfg, db.resources.clone(), db.crops.clone(), |_, _| {})?;
    let landing = world.initial_camp_cell()?;
    world.finalize_camp_placement(landing, 0, 0);
    assert!(world.is_camp_placed && !world.citizens.is_empty());
    let mut runtime = ModRuntime::load(&db);
    runtime.fire_world_init(&mut world);

    let birch = db.vanilla.landmarks.flora.iter().map(|flora| &flora.node)
        .find(|node| node.uri == "stonehearth_ace:trees:birch:ancient").ok_or("古桦树未登记")?;
    let loot = birch.loot.as_ref().ok_or("古桦树掉落表未加载")?;
    let entries = || loot.0.iter().flat_map(|g| &g.items);
    assert!(entries().any(|i| matches!(&i.reward, Reward::Item(_))));
    assert!(entries().any(|i| matches!(&i.reward, Reward::Spawn(s) if s.entity == "stonehearth:monsters:forest:entling")));
    let uri = "stonehearth_ace:monsters:forest:little_iron_golem";
    assert_eq!(ModRuntime::query(&world, 0, "encounter_registered", uri), Some(1));
    let table = &db.vanilla.ecology.biome(world.biome).mining_loot_by_kind["iron_ore"];
    assert!(table.0.iter().flat_map(|g| &g.items)
        .any(|i| matches!(&i.reward, Reward::Spawn(s) if s.entity == uri && s.depth_bias)));
    world.game_mode = GameModeKind::Peaceful;
    assert!(world.encounter_site(0, landing, uri).is_none());
    world.game_mode = GameModeKind::Normal;
    let cell = world.encounter_site(0, landing, uri).ok_or("营地附近没有遭遇落点")?;
    world.spawn_encounter(0, cell, uri, Some("矿坑遭遇"));
    let enemy = world.hostiles.last().unwrap();
    let model = world.hostile_model(enemy).to_owned();
    let id = enemy.id;
    assert!(model.contains("little_iron_golem"));
    assert_eq!(enemy.target_town, Some(0));
    assert_eq!(world.bulletins[0].recipient, Some(0));
    let rig = &db.vanilla.monsters_gm.spawn_rigs[&model];
    db.load_rig(&rig.rig)?;
    db.load_animation("idle", &rig.idle)?;
    db.load_animation("run", &rig.run)?;

    let temp = std::env::temp_dir().join(format!("sh-ace-{}", std::process::id()));
    std::fs::create_dir(&temp)?;
    let blob = save::prepare_save_payload(&world, "ace", false);
    save::write_save_files_atomic(&temp, &blob, Vec::new())?;
    let result = save::load_world_from_slot(&temp, "ace", db.resources.clone(), db.crops.clone());
    std::fs::remove_file(temp.join("saves/ace.shsave"))?;
    std::fs::remove_dir(temp.join("saves"))?;
    std::fs::remove_dir(&temp)?;
    let restored = result?;
    let peer = load("en")?;
    let remote: SessionCatalog = serde_json::from_slice(&serde_json::to_vec(&catalog)?)?;
    remote.check(&peer.resources, &peer.crops)?;
    let enemy = restored.hostiles.iter().find(|m| m.id == id).ok_or("读档后遭遇消失")?;
    assert_eq!(restored.hostile_model(enemy), model);
    assert_eq!(restored.citizens.len(), world.citizens.len());
    drop(restored);
    let packet = sh_net::server::build_full_snapshot(&world);
    let mut client = sh_net::client::apply_world_snapshot(serde_json::from_slice(&serde_json::to_vec(&packet)?)?,
        peer.resources.clone(), peer.crops.clone())?;
    let enemy = client.hostiles.iter().find(|m| m.id == id).ok_or("客机缺少遭遇")?;
    assert_eq!(client.hostile_model(enemy), model);
    let mut sent = world.capture_domain_snapshot();
    world.mod_counters.insert("stonehearth_ace:batch".to_owned(), 23);
    let changes = sent.take_changes(&world).ok_or("计数变化没有进入增量包")?;
    client.apply_domain_changes(serde_json::from_slice(&serde_json::to_vec(&changes)?)?)?;
    assert_eq!(client.mod_counters, world.mod_counters);
    println!("{} 个模组，{} 件物品，{} 种作物，{} 张配方，联机校验值 {:016x}",
        db.resources.active_mods.len(), db.resources.len(), db.crops.len(),
        db.vanilla.recipes.recipes.len(), db.resources.definition_stamp);
    Ok(())
}
