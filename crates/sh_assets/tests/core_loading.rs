use sh_assets::{
    AssetDatabase, AssetPaths,
    loading::Progress,
    mod_manager::{CORE_ORDER, ModConfig},
};

//用客户端的仅本体配置加载实际资源，覆盖跨包引用、嵌套掉落表和联机标识的编译。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn load_core_assets() -> Result<(), Box<dyn std::error::Error>> {
    //从安装目录直接运行同一个测试程序时，验证打包后的资源和动态库。
    let cwd = std::env::current_dir()?;
    let root = cwd.ancestors().find(|p| p.join("assets/core/manifest.json").is_file())
        .ok_or("请在源码或游戏安装目录内运行资源测试")?;
    println!("资源目录 {}", root.display());
    let paths = AssetPaths::resolve(root.to_owned(), None)?;
    let config = ModConfig {
        active_order: CORE_ORDER.map(str::to_owned).into(),
        ..Default::default()
    };
    let mut report = |percent, stage: &str| println!("{percent:3}% {stage}");
    let mut progress = Progress::new(&mut report);
    let (db, _) = AssetDatabase::load(&paths, "zh-CN", Some(&config), None, &mut progress)
        .map_err(|e| format!("{} · {e}", progress.stage))?;
    assert_eq!(db.mod_config.active_order, CORE_ORDER);
    assert!(db.mod_issues.is_empty(), "本体加载诊断 {:#?}", db.mod_issues);

    //实际解析搬运与放置模型，以及主菜单尚未用到的庆典角色和动作。
    progress.stage(85, "核对物品与家具模型");
    for item in &db.resources.items {
        db.load_qb(&item.qb_path)?;
        if let Some(furniture) = &item.meta.furniture {
            db.load_qb(&furniture.placed_qb)?;
        }
    }
    progress.stage(95, "核对庆典嘉宾骨架与动作");
    let party = &db.vanilla.celebrations;
    let human = &db.vanilla.constants.construction.completion.emotes;
    for guest in &party.guests {
        db.load_qb(&guest.model)?;
        let rig = db.load_rig(&guest.rig)?;
        assert_eq!(guest.emotes.len(), if guest.walk.is_some() { human.len() } else { 1 }, "{}", guest.model);
        for &id in guest.actions.iter().chain(&guest.emotes).chain(&guest.walk) {
            let action = &party.actions[id];
            assert!(rig.bones.keys().any(|name| action.animation.sample_bone_mode(name, 0.0, false).is_some()),
                "嘉宾骨架 {} 没有与 {} 匹配的动画轨道", guest.rig, action.clip);
            if guest.walk.is_some() { assert!(action.animation.duration_sec() > 0.0, "{}", action.clip); }
        }
    }
    println!(
        "物品 {} 种，配方 {} 条，建筑模板 {} 个，庆典嘉宾 {} 种，动作 {} 组",
        db.resources.len(), db.vanilla.recipes.recipes.len(), db.building_templates.len(), party.guests.len(), party.actions.len()
    );
    progress.stage(100, "核心资源检查完成");
    Ok(())
}
