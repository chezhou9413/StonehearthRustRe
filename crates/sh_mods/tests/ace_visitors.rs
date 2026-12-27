pub mod common;
#[path = "ace_visitors/fixtures.rs"]
mod fixtures;
#[path = "ace_visitors/aquatic.rs"]
mod aquatic;

use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, WeatherKind, calendar::SIM_SECONDS_PER_HOUR};

//推进本城的来访时钟，不触发日常派工和其他战役。
fn arrive(world: &mut GameWorld, day: u32, hour: f32) {
    world.calendar.elapsed_days = day;
    world.calendar.set_hour(hour);
    world.step_mod_arrivals(0);
}

//核对访客骨骼、商店交接、营地、同行者身份以及往返路径的快照恢复。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_visitors() -> Result<(), Box<dyn std::error::Error>> {
    let db = common::ace_assets()?;
    let catalog = &db.resources.encounters;
    assert!(catalog.merchants.values().all(|m| m.model.is_some()));
    assert!(catalog.quests.values().flat_map(|q| q.actors.iter().chain(q.guests.iter().map(|g| &g.model)))
        .all(|model| catalog.visitors.contains_key(model)));
    for body in catalog.visitors.values() {
        db.load_rig(&body.rig)?;
        db.load_animation("idle", &body.idle)?;
        db.load_animation("run", &body.run)?;
        if let Some(gesture) = &body.gesture { db.load_animation("gesture", gesture)?; }
    }
    assert_eq!(catalog.traveler_hats.len(), 9);
    let market = catalog.market.as_ref().unwrap();
    assert_eq!((market.merchants.len(), market.event_stops.len()), (138, 3));
    assert_eq!(market.merchants.values().filter(|m| m.history_job.is_some()).count(), 10);
    for file in market.apparel.values().flat_map(|g| g.variants.iter().flatten().flatten())
        .filter(|p| !p.is_empty()).collect::<std::collections::BTreeSet<_>>() {
        db.load_qb(file)?;
    }
    for key in catalog.merchants.values().flat_map(|m| m.exhibits.values()).flat_map(|e| e.parts.iter().map(|p| &p.key))
        .collect::<std::collections::BTreeSet<_>>() {
        let (file, matrix) = key.rsplit_once('#').unwrap();
        assert!(db.load_qb(file)?.matrices.iter().any(|m| m.name.eq_ignore_ascii_case(matrix)), "{key}");
    }
    for path in catalog.traveler_hats.iter().flat_map(|h| h.models.iter().flatten()) { db.load_qb(path)?; }
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    world.players[0].is_camp_placed = true;
    world.players[0].online = true;
    world.paused = false;
    world.set_weather(WeatherKind::Sunny);
    world.set_season(sh_sim::Season::Spring);
    let mason = world.spawn_single_citizen(0, "石匠".into(), "工人".into()).unwrap();
    let citizen = world.citizens.iter_mut().find(|c| c.id == mason).unwrap();
    citizen.job = JobId::by_alias(&db.resources, "stonehearth:jobs:mason").unwrap();
    citizen.job_level = 2;
    let shop = world.invite_merchant(0, "stonehearth_ace:farming_shop_1", 0).unwrap();
    let (merchant, _) = world.walking_visitors().next().unwrap();
    let notice = world.visitor_info(merchant).unwrap().notice.unwrap();
    assert_eq!(notice.ref_id, Some(shop));
    world.viewer = 1;
    assert!(world.visitor_info(merchant).unwrap().notice.is_none());
    world.viewer = 0;
    world.step_active_quests(0.25);
    let pos = world.walking_visitors().next().unwrap().1.position;
    assert_eq!(world.visitor_info(merchant).unwrap().notice.unwrap().focus_pos, Some(pos));
    for open in [true, false] {
        world.apply_player_command(0, PlayerCommand::SetShopOpen { trader_id: shop, open });
    }
    assert!(world.visitor_info(merchant).unwrap().notice.is_none());
    world.step_active_quests(1.1 * SIM_SECONDS_PER_HOUR);
    assert!(world.visitor_info(merchant).is_none());

    arrive(&mut world, 8, 6.0);
    arrive(&mut world, 12, 8.0);
    let gift = world.campaigns.active_quests.iter().find(|q| q.tag.ends_with(":bone_gift_quest")).unwrap().id;
    let rattley = world.walking_visitors().find(|(_, a)| a.qb.ends_with("/rattley.qb")).unwrap().0;
    world.mod_supplies(0, db.resources.find("stonehearth_ace:resources:bone:bone_material").unwrap(), 5);
    assert!(world.complete_active_quest(0, gift));
    assert_eq!(world.visitor_poses().filter(|(_, p)| p.qb.ends_with("/sleeping_bag.qb")).count(), 2);
    assert_eq!(world.visitor_poses().filter(|(_, p)| p.qb.ends_with("/oak_log.qb")).count(), 9);
    let position = |w: &GameWorld| w.walking_visitors().find(|(id, _)| *id == rattley).unwrap().1.position;
    let start = position(&world);
    world.step_active_quests(0.2);
    let moving = position(&world);
    assert_ne!(start, moving);
    let snapshot = serde_json::to_vec(&world.town(0).story.visits)?;
    world.step_active_quests(15.0);
    world.town_mut(0).story.visits = serde_json::from_slice(&snapshot)?;
    assert_eq!(position(&world), moving);
    world.step_active_quests(30.0);
    assert_eq!(world.visitor_info(rattley).unwrap().activity, "正在扎营休息");
    let camp = position(&world);
    arrive(&mut world, 12, 9.0);
    arrive(&mut world, 14, 9.0);
    assert_eq!(position(&world), camp);
    let trip = world.visitor_info(rattley).unwrap().notice.unwrap().quest_id.unwrap();
    world.step_active_quests(0.5);
    assert_ne!(position(&world), camp);
    assert!(!world.abandon_active_quest(1, trip));
    assert!(world.abandon_active_quest(0, trip));
    assert!(world.visitor_poses().all(|(_, p)| !p.qb.ends_with("/sleeping_bag.qb")));
    world.step_active_quests(2.1 * SIM_SECONDS_PER_HOUR);
    assert!(world.visitor_info(rattley).is_none());
    market_preferences(&mut world);
    market_day(&mut world);
    wanted_prices(&mut world);
    previous_town(&mut world);
    fixtures::verify(&db)?;
    aquatic::verify(&db)?;
    Ok(())
}

//临时货单同时求购同一种原料。跨越两档配额时，批量报价、实付和再次出售的单价须一致。
fn wanted_prices(world: &mut GameWorld) {
    use sh_sim::storage::{CarriedItem, ItemQuality};
    let key = "stonehearth_ace:engineering_shop_1";
    let catalog = &world.resources;
    let merchant = &catalog.encounters.merchants[key];
    let kind = catalog.ids().find(|&id| {
        let d = catalog.get(id);
        d.meta.shop_sellable && (2..=10).contains(&d.meta.net_worth_gold)
            && !merchant.offers.iter().any(|offer| offer.0 == id)
    }).unwrap();
    let item_key = catalog.get(kind).key.clone();
    let price = catalog.get(kind).meta.net_worth_gold;
    let merchant = std::sync::Arc::make_mut(&mut world.resources).encounters.merchants.get_mut(key).unwrap();
    merchant.buys = None;
    merchant.wanted = [200, 300].map(|price_percent| sh_assets::encounters::Wanted {
        items: [kind].into_iter().collect(), chance: None, quantity: 1, price_percent,
    }).into();
    let stall = "stonehearth_ace:furniture:market_stall:stone:fancy";
    let cell = glam::IVec3::new(16, world.terrain.surface_y(16, 10).unwrap() + 1, 10);
    world.furniture.push(sh_sim::PlacedFurniture::new(5002, stall.into(), cell, 0.0, true, true, None));
    let trader_id = world.invite_merchant(0, key, 5002).unwrap();
    world.apply_player_command(0, PlayerCommand::SetShopOpen { trader_id, open: true });
    let ti = world.traders.iter().position(|t| t.id == trader_id).unwrap();
    world.step_active_quests(30.0);
    world.step_active_quests(2.0);
    assert!(world.visitor_poses().any(|(_, p)| p.qb.contains("/shop/tier_3/")));
    assert!(world.visitor_poses().any(|(_, p)| p.qb.contains("/shop/signs/")));
    let quality = ItemQuality::Normal;
    for _ in 0..3 { world.traders[ti].escrow.push(CarriedItem::new(kind, quality, 1)); }
    let estimate = world.shop_sale_quote(&world.traders[ti], &item_key, quality, 3);
    assert_eq!(estimate, (3, price * 6, u64::from(price * 6)));
    let gold = world.shop_gold(0);
    world.apply_player_command(0, PlayerCommand::ShopTransaction { trader_id, is_buy: false, item_key: item_key.clone(), count: 3 });
    assert_eq!(world.shop_gold(0), gold + price * 6);
    assert_eq!(world.shop_sale_quote(&world.traders[ti], &item_key, quality, 1).1, price);
    world.apply_player_command(0, PlayerCommand::SetShopOpen { trader_id, open: false });
    assert!(world.visitor_poses().any(|(_, p)| p.qb.contains("/shop/signs/")));
    world.step_active_quests(2.0);
    assert!(!world.visitor_poses().any(|(_, p)| p.qb.contains("/shop/signs/")));
}

//用本城命令核对偏好配额，低阶城镇不能越级控制其他商队。
fn market_preferences(world: &mut GameWorld) {
    use sh_sim::shop::{MarketChoice, MarketPriority};
    let change = |world: &mut GameWorld, id: &str, priority| {
        world.apply_player_command(0, PlayerCommand::SetMarketPreference {
            choice: MarketChoice::Category { id: id.into(), priority },
        });
    };
    let key = "stonehearth_ace:container_shop_1";
    let weight = world.market_weight(0, key).unwrap();
    change(world, "general_goods", MarketPriority::Encourage);
    assert_eq!(world.market_weight(0, key), Some(weight * 3));
    for id in ["general_goods", "resources", "wilderness"] { change(world, id, MarketPriority::Block); }
    assert_eq!(world.market_weight(0, key), None);
    assert_eq!(world.market_preferences(0).used(), [2, 0]);
    assert_eq!(world.market_preferences(0).priority("wilderness"), MarketPriority::Normal);
    for id in ["general_goods", "resources"] { change(world, id, MarketPriority::Normal); }
    let special = "stonehearth_ace:silk_road_shop";
    for enabled in [false, true] {
        world.apply_player_command(0, PlayerCommand::SetMarketPreference {
            choice: MarketChoice::Exclusive { id: special.into(), enabled },
        });
        assert_eq!(world.market_weight(0, special).is_some(), enabled);
    }
}

//只向模拟内存注入虚构档案，不创建或读取玩家的文件。
fn previous_town(world: &mut GameWorld) {
    use sh_sim::{shop::{MarketChoice, TradeArtisan, TradeTown}, storage::ItemQuality};
    world.town_progression.tier = 3;
    let q = ItemQuality::Masterwork;
    let kind = world.resources.ids().find(|&id| {
        let m = &world.resources.get(id).meta;
        m.shop_buyable && m.variable_quality && (1..=24).contains(&m.net_worth_gold)
    }).unwrap();
    let item = world.resources.get(kind);
    let key = item.key.clone();
    let artisan = TradeArtisan { name: "阿墨".into(), job: "stonehearth:jobs:blacksmith".into(), level: 6,
        best: vec![(item.uri.clone(), q)] };
    assert!(world.trade_town(0).is_none());
    world.apply_player_command(0, PlayerCommand::SetMarketPreference { choice: MarketChoice::History(true) });
    assert!(world.trade_town(0).is_some());
    world.load_trade_towns(vec![TradeTown { name: "旧城".into(), artisans: vec![artisan] }]);
    let trader_id = world.invite_merchant(0, "stonehearth_ace:persistence_blacksmith", 0).unwrap();
    assert!(world.walking_visitors().any(|(_, a)| a.outfit.is_some_and(|o| !o.layers.is_empty())));
    let ti = world.traders.iter().position(|t| t.id == trader_id).unwrap();
    let shop = &world.traders[ti];
    assert_eq!(shop.origin.as_deref(), Some("旧城"));
    assert_eq!(shop.artisan.as_deref(), Some("阿墨"));
    let sizes: Vec<_> = shop.items.iter().filter(|o| o.key == key).map(|o| o.stock).collect();
    assert_eq!(sizes, [7, 3, 1, 1]);
    let price = shop.items.iter().find(|o| o.key == key && o.quality == q).unwrap().buy_price(&world.resources);
    world.gold = price;
    world.apply_player_command(0, PlayerCommand::SetShopOpen { trader_id, open: true });
    world.apply_player_command(0, PlayerCommand::ShopTransaction {
        trader_id, is_buy: true, item_key: format!("{key}@4"), count: 1,
    });
    assert_eq!(world.shop_gold(0), 0);
    assert!(world.traders[ti].escrow.is_empty());
    assert!(world.dropped_items.iter().any(|d| d.quality == q && d.maker.is_some()));
    world.apply_player_command(0, PlayerCommand::SetMarketPreference { choice: MarketChoice::History(false) });
    assert!(world.trade_town(0).is_none());
}

//恶劣天气不开市。晴天由专用摊位招徕对应商人，重新开窗不刷新库存和商人资金。
fn market_day(world: &mut GameWorld) {
    let stall = "stonehearth_ace:furniture:market_stall:silk_road";
    let cell = glam::IVec3::new(10, world.terrain.surface_y(10, 10).unwrap() + 1, 10);
    world.furniture.push(sh_sim::PlacedFurniture::new(5001, stall.into(), cell, 0.0, true, true, None));
    world.town_mut(0).town_progression.trade_spent = 120_000;
    world.calendar.elapsed_days = 15;
    world.calendar.set_hour(8.0);
    world.set_weather(WeatherKind::Thunderstorm);
    world.step_caravans(0.5);
    assert!(world.traders.iter().all(|t| !t.market));
    world.calendar.elapsed_days += 1;
    world.set_weather(WeatherKind::Sunny);
    world.step_caravans(0.5);
    let shop = world.traders.iter().find(|t| t.market).unwrap();
    assert_eq!(shop.stall, Some(5001));
    assert_eq!(shop.merchant.as_deref(), Some("stonehearth_ace:silk_road_shop"));
    assert!((12.0..12.4).contains(&shop.remaining_hours));
    let (id, gold, stock) = (shop.id, shop.shopkeeper_gold, shop.items[0].stock);
    for open in [true, false, true, false] {
        world.apply_player_command(0, PlayerCommand::SetShopOpen { trader_id: id, open });
        let t = world.traders.iter().find(|t| t.id == id).unwrap();
        assert_eq!((t.opened, t.shopkeeper_gold, t.items[0].stock), (open, gold, stock));
    }
    assert_eq!(world.furniture.iter().find(|f| f.id == 5001).unwrap().stall_cooldown_hours, 0.0);
}
