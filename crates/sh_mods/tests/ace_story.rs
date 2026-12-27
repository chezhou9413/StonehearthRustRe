pub mod common;
#[path = "common/alterations.rs"]
mod alterations;
#[path = "common/seasons.rs"]
mod seasons;

use sh_mods::ModRuntime;
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, QuestObjective, Season, WeatherKind};

//按游戏小时直接推进来访，隔开其他战役每日的邀约和日常派工对物资的预约。
fn visit(world: &mut GameWorld, day: u32, hour: f32) {
    world.calendar.elapsed_days = day;
    world.calendar.set_hour(hour);
    world.set_weather(WeatherKind::Sunny);
    world.step_mod_arrivals(0);
}

//沿原始选项顺序答复，过期或已经答过的选项不能再触发后续分支。
fn answer(world: &mut GameWorld, festival: &str, page: &str, choice: u8) {
    let id = world.festival_prompt(0, festival, page).unwrap_or_else(|| panic!("缺少对话 {festival} {page}"));
    let letter = world.bulletins.iter().find(|b| b.id == id).unwrap();
    assert!(letter.visible_for(0) && !letter.message.is_empty() && !letter.message.contains("i18n("), "{page} {}", letter.message);
    world.resolve_bulletin(0, id, choice);
    assert!(world.festival_prompt(0, festival, page).is_none(), "答复未生效 {page}");
}

//以默认选项读完一段连续对话。
fn pages(world: &mut GameWorld, festival: &str, first: &str, rest: &[&str]) {
    answer(world, festival, first, 0);
    for node in rest {
        answer(world, festival, &format!("{first}.{node}"), 0);
    }
}

//验证鉴定保留矿石、分阶段派遣石匠、工艺解锁及节庆任选一份糖果。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_story() {
    let db = common::ace_assets().unwrap();
    let mut runtime = ModRuntime::load(&db);
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    world.players[0].is_camp_placed = true;
    world.players[0].online = true;
    world.paused = false;
    world.set_season(Season::Spring);
    let worker = world.spawn_single_citizen(0, "旅人".into(), "工人".into()).unwrap();
    let mason = world.spawn_single_citizen(0, "石匠".into(), "工人".into()).unwrap();
    let citizen = world.citizens.iter_mut().find(|c| c.id == mason).unwrap();
    citizen.job = JobId::by_alias(&db.resources, "stonehearth:jobs:mason").unwrap();
    citizen.job_level = 2;
    let rid = |key: &str| db.resources.find(key).unwrap();
    let routes = &db.resources.encounters.return_routes;
    assert_eq!(routes.len(), 3);
    assert_eq!(routes[&1].interval_hours, [72, 144]);
    assert_eq!(routes[&0].interval_hours, [96, 192]);
    let northern = routes[&2].trades.iter().find(|trade| trade.template == "na_returning_crop_trader_encounter").unwrap();
    assert_eq!(northern.return_days, [3, 8]);
    assert_eq!(northern.deadline_hours, 18);
    assert!(northern.wants.contains(&(rid("stonehearth_ace:food:pears:pear_basket"), 3, 8)));
    let miner = &db.resources.encounters.merchants["stonehearth_ace:mining_shop_1"];
    assert!(miner.offers.iter().any(|&(item, range, _)| item == rid("stonehearth:resources:copper:ore") && range == [12, 20]));
    let quest = |w: &GameWorld, key: &str| w.campaigns.active_quests.iter().find(|q| q.tag == key).map(|q| q.id);
    let ore = "stonehearth_ace:resources:starsteel:ore";
    let star = "stonehearth_ace:astrologer";
    let gift = "stonehearth_ace:bone_gift_quest";
    let trip = "stonehearth_ace:mason_dispatch_quest";
    let bone = "stonehearth_ace:resources:bone:bone_material";
    assert!(!world.can_start_delivery(0, star));
    world.mod_supplies(0, rid(ore), 1);
    assert_eq!(world.count_quest_item(0, ore), 1);
    visit(&mut world, 8, 6.0);
    assert_eq!(quest(&world, star), None);
    visit(&mut world, 8, 14.0);
    let id = quest(&world, star).unwrap();
    let (visitor, _) = world.walking_visitors().find(|(_, a)| a.qb.ends_with("/astrologer.qb")).unwrap();
    assert!(world.visitor_poses().any(|(_, actor)| actor.qb.ends_with("/astrologer.qb")));
    assert!(!world.complete_active_quest(1, id));
    assert!(world.complete_active_quest(0, id));
    let stay = world.visitor_info(visitor).unwrap();
    assert_ne!(stay.activity, "正在离城");
    assert!(stay.notice.is_none());
    assert_eq!(world.citizens.len(), 2);
    assert_eq!(world.count_quest_item(0, ore), 1);
    assert!(world.delivery_completed(0, star));
    assert!(world.mod_state.stories.iter().any(|(_, id)| id == "stonehearth_ace:astrologer_teach"));
    runtime.advance(&mut world, 0.05, |_| {});
    assert!(!world.can_learn_mod_recipe(0, "blacksmith:starsteel_ingot"));
    visit(&mut world, 12, 8.0);
    assert_eq!(world.visitor_info(visitor).unwrap().activity, "正在离城");
    let id = quest(&world, gift).unwrap();
    world.mod_supplies(0, rid(bone), 5);
    assert!(world.complete_active_quest(0, id));
    assert_eq!(world.count_quest_item(0, bone), 0);
    let bowl = "stonehearth_ace:containers:pet_food_bowl:bone";
    assert_eq!(world.count_quest_item(0, bowl), 0);
    visit(&mut world, 12, 9.0);
    visit(&mut world, 14, 9.0);
    let id = quest(&world, trip).unwrap();
    assert_eq!(world.count_quest_item(0, bowl), 1);
    world.mod_supplies(0, rid(bone), 5);
    world.mod_supplies(0, rid("stonehearth:consumables:healing_tonic:small"), 2);
    world.mod_supplies(0, rid("stonehearth:food:veggie_stew"), 3);
    assert!(world.complete_active_quest(0, id));
    assert!(!world.complete_active_quest(0, id));
    let dispatch = |cid| PlayerCommand::DispatchAmberstone { quest_id: id, citizen_ids: vec![cid] };
    world.apply_player_command(0, dispatch(worker));
    assert!(world.citizens.iter().any(|c| c.id == worker));
    world.apply_player_command(0, dispatch(mason));
    assert!(!world.citizens.iter().any(|c| c.id == mason));
    let q = world.campaigns.active_quests.iter().find(|q| q.id == id).unwrap();
    assert!(matches!(q.objective, QuestObjective::DispatchTimer { total_hours, .. } if (36.0..=60.0).contains(&total_hours)));
    let snapshot = world.capture_domain_snapshot();
    world.apply_domain_snapshot(snapshot).unwrap();
    assert!(!world.delivery_completed(0, trip));
    world.step_active_quests(61.0 * sh_sim::calendar::SIM_SECONDS_PER_HOUR);
    assert!(world.delivery_completed(0, trip));
    assert_eq!(world.citizens.iter().filter(|c| c.id == mason).count(), 1);
    runtime.advance(&mut world, 0.05, |_| {});
    assert!(!world.can_learn_mod_recipe(0, "mason:mason_workbench_bone"));
    let autumn = "stonehearth_ace:candledark_ace";
    assert!(!world.invite_festival(0, autumn));
    world.set_season(Season::Autumn);
    visit(&mut world, 15, 8.0);
    assert!(world.can_invite_festival(0, autumn));
    assert!(!world.can_invite_festival(0, "stonehearth_ace:frostfeast_ace"));
    world.apply_player_command(0, PlayerCommand::ModAction { id: "stonehearth_ace:festival_invite".into(),
        text: autumn.into(), value: 0 });
    runtime.advance(&mut world, 0.05, |_| {});
    assert!(!world.invite_festival(0, autumn));
    visit(&mut world, 15, 9.0);
    visit(&mut world, 16, 8.0);
    assert!(quest(&world, "stonehearth_ace:elbezar").is_none());
    pages(&mut world, autumn, "elbezar_arrival", &["msg2", "msg3", "msg3b", "msg4"]);
    answer(&mut world, autumn, "event_season_override_offer", 1);
    let id = quest(&world, "stonehearth_ace:elbezar").unwrap();
    let unlit = "stonehearth_ace:decoration:candledark:gnarled_soulfire_tree:unlit";
    let tree = "stonehearth_ace:decoration:candledark:gnarled_soulfire_tree";
    assert!(!world.complete_active_quest(0, id));
    assert_eq!(world.count_quest_item(0, unlit), 1);
    assert!(world.settle_mod_cost(0, &[(rid(unlit), 1)], None));
    let cell = glam::IVec3::new(10, world.terrain.surface_y(10, 10).unwrap() + 1, 10);
    world.furniture.push(sh_sim::PlacedFurniture::new(5000, unlit.into(), cell, 0.0, true, true, None));
    assert!(world.complete_active_quest(0, id));
    assert!(world.furniture.iter().any(|f| f.id == 5000 && f.uri == tree && f.component_id.is_some()));
    pages(&mut world, autumn, "elbezar_explaining", &["msg2", "msg3", "msg3b", "msg4", "msg5", "msg6"]);
    pages(&mut world, autumn, "bonfires_created", &["msg2", "msg3"]);
    let guard = "stonehearth_ace:elbezar";
    assert_eq!(world.visitor_poses().filter(|(_, p)| p.qb.ends_with("/spirit_bonfire.qb")).count(), 3);
    visit(&mut world, 16, 23.0);
    pages(&mut world, autumn, "treat_explanation", &["msg2"]);
    assert!(!world.can_learn_mod_recipe(0, "cook:candledark_caramel_candy"));
    assert_eq!(quest(&world, "stonehearth_ace:candledark_treat"), None);
    assert!(world.quest_defence(0, guard).unwrap().hostiles.is_empty());
    visit(&mut world, 17, 0.0);
    visit(&mut world, 17, 8.0);
    assert!(world.quest_defence(0, guard).unwrap().hostiles.is_empty());
    assert_eq!(quest(&world, "stonehearth_ace:candledark_treat"), None);
    visit(&mut world, 17, 21.0);
    assert!(!world.quest_defence(0, guard).unwrap().hostiles.is_empty());
    let id = quest(&world, "stonehearth_ace:candledark_treat").unwrap();
    let scroll = "stonehearth_ace:consumables:candledark:recipe";
    let gifts = &world.campaigns.active_quests.iter().find(|q| q.id == id).unwrap().reward.items;
    let count = gifts[0].1;
    assert_eq!(gifts[0].0, scroll);
    assert!((1..=2).contains(&count));
    assert!(gifts.iter().skip(1).map(|(_, amount)| amount).sum::<u32>() <= 2);
    let before = world.count_quest_item(0, scroll);
    let candy = "stonehearth_ace:food:candledark:candy_apple";
    world.mod_supplies(0, rid(candy), 2);
    let offer = world.campaigns.active_quests.iter().find(|q| q.id == id).unwrap().bulletin_id.unwrap();
    assert_eq!(world.bulletins.iter().find(|b| b.id == offer).unwrap().choices.len(), 2);
    world.resolve_bulletin(0, offer, 0);
    world.resolve_bulletin(0, offer, 0);
    assert!(quest(&world, "stonehearth_ace:candledark_treat").is_none());
    assert_eq!(world.count_quest_item(0, candy), 1);
    assert_eq!(world.count_quest_item(0, scroll), before + count);
    runtime.advance(&mut world, 0.05, |_| {});
    let recipes = &db.resources.encounters.quests[guard].defence.as_ref().unwrap().recipes;
    let remaining = |w: &GameWorld| recipes.iter().filter(|id| w.can_learn_mod_recipe(0, id)).count();
    let unknown = remaining(&world);
    assert!(unknown > 1);
    let drop = world.dropped_items.iter().find(|item| item.kind == rid(scroll) && item.reserved_by.is_none()).unwrap();
    let source = sh_sim::installation::StockSelection::Exact(sh_sim::installation::ItemSource::Ground(drop.id));
    world.apply_player_command(0, PlayerCommand::UseRecipeScroll { item_key: scroll.into(), source });
    let first = &db.resources.encounters.scrolls[&rid(scroll)][0];
    assert!(first.iter().any(|k| world.town(0).unlocked_recipes.contains(k)));
    assert_eq!(remaining(&world), unknown - 1);
    assert_eq!(world.count_quest_item(0, scroll), before + count - 1);
    assert_eq!(world.count_quest_item(0, "stonehearth_ace:gizmos:candledark:pumpkin_patch"), 1);
    visit(&mut world, 17, 22.0);
    visit(&mut world, 18, 21.0);
    let late = world.campaigns.active_quests.iter().find(|q| q.tag == "stonehearth_ace:candledark_treat").unwrap().clone();
    let guest = db.resources.encounters.quests[&late.tag].guests.iter().find(|g| g.portrait == late.portrait_path).unwrap();
    world.step_active_quests(4.1 * sh_sim::calendar::SIM_SECONDS_PER_HOUR);
    assert!(world.bulletins.iter().any(|b| b.title == guest.trick.as_ref().unwrap().label));
    assert_eq!(world.quest_defence(0, guard).unwrap().cleared, 0);
    for n in 0..18 {
        let ids = world.quest_defence(0, guard).unwrap().hostiles.clone();
        assert!(!ids.is_empty());
        if n == 17 { assert_eq!(ids.len(), 4); }
        world.hostiles.retain(|h| !ids.contains(&h.id));
        visit(&mut world, 19 + n, 1.0);
        assert_eq!(world.quest_defence(0, guard).unwrap().cleared, n as u8 + 1);
        let intro = match n + 1 {
            5 => Some("elbezar_medium_raids_intro"), 11 => Some("elbezar_hard_raids_intro"),
            15 => Some("elbezar_insane_raids_intro"), 17 => Some("elbezar_boss_intro"), _ => None,
        };
        if let Some(name) = intro { answer(&mut world, autumn, name, 0); }
        visit(&mut world, 19 + n, 21.0);
    }
    assert!(world.quest_defence(0, guard).unwrap().markers.is_empty());
    assert!(quest(&world, "stonehearth_ace:candledark_finale").is_none());
    for recipe in recipes { world.unlock_recipe_for(0, recipe); }
    visit(&mut world, 37, 1.0);
    answer(&mut world, autumn, "elbezar_quest_completion", 0);
    let finale = quest(&world, "stonehearth_ace:candledark_finale").unwrap();
    assert!(world.complete_active_quest(0, finale));
    assert!(world.furniture.iter().any(|f| f.id == 5000 && f.uri.ends_with("gnarled_soulfire_tree:monument")));
    pages(&mut world, autumn, "epilogue_dialog", &["msg2", "msg3", "msg3b", "msg4", "msg5"]);
    assert!(world.town_celebrating(0));
    festival_guests(&db, &mut world, late);
    seasons::spring(&db);
    seasons::winter(&db);
    seasons::infection(&db);
    seasons::visitors(&db);
    alterations::run(&db);
    silk_road(&db);
}

//每位客人都走一次拒绝路径，检查短效状态、恢复后的外观和各波角色的实际资源。
fn festival_guests(db: &sh_assets::AssetDatabase, world: &mut GameWorld, mut q: sh_sim::quests::ActiveQuest) {
    use sh_assets::encounters::GuestEffectKind;
    let guests = &db.resources.encounters.quests[&q.tag].guests;
    assert_eq!(guests.len(), 8);
    let appearance = world.citizens[0].appearance_id;
    for guest in guests {
        world.citizens[0].buffs.tick(6.0 * sh_sim::calendar::SIM_SECONDS_PER_HOUR, &db.resources);
        let c = &world.citizens[0];
        let courage = c.courage(world);
        let will = c.willpower(world);
        q.id += 1000;
        q.portrait_path.clone_from(&guest.portrait);
        q.bulletin_id = None;
        world.campaigns.active_quests.push(q.clone());
        assert!(world.abandon_active_quest(0, q.id));
        let trick = guest.trick.as_ref().unwrap();
        let Some(index) = trick.effect_index else { continue };
        let c = &world.citizens[0];
        if matches!(&db.resources.encounters.guest_effects[index as usize].effect, GuestEffectKind::Shower { .. }) {
            world.tick_count += 1000;
            assert!(world.visitor_poses().any(|(_, p)| p.qb.contains("/candledark/frog/")));
            continue;
        }
        let (_, variant, effect) = c.buffs.guest_effects(&db.resources).find(|(n, _, _)| *n == index).unwrap();
        match effect {
            GuestEffectKind::Fright { .. } => assert!((c.courage(world) - courage * 0.75).abs() < 0.01),
            GuestEffectKind::Fatigue { .. } => assert!((c.willpower(world) - will * 0.5).abs() < 0.01),
            GuestEffectKind::Fog { .. } => {
                assert!(c.movement_stat(world) <= 50.0);
                let uri = db.resources.encounters.guest_effects[index as usize].visual.as_ref().unwrap();
                let fx = db.registry.load_merged_json(&db.vfs, uri).unwrap();
                db.load_cubemitter(fx["tracks"]["creepy_fog"]["cubemitter"].as_str().unwrap().trim_start_matches('/')).unwrap();
            }
            GuestEffectKind::HairDye { colors } => assert!(!db.load_material_map_entries(&colors[variant as usize]).unwrap().is_empty()),
            GuestEffectKind::Dance { radius } => assert_eq!(*radius, 3),
            GuestEffectKind::Shower { .. } => unreachable!(),
        }
    }
    let c = &mut world.citizens[0];
    c.buffs.tick(6.0 * sh_sim::calendar::SIM_SECONDS_PER_HOUR, &db.resources);
    assert_eq!(c.appearance_id, appearance);
    assert!(c.buffs.guest_effects(&db.resources).next().is_none());
    let data = &db.vanilla.monsters_gm;
    for uri in db.resources.creatures.spawns.keys().filter(|k| k.starts_with("stonehearth_ace:monsters:candledark:")) {
        for path in data.spawn_models[uri].iter().chain(data.spawn_outfits.get(uri).into_iter().flatten()) {
            let rig = &data.spawn_rigs[path];
            db.load_qb(path).unwrap();
            db.load_rig(&rig.rig).unwrap();
            db.load_animation("idle", &rig.idle).unwrap();
            db.load_animation("run", &rig.run).unwrap();
        }
        if uri.ends_with(":boss") { assert!(!data.spawn_outfits[uri].is_empty()); }
    }
}

//依次经历接受报价、备货、回访和结算，验证拒绝退货、重复答复以及全部声望奖励。
fn silk_road(db: &sh_assets::AssetDatabase) {
    let key = "stonehearth_ace:dom_vandon_arrival_quest";
    let campaign = &db.resources.encounters.trade_campaigns[key];
    assert_eq!(campaign.routes.len(), 3);
    assert_eq!(campaign.milestones.keys().copied().collect::<Vec<_>>(), [4, 10, 18]);
    let mut runtime = ModRuntime::load(db);
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(19, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    world.players[0].is_camp_placed = true;
    world.players[0].online = true;
    world.paused = false;
    world.set_season(Season::Spring);
    world.spawn_single_citizen(0, "商队接待员".into(), "工人".into()).unwrap();
    let entrance = &db.resources.encounters.quests[key];
    assert_eq!(entrance.arrival.as_ref().unwrap().min_worth, 8000);
    world.towns[0].scores.inventory = 7999.0;
    visit(&mut world, 3, 7.0);
    assert!(world.campaigns.active_quests.iter().all(|q| q.tag != key));
    world.gold = 8000;
    world.players[0].gold = world.gold;
    world.towns[0].scores.inventory = 8000.0;
    visit(&mut world, 4, 7.0);
    let id = world.campaigns.active_quests.iter().find(|q| q.tag == key).unwrap().id;
    for &(kind, n) in &entrance.requires { world.mod_supplies(0, kind, n.into()); }
    world.mod_supplies(0, db.resources.find("stonehearth:food:veggie_stew").unwrap(), 6);
    assert!(world.complete_active_quest(0, id));
    runtime.advance(&mut world, 0.05, |_| {});
    assert!(world.crop_known(0, "paddy"));
    visit(&mut world, 4, 8.0);
    let route = &campaign.routes[&(world.player_kingdom(0) as u8)];
    let letter = |w: &GameWorld| w.bulletins.iter().find(|b| b.title.starts_with("丝绸之路 · 唐万东")
        && b.choices.len() == 2).map(|b| b.id);
    for turn in 0..=18 {
        let before = world.trade_reputation(0, key).unwrap();
        if before >= 18 { break; }
        visit(&mut world, 14 + 10 * turn, 8.0);
        let offer = letter(&world).unwrap();
        world.resolve_bulletin(0, offer, 0);
        for t in &route.trades {
            for &(kind, _, hi) in &t.wants {
                let n = world.count_quest_item(0, &db.resources.get(kind).uri);
                if n < hi { world.mod_supplies(0, kind, (hi - n) as usize); }
            }
        }
        world.step_caravans(8.0 * 24.0);
        let returned = letter(&world).unwrap();
        let choice = u8::from(turn == 0);
        world.resolve_bulletin(0, returned, choice);
        let after = world.trade_reputation(0, key).unwrap();
        world.resolve_bulletin(0, returned, 0);
        assert_eq!(world.trade_reputation(0, key), Some(after));
        if turn == 0 { assert_eq!(before, after); } else { assert!((1..=3).contains(&(after - before))); }
        runtime.advance(&mut world, 0.05, |_| {});
    }
    assert!(world.trade_reputation(0, key).unwrap() >= 18);
    assert!(world.crop_known(0, "coffee_bush") && world.crop_known(0, "tea_bush"));
    assert!(world.town(0).unlocked_recipes.contains("potter:silk_road_market_stall"));
    let shop = "stonehearth_ace:silk_road_shop";
    let groups = &db.resources.encounters.merchants[shop].exclusive_offers;
    assert_eq!(groups.len(), 14);
    assert_eq!(groups.iter().map(|g| g.items.len()).sum::<usize>(), 102);
    assert!(world.invite_merchant(0, shop, 0).is_none());
    let stall = "stonehearth_ace:furniture:market_stall:silk_road";
    let cell = glam::IVec3::new(10, world.terrain.surface_y(10, 10).unwrap() + 1, 10);
    world.furniture.push(sh_sim::PlacedFurniture::new(5001, stall.into(), cell, 0.0, true, true, None));
    let id = world.invite_merchant(0, shop, 5001).unwrap();
    assert!(world.invite_merchant(0, shop, 5001).is_none());
    let goods = &world.traders.iter().find(|t| t.id == id).unwrap().items;
    for group in groups {
        let [min, max] = group.count.map(u32::from);
        let mut count = 0;
        for &kind in &group.items {
            let item = db.resources.get(kind);
            let mut stock = 0;
            for entry in goods.iter().filter(|o| o.key == item.key) {
                assert_eq!(entry.price_multiplier, f32::from(group.price_percent.get()) / 100.0);
                if group.fine_percent == Some(100) { assert_eq!(entry.quality, sh_sim::storage::ItemQuality::Fine); }
                if group.fine_percent == Some(0) { assert_eq!(entry.quality, sh_sim::storage::ItemQuality::Normal); }
                stock += entry.stock;
            }
            if stock == 0 { continue; }
            count += 1;
            assert!((min..=max).contains(&stock));
        }
        assert!(count <= group.max_unique.get());
        if min > 0 && group.items.iter().all(|&id| db.resources.get(id).meta.rarity == "common") {
            assert_eq!(count, group.max_unique.get());
        }
    }
}
