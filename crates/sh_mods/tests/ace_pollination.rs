pub mod common;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::palette::Season;
use sh_sim::{EmbarkConfig, FarmPlotState, GameWorld, JobId, PlayerCommand};

//露天花田与蜂箱共用同一片临时地图，核对授粉、过冬暂停和次年收蜜。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_pollination() {
    let db = common::ace_assets().unwrap();
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(18, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.set_season(Season::Spring);
    let beet = w.crops.get(w.crops.find("beetroot").unwrap());
    assert_eq!(beet.mature_models.len(), 3);
    assert!(!beet.pollinatable);
    let pumpkin = w.crops.get(w.crops.find("pumpkin").unwrap()).giant.as_ref().unwrap();
    assert_eq!((pumpkin.level, pumpkin.chance), (6, 0.001));
    assert!(!pumpkin.harvest_basket);
    let garlic = w.crops.get(w.crops.find("garlic").unwrap()).giant.as_ref().unwrap();
    assert!(garlic.harvest_basket && garlic.count == 3);
    assert_eq!(w.resources.get(pumpkin.products[0].0).uri, "stonehearth_ace:decoration:megacrop:mega_pumpkin");
    let y = w.terrain.surface_y(12, 12).unwrap() + 1;
    let layout = w.crops.layouts.iter().position(|r| r.key == "decorative_flowers").unwrap();
    let crop = w.crops.find("rose").unwrap();
    w.create_farm_layout(0, IVec2::splat(5), IVec2::splat(7), y, layout as u8, false).unwrap();
    w.farm_zones[0].crop = Some(crop);
    let stage = w.crops.get(crop).mature_stage();
    for p in &mut w.farm_plots {
        if !p.is_furrow { p.state = FarmPlotState::Mature { crop, stage, rot_remaining: None }; }
    }
    let uri = "stonehearth_ace:herbalist:bee_skep";
    let honey = w.crops.pollinators[uri].product;
    assert!(w.crops.pollinators[uri].bonus.is_some());
    w.place_furniture_blueprint(0, uri.into(), IVec3::new(12, y, 12), 0.0, false);
    let index = w.furniture.len() - 1;
    w.furniture[index].built = true;
    let job = JobId::Herbalist;
    let slot = job.index();
    let recipe = w.workshop_recipes(0, job).find(|r| r.workshop_uri.as_deref() == Some(uri)
        && r.produces == [(honey, 1)]).unwrap();
    assert!(recipe.ingredients.is_empty());
    let recipe_id = recipe.id.clone();
    w.spawn_single_citizen(0, "养蜂人".into(), "工人".into()).unwrap();
    let worker = w.citizens.last_mut().unwrap();
    worker.pos = Vec3::new(9.5, y as f32, 12.5);
    worker.job = job;
    worker.job_level = 6;
    w.apply_player_command(0, PlayerCommand::EnqueueCraft { job_idx: slot, recipe_id, maintain: false, count: 1, front: false });
    for _ in 0..1200 {
        w.step_one_tick();
        if w.workshops[slot].orders[0].unattended_period().is_some() && w.furniture[index].pollination.is_some() { break; }
    }
    let (_, first_due) = w.workshops[slot].orders[0].unattended_period().unwrap();
    w.tick_count = w.furniture[index].pollination.unwrap().next - 1;
    for _ in 0..120 { w.step_one_tick(); }
    let n = w.farm_plots.iter().filter(|p| p.pollinated).count();
    assert!((1..=4).contains(&n));
    assert!(w.furniture[index].pollination.unwrap().score >= n as u16);
    w.set_season(Season::Winter);
    for _ in 0..120 { w.step_one_tick(); }
    assert!(w.workshops[slot].orders[0].seasonal_pause());
    w.tick_count = first_due;
    for _ in 0..120 { w.step_one_tick(); }
    assert_eq!(w.farm_plots.iter().filter(|p| p.pollinated).count(), n);
    assert_eq!(w.workshops[slot].orders[0].completed, 0);
    let snapshot = w.capture_domain_snapshot();
    w.apply_domain_snapshot(snapshot).unwrap();
    w.set_season(Season::Spring);
    for _ in 0..120 { w.step_one_tick(); }
    let (_, end) = w.workshops[slot].orders[0].unattended_period().unwrap();
    assert!(end > first_due);
    w.tick_count = end - 1;
    for _ in 0..1800 {
        w.step_one_tick();
        if w.workshops[slot].orders[0].completed == 1 { break; }
    }
    let products = &w.workshops[slot].orders[0].products;
    assert!((1..=3).contains(&products.len()));
    assert_eq!(products[0].resource_id(), honey);
    wild_flowers(&db, uri);
}

//单株野生花草接受授粉后四天内不能重复得分，读取快照也不重置冷却和品质。
fn wild_flowers(db: &sh_assets::AssetDatabase, hive: &str) {
    use sh_sim::storage::ItemQuality;
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(19, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.set_season(Season::Spring);
    let rule = std::sync::Arc::make_mut(&mut w.crops).pollinators.get_mut(hive).unwrap();
    assert_eq!(rule.plant_cooldown_hours, Some(96.0));
    rule.chances = [1.0; 4];
    let plant = db.vanilla.landmarks.flora.iter().map(|f| &f.node).find(|p| p.pollinatable
        && p.transplant.is_some() && p.harvest.is_some()).expect("缺少可授粉和移栽的植株");
    let y = w.terrain.surface_y(13, 13).unwrap() + 1;
    let cell = IVec3::new(13, y, 13);
    let uri = &w.resources.get(plant.transplant.unwrap()).uri;
    w.submit_placement(0, uri.clone(), cell, 0.0, true, None).unwrap();
    let node = w.harvest_nodes.last_mut().unwrap();
    node.planted_by = None;
    let id = node.id;
    w.place_furniture_blueprint(0, hive.into(), cell + IVec3::X * 4, 0.0, false);
    let idx = w.furniture.len() - 1;
    w.furniture[idx].built = true;
    for _ in 0..110 { w.step_one_tick(); }
    let visit = |world: &mut GameWorld| {
        world.tick_count = world.furniture[idx].pollination.unwrap().next - 1;
        for _ in 0..110 { world.step_one_tick(); }
    };
    visit(&mut w);
    let first = w.harvest_node(id).unwrap();
    assert_eq!(first.quality, ItemQuality::Fine);
    let ends = first.pollinated_until;
    assert!(ends > w.tick_count);
    assert_eq!(w.furniture[idx].pollination.unwrap().score, 2);
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    visit(&mut w);
    assert_eq!(w.harvest_node(id).unwrap().pollinated_until, ends);
    assert_eq!(w.furniture[idx].pollination.unwrap().available, Some(0));
    assert_eq!(w.furniture[idx].pollination.unwrap().score, 0);
    w.furniture[idx].pollination.as_mut().unwrap().next = ends;
    visit(&mut w);
    assert_eq!(w.harvest_node(id).unwrap().quality, ItemQuality::Excellent);
}
