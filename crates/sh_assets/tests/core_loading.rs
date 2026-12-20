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
    //客机可能使用不同的语言或未安装汉化包，显示文字不应影响联机。
    {
        let (guest, _) = AssetDatabase::load(&paths, "en", Some(&config), None, &mut progress)?;
        assert_eq!(db.resources.definition_stamp, guest.resources.definition_stamp, "切换语言改变了联机校验值");
        println!("中英文联机校验值一致 {:016x}", db.resources.definition_stamp);
    }

    //击败烟尘只爆发一次，避免合并时保留原有的持续发射和长寿命曲线。
    let smoke = db.load_cubemitter("stonehearth/data/horde/particles/death/death_poof.cubemitter.json")?;
    assert!(!smoke.loops && smoke.rate.continuous.is_none());
    assert_eq!(smoke.rate.bursts.len(), 1);
    assert_eq!(smoke.rate.bursts[0].max, 12);
    assert!(smoke.lifetime_sec.sample(0.0, 1.0) < 0.35);
    assert!(smoke.sample_color_srgb(0.0, 0.0, smoke.color_start.sample(0.0))[3] < 0.35);

    //关于页和环境效果按需读取，主菜单加载成功时这些跨包引用仍可能缺失。
    progress.stage(82, "核对声明、环境音和灯光挂点");
    let notice = db.vfs.read_string("stonehearth/ui/shell/about/attributions.html")?;
    assert!(notice.contains("<h2>"), "原版附带的第三方声明缺少正文");
    let load = |uri: &str| db.registry.load_merged_json(&db.vfs, uri);
    let flies = load("stonehearth:effects:rotten_food")?;
    let buzz = &flies["tracks"]["sound"];
    assert!(buzz["loop"] == true && buzz["track"].is_string() && buzz["volume"].as_f64().is_some_and(|v| v > 0.0 && v < 10.0));
    let lantern = load("sh_core:lantern_light")?;
    let mut lamps = 0;
    for item in &db.resources.items {
        let Some(effect) = item.meta.lamp.as_ref().and_then(|l| l.light_effect.as_deref()) else { continue };
        let doc = load(effect)?;
        let tracks = doc["tracks"].as_object().ok_or_else(|| format!("{effect} 缺少轨道"))?;
        let lantern_effect = effect.starts_with("stonehearth:effects:lamp_effect_")
            || effect.starts_with("stonehearth:effects:lamppost_effect_");
        let mut lights = 0;
        for track in tracks.values() {
            if let Some(emitter) = track["cubemitter"].as_str() {
                assert!(!emitter.ends_with("lamp_glow.cubemitter.json") && !emitter.ends_with("torch_glow.cubemitter.json"),
                    "{effect} 仍包含方形光晕 {emitter}");
            }
            if lantern_effect && let Some(path) = track["light"].as_str() {
                assert!(track["transforms"]["y"].is_number() && track.get("cubemitter").is_none(), "{effect}");
                let path = path.strip_prefix('/').ok_or_else(|| format!("{effect} 灯具引用未展开 {path}"))?;
                assert_eq!(load(path)?, lantern, "{effect}");
                lights += 1;
            }
        }
        if lantern_effect {
            assert_eq!(lights, if effect.contains("double") { 2 } else { 1 }, "{effect}");
            lamps += 1;
        }
    }
    assert!(lamps > 0, "核心资源中没有灯具");
    println!("灯具挂点核对完成，共 {lamps} 种灯具");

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
