pub mod common;

use sh_assets::{AssetDatabase, mod_manager::{CORE_ORDER, ModConfig}, vanilla::StockpileFilterGroup};
use sh_mods::ModRuntime;
use sh_net::SessionCatalog;
use sh_sim::{AnimState, EmbarkConfig, GameWorld, calendar::FIXED_TICK_DT};

//按目录顺序比较实际收货标签，忽略显示语言。
fn tags(groups: &[StockpileFilterGroup]) -> Vec<&str> {
    groups.iter().flat_map(|g| &g.categories).map(|c| c.filter_tag.as_str()).collect()
}

//单独启用和搭配 ACE 时，集市原料、出发车和食盆都应保留各自的用途。
fn check_storage(db: &AssetDatabase) {
    let item = |uri: &str| db.resources.get(db.resources.find(uri).expect(uri));
    let pot = item("swamp_goblins:decoration:potted_cattail");
    assert!(pot.meta.furniture.is_some() && pot.meta.storage.is_none());
    let wagon = item("swamp_goblins:containers:embark_wagon").meta.storage.as_ref().expect("出发车缺少仓储");
    let materials = &db.vanilla.materials;
    assert_eq!(tags(&materials.storage_lists[wagon.filter_list as usize].groups), tags(&materials.stockpile_groups));
    let bowl = item("swamp_goblins:containers:pet_food_bowl").meta.storage.as_ref().expect("宠物食盆缺少仓储");
    assert!(bowl.is_pet_bowl && bowl.limit_all);
    assert_eq!(tags(&materials.storage_lists[bowl.filter_list as usize].groups),
        ["stockpile_raw_food", "stockpile_prepared_food", "stockpile_cooking_ingredient"]);
}

//不启用 ACE 时，用开发目录的两份扩展验证分餐动作与实物扣减。
fn frog_meal(config: ModConfig) -> Result<(), Box<dyn std::error::Error>> {
    let db = common::assets(config.clone(), "zh-CN")?;
    assert_eq!(db.mod_config.active_order, config.active_order);
    assert!(db.mod_issues.is_empty(), "{:#?}", db.mod_issues);
    check_storage(&db);
    let food = db.resources.find("swamp_goblins:food:frog_jerky").ok_or("蛙肉干未加载")?;
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 1, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    let mut runtime = ModRuntime::load(&db);
    runtime.fire_world_init(&mut world);
    world.spawn_single_citizen(0, "居民".into(), "工人".into()).unwrap();
    world.citizens[0].food_energy = 0.0;
    world.citizens[0].sleepiness = 0.0;
    world.spawn_resource_drops(glam::IVec2::splat(18), food, 1);
    let portions = world.dropped_items[0].food.portions;
    let mut pickup = false;
    for _ in 0..600 {
        runtime.advance(&mut world, FIXED_TICK_DT, |_| {});
        let c = &world.citizens[0];
        pickup |= c.anim_state == AnimState::CarryPickup;
        if c.food_energy > 0.0 { break; }
    }
    assert!(pickup && world.citizens[0].food_energy > 0.0, "蛙肉干未完成取餐");
    let left = world.dropped_items.iter().filter(|d| d.kind == food).map(|d| d.food.portions).sum::<u16>();
    assert_eq!(left, portions - 1);
    Ok(())
}

//按整合包的实际顺序加载，验证萤火虫氏族能落营且中英文客机可以加入。
#[test]
#[ignore = "需要本地媒体包及已核实的 ACE、自定义地图和沼泽哥布林原生扩展"]
fn swamp_goblins_world() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var("SH_TEST_SWAMP_GOBLINS").as_deref() != Ok("1") {
        return Err("核实三个模组的本地原生库后设置 SH_TEST_SWAMP_GOBLINS=1".into());
    }
    let mods = ["stonehearth_ace", "extra_map_options", "swamp_goblins"];
    let config = ModConfig {
        active_order: CORE_ORDER.into_iter().chain(mods).map(str::to_owned).collect(),
        trusted_native: mods.map(str::to_owned).into(),
        ..Default::default()
    };
    let mut without_ace = config.clone();
    without_ace.active_order.retain(|id| id != "stonehearth_ace");
    without_ace.trusted_native.retain(|id| id != "stonehearth_ace");
    frog_meal(without_ace)?;
    let db = common::assets(config.clone(), "zh-CN")?;
    assert_eq!(db.mod_config.active_order, config.active_order);
    assert!(db.mod_issues.is_empty(), "{:#?}", db.mod_issues);
    check_storage(&db);
    let food = db.resources.find("swamp_goblins:food:frog_jerky").ok_or("蛙肉干未加载")?;
    let spec = db.resources.get(food).meta.food.as_ref().ok_or("蛙肉干缺少分餐定义")?;
    assert_eq!(spec.serving_effect.as_deref(), Some("carry_pickup"));
    assert_eq!(spec.stacks_per_serving, 3);
    for uri in ["stonehearth_ace:food:fish_meat", "stonehearth_ace:food:kibble"] {
        let id = db.resources.find(uri).ok_or(uri)?;
        let food = db.resources.get(id).meta.food.as_ref().ok_or(uri)?;
        assert!(food.serving_effect.is_none() && food.pet_satisfaction > 0.0 && food.satisfaction == 0.0, "{uri}");
    }
    let golem = db.resources.find("swamp_goblins:monsters:golems:firefly_golem").ok_or("萤火虫魔像未加载")?;
    assert!(db.resources.get(golem).meta.golem.is_some());
    let mut cfg = EmbarkConfig::new(1702, 5, &db.vanilla);
    let kingdom = db.vanilla.ecology.kingdoms.iter().map(|k| &k.kingdom_uri)
        .chain(db.vanilla.kingdoms.iter().map(|k| &k.id))
        .position(|id| id == "swamp_goblins:kingdoms:firefly_clan").ok_or("缺少萤火虫氏族")?;
    cfg.select_kingdom(kingdom, &db.vanilla, false);
    cfg.biome = db.resources.biomes.iter().find(|b| b.id == "swamp_goblins:biome:swamp")
        .ok_or("缺少沼泽群系")?.kind;
    cfg.starting_season = db.vanilla.ecology.biome(cfg.biome).default_starting_season;
    let mut world = GameWorld::new_from_embark(&cfg, db.resources.clone(), db.crops.clone(), |_, _| {})?;
    let cell = world.initial_camp_cell()?;
    world.finalize_camp_placement(cell, 0, 0);
    assert!(world.is_camp_placed && !world.citizens.is_empty());
    let mut runtime = ModRuntime::load(&db);
    runtime.fire_world_init(&mut world);
    runtime.advance(&mut world, FIXED_TICK_DT, |_| {});
    let peer = common::assets(config, "en")?;
    SessionCatalog::capture(&db.resources, &db.crops).check(&peer.resources, &peer.crops)?;
    let packet = sh_net::server::build_full_snapshot(&world);
    let client = sh_net::client::apply_world_snapshot(serde_json::from_slice(&serde_json::to_vec(&packet)?)?,
        peer.resources, peer.crops)?;
    assert_eq!(client.biome, world.biome);
    assert_eq!(client.citizens.len(), world.citizens.len());
    println!("{} 个模组，{} 件物品，{} 种作物，{} 张配方，{} 名居民落营",
        db.resources.active_mods.len(), db.resources.len(), db.crops.len(),
        db.vanilla.recipes.recipes.len(), world.citizens.len());
    Ok(())
}
