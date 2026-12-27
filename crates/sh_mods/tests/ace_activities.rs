pub mod common;

use glam::{IVec3, Vec3};
use sh_mods::ModRuntime;
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, VoxelMaterial, activities::{Activity, Order}};

//直接跨过长冷却，保留找工、走路、动作与最终结算。
fn until(w: &mut GameWorld, done: impl Fn(&GameWorld) -> bool) {
    for _ in 0..1800 {
        if done(w) { return; }
        w.step_one_tick();
    }
    assert!(done(w), "职业 {:?}，任务 {:?}，设施 {:?}", w.citizens[0].job, w.citizens[0].task,
        w.furniture.iter().map(|f| (&f.uri, &f.activity, f.reserved_by)).collect::<Vec<_>>());
}

//覆盖派工开关、修理、阶段继承、鱼笼冲突、选点归属和收笼。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_activities() {
    let db = common::ace_assets().unwrap();
    let data = &db.resources.activities;
    assert_eq!((data.training.len(), data.research.len(), data.fishing.len()), (8, 2, 1));
    for path in data.fishing.values().flat_map(|t| &t.models)
        .chain(data.research.values().flat_map(|g| &g.modes).flat_map(|m| &m.stages).map(|s| &s.model)) {
        db.load_qb(path).unwrap();
    }
    let fresh = |job| {
        let mut w = GameWorld::menu_world(&EmbarkConfig::new(18, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
        w.is_camp_placed = true;
        //本用例验证最新称号在手动选择前的归属。
        w.town_mut(0).preferences.highest_renown = false;
        let y = w.terrain.surface_y(12, 12).unwrap() + 1;
        w.spawn_single_citizen(0, "练习".into(), "工人".into()).unwrap();
        let c = &mut w.citizens[0];
        c.pos = Vec3::new(9.5, y as f32, 12.5);
        c.job = job;
        c.job_level = 1;
        (w, IVec3::new(12, y, 12))
    };
    let (mut w, cell) = fresh(JobId::Footman);
    let mut peer = fresh(JobId::Footman).0;
    let mut baseline = w.capture_domain_snapshot();
    let actor = w.citizens[0].id;
    let table = &db.resources.titles;
    assert_eq!((table.population.len(), table.equipment.len()), (100, 16));
    let stat = "totals/levels";
    let title = |owner: u8, w: &mut GameWorld| w.apply_player_command(owner, PlayerCommand::ChooseTitle {
        citizen_id: actor, choice: sh_sim::titles::Choice::Fixed(stat.into()),
    });
    assert!(!w.credit_title(1, actor, stat, 6));
    assert!(!w.credit_title(0, actor, "totals/unknown", 6));
    assert!(w.credit_title(0, actor, stat, 5));
    title(0, &mut w);
    let kind = sh_assets::components::Kind::Citizen;
    assert_eq!(w.title_record(kind, actor).unwrap().choice, sh_sim::titles::Choice::Latest);
    assert!(w.credit_title(0, actor, stat, 1));
    title(1, &mut w);
    assert_eq!(w.title_record(kind, actor).unwrap().choice, sh_sim::titles::Choice::Latest);
    title(0, &mut w);
    assert!(w.credit_title(0, actor, stat, 5));
    peer.apply_domain_changes(baseline.take_changes(&w).unwrap()).unwrap();
    let record = peer.title_record(kind, actor).unwrap();
    assert_eq!(record.choice, sh_sim::titles::Choice::Fixed(stat.into()));
    assert_eq!(record.displayed(&table.population).unwrap().renown, 900);
    assert_eq!(w.renown(&w.citizens[0]), 900);
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    assert_eq!(w.title_record(kind, actor).unwrap(), record);
    let dummy = "stonehearth_ace:gizmos:training_dummy";
    w.dev_instant_place_furniture(0, dummy.into(), cell, 0.0, false);
    let actor = w.citizens[0].id;
    let train = |enabled| PlayerCommand::AllowTraining { citizen_id: actor, enabled };
    w.apply_player_command(1, train(false));
    assert!(!w.citizens[0].avoid_training);
    w.apply_player_command(0, train(false));
    for _ in 0..250 { w.step_one_tick(); }
    assert!(w.furniture[0].activity.is_none());
    w.apply_player_command(0, train(true));
    until(&mut w, |w| w.furniture[0].activity.is_some());
    assert!(w.furniture[0].training_health(1300) < 1300);
    assert!(w.citizens[0].job_xp > 0.0);
    w.furniture[0].activity = Some(Box::new(Activity::Training { health: 1 }));
    w.citizens[0].job = JobId::Engineer;
    until(&mut w, |w| w.furniture[0].training_health(1300) == 1300);

    let (mut w, cell) = fresh(JobId::Herbalist);
    w.citizens[0].job_level = 6;
    let key = "stonehearth_ace:herbalist:exploration_garden";
    let id = w.dev_instant_place_furniture(0, key.into(), cell, 0.0, false);
    let study = |order| PlayerCommand::Activity { furniture_id: id, order };
    w.apply_player_command(1, study(Order::Study(1)));
    assert_eq!(w.furniture[0].study_state().0, 0);
    w.apply_player_command(0, study(Order::Study(1)));
    until(&mut w, |w| w.furniture[0].study_state().1 == 1);
    w.apply_player_command(0, study(Order::Study(0)));
    let saved = w.furniture[0].study_state();
    assert_eq!(saved.0, 1);
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    assert_eq!(w.furniture[0].study_state(), saved);
    let known = w.town(0).unlocked_crops.len();
    for _ in 0..21 {
        if w.furniture[0].uri != key || w.town(0).unlocked_crops.len() > known { break; }
        let progress = w.furniture[0].study_state();
        w.tick_count = progress.3;
        until(&mut w, |w| w.furniture[0].study_state() != progress);
    }
    assert!(w.town(0).unlocked_crops.len() > known);

    let (mut w, cell) = fresh(JobId::Herbalist);
    w.citizens[0].job_level = 6;
    let expired = format!("{key}:expired");
    let id = w.dev_instant_place_furniture(0, expired.clone(), cell, 0.0, false);
    assert!(!w.installation_cell_allowed(db.resources.find(&expired).unwrap(), cell, 0.0, Some(id), None));
    let dirt = db.resources.find("stonehearth_ace:landmark:terrain:dirt_patch:small").unwrap();
    w.spawn_resource_drops(glam::IVec2::splat(9), dirt, 1);
    until(&mut w, |w| w.furniture[0].uri == key);
    assert_eq!(w.furniture[0].id, id);
    assert!(w.dropped_items.iter().all(|d| d.kind != dirt));
    assert!(w.citizens[0].carrying.is_none());

    let (mut w, cell) = fresh(JobId::Worker);
    let drink = "stonehearth_ace:drink:wine_prickly_pear:serving_pitcher";
    w.citizens[0].extra_traits.push("stonehearth_ace:traits:alcohol_intolerance".into());
    w.dev_instant_place_furniture(0, drink.into(), cell, 0.0, false);
    let actor = w.citizens[0].id;
    w.change_mod_need(0, actor, 0, -900);
    let before = w.mod_need_level(actor, 0);
    until(&mut w, |w| w.furniture[0].servings().is_some_and(|s| s.portions == 13));
    assert!(w.mod_need_level(actor, 0) > before);
    assert!(w.citizens[0].thoughts.iter().any(|t| t.key == "stonehearth:thoughts:drinking:alcohol_intolerant_had_alcohol"));
    let upset = db.resources.abilities.status_ids["stonehearth_ace:upset_belly"];
    assert_eq!(w.mod_state.battle.status(sh_sim::mod_combat::Unit::citizen(actor), upset, w.tick_count).0, 1);
    assert!(w.furniture[0].open_servings(&db.resources));
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    assert_eq!(w.furniture[0].servings().unwrap().portions, 13);

    let (mut w, center) = fresh(JobId::Worker);
    let marks = &db.vanilla.landmarks;
    assert_eq!(db.resources.activities.vines.len(), 3);
    let face = marks.vines.values().find(|v| v.top.is_some() && v.side.is_some()).unwrap();
    for n in [face.side.unwrap(), face.top.unwrap()] {
        db.load_qb(marks.flora[n as usize].node.model.as_ref().unwrap()).unwrap();
    }
    for x in -5..=5 {
        for z in -5..=5 {
            w.set_terrain_voxel(center + IVec3::new(x, -1, z), VoxelMaterial::Grass);
        }
    }
    let seed = "stonehearth_ace:vines:lingonberry_bush:seed";
    let placed = w.submit_placement(0, seed.into(), center, 0.0, true, None).unwrap();
    assert!(placed.furniture_id.is_none());
    let hour = (sh_sim::calendar::SIM_SECONDS_PER_HOUR / sh_sim::calendar::FIXED_TICK_DT).round() as u64;
    for n in 1..=8 {
        w.tick_count = n * 24 * 10 * hour - 1;
        w.step_one_tick();
    }
    let plants = w.harvest_nodes.iter().filter(|n| n.planted_by == Some(0)).count();
    assert!((2..=16).contains(&plants), "越橘扩散数量 {plants}");
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    w.tick_count += 24 * 10 * hour - 1;
    w.step_one_tick();
    assert_eq!(w.harvest_nodes.iter().filter(|n| n.planted_by == Some(0)).count(), plants);

    let (mut w, p) = fresh(JobId::Trapper);
    for x in 3..=22 {
        for z in 13..=21 {
            for y in 1..=3 { w.set_terrain_voxel(IVec3::new(x, p.y - y, z), VoxelMaterial::WaterDeep); }
        }
    }
    let key = "stonehearth_ace:trapper:fish_trap_anchor";
    let actor = w.citizens[0].id;
    assert_eq!(w.fish_trap_slots(0), (0, 3));
    let point = |x| format!(r#"[{{"cell":[{x},{},12]}}]"#, p.y);
    assert!(w.fish_trap_site(1, actor, key, &point(12)).is_none());
    let mut runtime = ModRuntime::load(&db);
    w.apply_player_command(0, PlayerCommand::ModAction { id: "stonehearth_ace:set_fish_trap".into(),
        text: point(12), value: actor.into() });
    runtime.advance(&mut w, 0.05, |_| {});
    assert_eq!(w.fish_trap_slots(0), (1, 3));
    let first = w.furniture[0].id;
    assert!(w.furniture[0].fish_trap().unwrap().due.is_some());
    assert!(!w.place_fish_trap(0, actor, key.into(), &point(12)));
    assert!(w.place_fish_trap(0, actor, key.into(), &point(14)));
    let t = w.furniture[0].fish_trap().unwrap();
    assert_eq!(t.conflicts, 1);
    assert_eq!(t.volume, 19 * 9 * 3 / 2);
    assert!(t.due.is_none());
    w.apply_player_command(0, PlayerCommand::Activity { furniture_id: w.furniture[1].id, order: Order::Remove });
    w.apply_player_command(0, PlayerCommand::Activity { furniture_id: first, order: Order::Capture(true) });
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    let t = w.furniture[0].fish_trap().unwrap();
    assert!(t.capture && t.conflicts == 0);
    w.tick_count = t.due.unwrap();
    until(&mut w, |w| w.dropped_items.iter().any(|v| w.resources.get(v.kind).uri.contains(":captive:fish:")));
    assert!(w.furniture[0].fish_trap().unwrap().due.is_some_and(|n| n > w.tick_count));
}
