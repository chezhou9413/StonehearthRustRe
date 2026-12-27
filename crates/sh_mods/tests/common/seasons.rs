use super::{answer, pages, visit};
use sh_sim::{EmbarkConfig, GameWorld, QuestObjective, Season, quests::QuestRequirementKind as Need};

//独立城镇不继承上一场节日的季节锁或来信。
fn town(db: &sh_assets::AssetDatabase, season: Season) -> GameWorld {
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(57, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    world.players[0].is_camp_placed = true;
    world.players[0].online = true;
    world.paused = false;
    world.set_season(season);
    world.spawn_single_citizen(0, "寻宝人".into(), "工人".into()).unwrap();
    world
}

//先用古甲碎片走快捷对话，再走完山民两轮委托。玩家不必交出鉴定样品。
pub(super) fn visitors(db: &sh_assets::AssetDatabase) {
    fisher(db);
    let mut w = town(db, Season::Summer);
    w.game_mode = sh_sim::GameModeKind::Hard;
    w.town_progression.tier = 1;
    let armor = "stonehearth_ace:loot:ancient_armor_fragment";
    let scholar = "stonehearth_ace:stranger_archeologist";
    w.mod_supplies(0, w.resources.find(armor).unwrap(), 1);
    visit(&mut w, 2, 6.0);
    assert!(w.festival_prompt(0, scholar, "archeologist_dialog").is_none());
    visit(&mut w, 2, 14.0);
    let (id, actor) = w.walking_visitors().find(|(_, a)| a.qb.ends_with("/archeologist.qb")).unwrap();
    let pos = actor.position;
    let prompt = w.visitor_info(id).unwrap().notice.unwrap();
    assert_eq!(prompt.focus_pos, Some(pos));
    assert_eq!(Some(prompt.id), w.festival_prompt(0, scholar, "archeologist_dialog"));
    let saved = serde_json::to_vec(&w.town(0).story).unwrap();
    w.town_mut(0).story = serde_json::from_slice(&saved).unwrap();
    assert!(w.walking_visitors().any(|(n, a)| n == id && a.position == pos));
    assert!(w.town(0).unlocked_recipes.contains("herbalist:carrot_seeds_recipe"));
    assert!(!w.town(0).unlocked_recipes.contains("herbalist:acacia_tree_seeds_recipe"));
    answer(&mut w, scholar, "archeologist_dialog", 1);
    assert_eq!(w.visitor_info(id).unwrap().notice.map(|b| b.id),
        w.festival_prompt(0, scholar, "archeologist_dialog.msg_be_quick"));
    answer(&mut w, scholar, "archeologist_dialog.msg_be_quick", 0);
    answer(&mut w, scholar, "archeologist_dialog.msg_farewell", 0);
    assert!(w.town(0).unlocked_recipes.contains("blacksmith:phoenix_cleric_armor"));
    assert_eq!(w.count_quest_item(0, armor), 1);
    let k = "stonehearth_ace:mountain_folk";
    w.town_progression.tier = 2;
    w.citizens[0].job = sh_sim::JobId::by_alias(&db.resources, "stonehearth:jobs:herbalist").unwrap();
    w.citizens[0].job_level = 4;
    visit(&mut w, 3, 6.0);
    assert_ne!(w.visitor_info(id).unwrap().activity, "正在离城");
    assert_eq!(w.citizens.len(), 1);
    visit(&mut w, 6, 6.0);
    assert_eq!(w.visitor_info(id).unwrap().activity, "正在离城");
    pages(&mut w, k, "dwarves_arrival", &["msg2", "msg3", "msg4", "msg5"]);
    let q = supplies(&mut w, k);
    assert!(w.complete_active_quest(0, q));
    answer(&mut w, k, "ore_reward", 0);
    visit(&mut w, 10, 6.0);
    pages(&mut w, k, "dwarves_return", &["msg2", "msg3", "msg4", "msg5"]);
    answer(&mut w, k, "glowshroom_planters", 0);
    assert_eq!(w.count_quest_item(0, "stonehearth_ace:planters:fungi:glowshroom"), 2);
    w.mod_supplies(0, db.resources.find("stonehearth_ace:resources:fungi:glowshroom").unwrap(), 4);
    let q = w.campaigns.active_quests.iter().find(|q| q.tag.starts_with(k)).unwrap().id;
    assert!(w.complete_active_quest(0, q));
    answer(&mut w, k, "ore_reward_2", 0);
    visit(&mut w, 14, 6.0);
    pages(&mut w, k, "dwarves_return_2", &["msg2", "msg2b", "msg3", "msg4"]);
    visit(&mut w, 14, 8.0);
    pages(&mut w, k, "karuna_returns", &["msg2", "msg3", "msg4"]);
    visit(&mut w, 15, 8.0);
    pages(&mut w, k, "dwarves_return_3", &["msg2", "msg2b", "msg3", "msg4", "msg5"]);
    for key in ["herbalist:herbalist_planter_fungi", "herbalist:herbalist_planter_fungi_wall", "blacksmith:brass_plate"] {
        assert!(w.town(0).unlocked_recipes.contains(key), "{key}");
    }
}

//渔夫与商人使用同一模型，只有来访的渔夫停留一天。此间不再派占星师进城。
fn fisher(db: &sh_assets::AssetDatabase) {
    let mut w = town(db, Season::Summer);
    w.game_mode = sh_sim::GameModeKind::Normal;
    w.town_progression.tier = 1;
    let job = sh_sim::JobId::by_alias(&db.resources, "stonehearth:jobs:trapper").unwrap();
    w.citizens[0].job = job;
    w.citizens[0].job_level = 1;
    w.mod_supplies(0, w.resources.find("stonehearth_ace:resources:starsteel:ore").unwrap(), 1);
    visit(&mut w, 8, 6.0);
    visit(&mut w, 8, 14.0);
    let (id, actor) = w.walking_visitors().find(|(_, a)| a.qb.ends_with("/fisher.qb")).unwrap();
    let body = &w.resources.encounters.visitors[actor.qb];
    assert_eq!((body.spawn_range, body.depart_minutes), ([1, 15], 60));
    assert_eq!((body.stay.unwrap().spawn_range, body.stay.unwrap().depart_minutes.get()), ([25, 50], 120));
    let prompt = w.festival_prompt(0, "stonehearth_ace:stranger_fisher", "fisher_dialog").unwrap();
    assert_eq!(w.visitor_info(id).unwrap().notice.unwrap().id, prompt);
    assert!(!w.walking_visitors().any(|(_, a)| a.qb.ends_with("/astrologer.qb")));
    visit(&mut w, 9, 14.0);
    assert!(w.bulletins.iter().all(|b| b.id != prompt));
    assert_eq!(w.visitor_info(id).unwrap().activity, "正在离城");
    assert_eq!(w.citizens.len(), 1);
    assert_eq!(w.citizens[0].job, job);
}

//按每行清单补足实体，混合材料允许使用同组中任意一种。
fn supplies(world: &mut GameWorld, festival: &str) -> u32 {
    let q = world.campaigns.active_quests.iter().find(|q| q.tag.starts_with(festival)).unwrap().clone();
    assert!(!q.description.contains("[str("), "{}", q.description);
    let QuestObjective::Deliver { requirements, .. } = q.objective else { panic!("应是交货单") };
    for req in requirements {
        let (item, count) = match req.kind {
            Need::CraftedItem { key, count, .. } => (world.resources.find(&key).unwrap(), count),
            Need::StockGroup { items, count, .. } => (items[0], count),
            _ => panic!("未预期的交货单"),
        };
        world.mod_supplies(0, item, count as usize);
    }
    q.id
}

//从花茎、染料到实地寻物。超时后收回道具，所有未完成的拾取都作废。
pub(super) fn spring(db: &sh_assets::AssetDatabase) {
    let key = "stonehearth_ace:firstbloom";
    //菜单地形只有两个区块，无法容纳间距超过十五格的十六个藏点。
    let cfg = EmbarkConfig::new(1702, 2, &db.vanilla);
    let mut world = GameWorld::new_from_embark(&cfg, db.resources.clone(), db.crops.clone(), |_, _| {}).unwrap();
    let landing = world.initial_camp_cell().unwrap();
    world.finalize_camp_placement(landing, 0, 0);
    //只推进节日时钟时不会经过城镇立旗任务，准备已经建制的一级城镇。
    world.town_progression.tier = 1;
    world.town_mut(0).town_progression.tier = 1;
    world.players[0].town_tier = 1;
    world.paused = false;
    world.set_season(Season::Spring);
    world.unlock_crop_for(0, "heirbloom");
    visit(&mut world, 1, 8.0);
    assert!(world.invite_festival(0, key));
    assert!(!world.invite_festival(0, key));
    visit(&mut world, 6, 8.0);
    pages(&mut world, key, "haru_arrival", &["msg2", "msg3", "msg3b", "msg4", "msg5", "msg6"]);
    answer(&mut world, key, "event_season_override_offer", 0);
    let order = supplies(&mut world, key);
    assert!(world.complete_active_quest(0, order));
    pages(&mut world, key, "stalk_quest_dialogue", &["msg2", "msg3", "msg4", "msg5", "msg6"]);
    let order = supplies(&mut world, key);
    assert!(world.complete_active_quest(0, order));
    answer(&mut world, key, "initial_preparation_quest_dialogue", 0);
    assert_eq!(world.count_quest_item(0, "stonehearth_ace:consumables:firstbloom:recipe"), 1);
    let items: Vec<_> = world.seasonal_finds().map(|(id, _)| id).collect();
    assert_eq!(items.len(), 8);
    //藏点随城镇剧情保存。地图实体快照只供空白地图建档，不能在同一地图重复揭露矿床。
    let saved = serde_json::to_vec(&world.town(0).story).unwrap();
    world.town_mut(0).story = serde_json::from_slice(&saved).unwrap();
    assert_eq!(world.seasonal_finds().map(|(id, _)| id).collect::<Vec<_>>(), items);
    let item = items[0];
    if world.find_action(0, item) == Some(true) { assert!(world.request_find(0, item, true)); }
    assert!(world.request_find(0, item, false));
    assert!(!world.request_find(0, item, false));
    //切换地图的时钟不推进寻路，让居民在目标格接单后再核对实际领取人。
    let pos = world.seasonal_finds().find(|(id, _)| *id == item).unwrap().1.position;
    let i = world.citizens.iter().position(|c| c.owner == 0 && !c.is_incapacitated()
        && c.golem.is_none() && c.carrying.is_none()).expect("落营后没有能空手拾取的居民");
    world.citizens[i].pos = glam::Vec3::from_array(pos);
    world.citizens[i].task = sh_sim::CitizenTask::Idle;
    visit(&mut world, 6, 8.1);
    visit(&mut world, 6, 8.2);
    assert!(world.seasonal_finds().all(|(id, _)| id != item), "目标 {item} {pos:?}，居民 {:?} {:?}，进度 {}",
        world.citizens[i].pos, world.citizens[i].task, serde_json::to_value(&world.town(0).story).unwrap()["gm"]["festivals"][key]);
    let collector = world.title_record(sh_assets::components::Kind::Citizen, world.citizens[i].id).unwrap();
    assert_eq!(collector.counts["totals/firstbloom_eggs_collected"], 1);
    visit(&mut world, 6, 16.0);
    assert!(world.seasonal_finds().next().is_none());
    pages(&mut world, key, "practice_egg_hunt_dialogue", &["msg2", "msg3"]);
    visit(&mut world, 7, 8.0);
    visit(&mut world, 7, 9.0);
    let order = supplies(&mut world, key);
    assert!(world.complete_active_quest(0, order));
    let level = ["egg_hunt_pre_dialogue", "egg_hunt_pre_dialogue_hard", "egg_hunt_pre_dialogue_easy"].into_iter()
        .find(|page| world.festival_prompt(0, key, page).is_some()).unwrap();
    answer(&mut world, key, level, 0);
    assert!(matches!(world.seasonal_finds().count(), 12 | 14 | 16));
    visit(&mut world, 8, 9.0);
    answer(&mut world, key, "quest_reward_tier_1", 0);
    assert_eq!(world.count_quest_item(0, "stonehearth_ace:consumables:firstbloom:recipe"), 2);
}

//未治的咬伤到期才会变身。重复咬伤只续时，圣水恢复原貌后短时禁止再感染。
pub(super) fn infection(db: &sh_assets::AssetDatabase) {
    use sh_assets::components::Kind;
    use sh_sim::{PlayerCommand, TonicSource, calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR}};
    let mut w = town(db, Season::Autumn);
    let id = w.citizens[0].id;
    let teeth = "stonehearth_ace:buffs:candledark:nibbles";
    let bite = "stonehearth_ace:buffs:candledark:bitten";
    let turned = "stonehearth_ace:buffs:candledark:turned";
    let water = "stonehearth_ace:consumables:candledark:blessed_water";
    let hour = (SIM_SECONDS_PER_HOUR / FIXED_TICK_DT).round() as u64;
    for _ in 0..4 { assert!(w.inflict_condition(id, teeth)); }
    w.tick_count += 2 * hour;
    w.step_one_tick();
    assert_eq!(w.citizens[0].conditions(&w.resources).next().unwrap().2, 3);
    assert!(w.inflict_condition(id, bite));
    assert!(w.inflict_condition(id, bite));
    assert_eq!(w.title_record(Kind::Citizen, id).unwrap().counts["buffs_gained/bitten"], 1);
    w.tick_count += 37 * hour;
    w.step_one_tick();
    let c = &w.citizens[0];
    assert!(c.conditions(&w.resources).any(|(d, _, _)| d.uri == turned && d.cannot_panic));
    assert!(c.condition_appearance(&w.resources).is_some());
    assert_eq!(c.condition_mind(&w.resources), 1);
    assert!(c.thoughts.iter().any(|t| t.key == "stonehearth:thoughts:candledark:turned"));
    assert!(!w.inflict_condition(id, bite));
    assert_eq!(w.title_record(Kind::Citizen, id).unwrap().counts["buffs_gained/turned"], 1);
    w.mod_supplies(0, w.resources.find(water).unwrap(), 1);
    w.apply_player_command(0, PlayerCommand::UseTownTonic { item_key: water.into(), source: TonicSource::Town });
    assert_eq!(w.count_quest_item(0, water), 0);
    assert!(w.citizens[0].condition_appearance(&w.resources).is_none());
    assert!(w.citizens[0].thoughts.iter().any(|t| t.key == "stonehearth:thoughts:candledark:turned_cured"));
    assert!(!w.inflict_condition(id, teeth));
    w.tick_count += hour / 6;
    assert!(w.inflict_condition(id, teeth));
}

//二级城镇迎接冬季使者。商人开始返程前不能提前交货，完成后可以领取实物卷轴。
pub(super) fn winter(db: &sh_assets::AssetDatabase) {
    let key = "stonehearth_ace:frostfeast_ace";
    let mut world = town(db, Season::Winter);
    visit(&mut world, 1, 6.0);
    assert!(world.festival_prompt(0, key, "tomtee_arrival").is_none());
    world.town_progression.tier = 2;
    visit(&mut world, 2, 6.0);
    visit(&mut world, 2, 7.0);
    visit(&mut world, 4, 8.0);
    pages(&mut world, key, "tomtee_arrival", &["msg2", "msg3", "msg3b", "msg4", "msg5", "msg6"]);
    answer(&mut world, key, "event_season_override_offer", 1);
    assert!(world.visitor_poses().any(|(_, p)| p.qb.ends_with("/tomtee.qb")));
    pages(&mut world, key, "quest_explanation_dialogue", &["msg3"]);
    visit(&mut world, 4, 15.0);
    let id = supplies(&mut world, key);
    if world.campaigns.active_quests.iter().any(|q| q.id == id && q.tag.contains("quest_timed_items")) {
        assert!(!world.complete_active_quest(0, id));
        visit(&mut world, 7, 16.0);
    }
    assert!(world.complete_active_quest(0, id));
    let reward = if world.festival_prompt(0, key, "quest_reward").is_some() { "quest_reward" } else { "quest_reward_2" };
    answer(&mut world, key, reward, 0);
    assert!((2..=6).contains(&world.count_quest_item(0, "stonehearth_ace:consumables:frostfeast:recipe")));
}
