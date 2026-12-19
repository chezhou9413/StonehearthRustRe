use sh_assets::{AssetDatabase, AssetPaths, loading::Progress, mod_manager::{CORE_ORDER, ModConfig}};

//只读加载本体资源，不读取玩家的模组选择和存档。
pub fn core_assets() -> Result<AssetDatabase, Box<dyn std::error::Error>> {
    let root = std::env::current_dir()?.ancestors()
        .find(|p| p.join("assets/core/manifest.json").is_file())
        .ok_or("找不到核心玩法目录")?.to_owned();
    let paths = AssetPaths::resolve(root, None)?;
    let config = ModConfig { active_order: CORE_ORDER.map(str::to_owned).into(), ..Default::default() };
    let (db, _) = AssetDatabase::load(&paths, "zh-CN", Some(&config), None, &mut Progress::new(&mut |_, _| {}))?;
    Ok(db)
}
