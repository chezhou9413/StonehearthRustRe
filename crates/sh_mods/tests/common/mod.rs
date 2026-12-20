use sh_assets::{AssetDatabase, AssetPaths, loading::Progress, mod_manager::{CORE_ORDER, ModConfig}};

//只读加载本体资源，不读取玩家的模组选择和存档。
pub fn core_assets() -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    assets(ModConfig { active_order: CORE_ORDER.map(str::to_owned).into(), ..Default::default() }, "zh-CN")
}

//只在指定离线用例中加载本地构建的扩展，不把信任写回玩家配置。
pub fn ace_assets() -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    ace_localized("zh-CN")
}

//房主与客机各自选语言，玩法目录必须一致。
pub fn ace_localized(language: &str) -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    ace_with_maps(language, false)
}

//开发目录只在内存中选择指定组合，保留玩家的启用和信任配置。
pub fn ace_with_maps(language: &str, extra_map: bool) -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    if std::env::var("SH_TEST_ACE").as_deref() != Ok("1") {
        return Err("核实本地 ACE 原生库后设置 SH_TEST_ACE=1 才能执行此用例".into());
    }
    let mut config = ModConfig { active_order: CORE_ORDER.map(str::to_owned).into(), ..Default::default() };
    config.active_order.push("stonehearth_ace".into());
    config.trusted_native.push("stonehearth_ace".into());
    if extra_map {
        config.active_order.push("extra_map_options".into());
        config.trusted_native.push("extra_map_options".into());
    }
    let db = assets(config, language)?;
    if db.resources.find("stonehearth_ace:resources:starsteel:ore").is_none() {
        return Err("测试世界没有启用 ACE".into());
    }
    Ok(db)
}

//从工作区根目录定位资源包。
pub fn assets(config: ModConfig, language: &str) -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?.ancestors()
        .find(|p| p.join("assets/core/manifest.json").is_file())
        .ok_or("找不到核心玩法目录")?.to_owned();
    let paths = AssetPaths::resolve(root, None)?;
    let (db, locales) = AssetDatabase::load(&paths, language, Some(&config), None, &mut Progress::new(&mut |_, _| {}))?;
    locales.commit();
    Ok(db)
}
