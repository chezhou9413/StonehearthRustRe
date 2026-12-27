pub mod common;

use glam::{IVec2, IVec3, Vec3};
use sh_assets::palette::Season;
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, planters::{Planter, PlanterOrder as Order}};

//跳过两次生长结算之间的空闲时间，操作和采收仍由模拟端实际派工。
fn until(w: &mut GameWorld, steps: usize, done: impl Fn(&GameWorld) -> bool) {
    for _ in 0..steps {
        if done(w) { return; }
        w.step_one_tick();
    }
    assert!(done(w), "任务 {:?}，容器 {:?}", w.citizens[0].task, w.furniture[0].planter);
}

//对应编号的栽培状态随家具记录，容器搬动后不能依赖旧下标。
fn state(w: &GameWorld, id: u32) -> &Planter {
    w.furniture.iter().find(|f| f.id == id).unwrap().planter.as_deref().unwrap()
}

//只有房主接受的栽培指令才会进入居民派工。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_planters() {
    let db = common::ace_assets().unwrap();
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(18, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.set_season(Season::Spring);
    let defs = db.crops.planters.as_ref().unwrap();
    assert_eq!((defs.pots.len(), defs.crops.len()), (20, 66));
    //栽培盆交付的幼苗必须会生长，整株取出的植株也要能重新落地。
    let land = &db.vanilla.landmarks;
    for crop in &defs.crops {
        if crop.category == "sapling" {
            let stage = &land.flora[land.saplings[&crop.item] as usize];
            assert!(stage.growth.is_some(), "{}", crop.key);
        }
        if let Some(id) = crop.plant {
            assert!(land.saplings.contains_key(&id), "{}", db.resources.get(id).uri);
        }
    }
    let herbs = w.job_definition(0, JobId::Herbalist).unwrap();
    assert_eq!(herbs.benefits[3].healing_multiplier, Some(1.5));
    assert_eq!(herbs.benefits[5].healing_multiplier, Some(2.0));
    assert_eq!(herbs.benefits[6].planter_tend, 2.0);
    let farm = w.job_definition(0, JobId::Farmer).unwrap();
    assert!(!farm.benefits[2].fertilize && farm.benefits[3].fertilize);
    assert_eq!(farm.benefits[4].harvest_extra, 0.5);
    assert_eq!(w.crops.get(w.crops.find("wheat").unwrap()).stacks_per_harvest, 20);
    let y = w.terrain.surface_y(12, 12).unwrap() + 1;
    w.spawn_single_citizen(0, "园艺师".into(), "工人".into()).unwrap();
    let worker = w.citizens.last_mut().unwrap();
    worker.pos = Vec3::new(9.5, y as f32, 12.5);
    worker.job = JobId::Herbalist;
    worker.job_level = 6;
    let who = worker.id;
    let uri = "stonehearth_ace:planters:small";
    w.place_furniture_blueprint(0, uri.into(), IVec3::new(12, y, 12), 0.0, false);
    let pot = w.furniture.last_mut().unwrap();
    pot.built = true;
    let id = pot.id;
    let n = defs.crops.iter().position(|c| c.key == "brightbell").unwrap();
    let oak = defs.crops.iter().position(|c| c.key == "oak_sapling").unwrap();
    assert!(!w.configure_planter(1, id, Order::Select(Some(n))));
    assert!(!w.configure_planter(0, id, Order::Select(Some(oak))));
    assert!(!w.configure_planter(0, id, Order::Collect));
    assert!(w.furniture.last().unwrap().planter.is_none());
    assert!(w.configure_planter(0, id, Order::Select(Some(n))));
    assert!(w.configure_planter(0, id, Order::Harvest(false)));
    assert!(w.configure_planter(0, id, Order::Tend(false)));
    until(&mut w, 1400, |w| state(w, id).plant.is_some());
    assert_eq!(state(&w, id).plant.as_ref().unwrap().stage, 0);
    let hive = "stonehearth_ace:herbalist:bee_skep";
    w.place_furniture_blueprint(0, hive.into(), IVec3::new(15, y, 12), 0.0, false);
    let bee = w.furniture.len() - 1;
    w.furniture[bee].built = true;
    for _ in 0..110 { w.step_one_tick(); }
    w.tick_count = state(&w, id).plant.as_ref().unwrap().ready;
    until(&mut w, 111, |w| state(w, id).plant.as_ref().unwrap().pollinated_until > w.tick_count);
    let flower = state(&w, id).plant.as_ref().unwrap();
    assert_eq!(flower.quality, 0.5);
    assert!(w.furniture[bee].pollination.unwrap().score > 0);
    let saved = state(&w, id).clone();
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    assert_eq!(*state(&w, id), saved);
    w.set_season(Season::Winter);
    assert!(w.configure_planter(0, id, Order::Tend(true)));
    w.tick_count = saved.plant.unwrap().ready;
    until(&mut w, 1200, |w| state(w, id).plant.as_ref().unwrap().quality > 1.0);
    let mut runtime = sh_mods::ModRuntime::load(&db);
    runtime.advance(&mut w, 0.05, |_| {});
    let entity = sh_sim::mod_components::key(sh_assets::components::Kind::Citizen, who);
    let skills = w.mod_state.components.read(entity, "stonehearth_ace:training").unwrap();
    let field = &defs.crops[n].quality_scale.as_ref().unwrap().field;
    assert!(skills.numbers[field] > 0);
    assert_eq!(skills.numbers.get("herbalist_tending_sapling").copied().unwrap_or(0), 0);
    let aura = defs.aura.as_ref().unwrap();
    assert_eq!((aura.radius, aura.duration, aura.interval, aura.hours), (6.0, 12 * 648, 324, 3.0));
    let planter = w.furniture.iter().find(|f| f.id == id).unwrap().pos;
    for _ in 0..440 {
        w.citizens[0].pos = planter + Vec3::X * 2.0;
        w.step_one_tick();
        if w.citizens[0].thoughts.iter().any(|t| t.key == aura.thought) { break; }
    }
    let thought = w.citizens[0].thoughts.iter().find(|t| t.key == aura.thought).unwrap();
    assert_eq!(thought.mood_delta, 5);
    for _ in 0..4 {
        if !state(&w, id).stored.is_empty() { break; }
        w.tick_count = state(&w, id).plant.as_ref().unwrap().next.unwrap().max(w.tick_count);
        for _ in 0..110 { w.step_one_tick(); }
    }
    assert_eq!(state(&w, id).stored.len(), 1);
    assert!(w.configure_planter(0, id, Order::Collect));
    assert!(!w.configure_planter(0, id, Order::Collect));
    assert!(w.configure_planter(0, id, Order::Harvest(true)));
    until(&mut w, 1600, |w| state(w, id).plant.as_ref().unwrap().stage == defs.crops[n].regrow);
    assert!(w.configure_planter(0, id, Order::Select(None)));
    until(&mut w, 1600, |w| state(w, id).plant.is_none());
    let tree = "stonehearth_ace:planters:pot:sapling";
    w.place_furniture_blueprint(0, tree.into(), IVec3::new(18, y, 12), 0.0, false);
    let vessel = w.furniture.last_mut().unwrap();
    vessel.built = true;
    let tree_id = vessel.id;
    assert!(w.configure_planter(0, tree_id, Order::Select(Some(oak))));
    let seed = defs.crops[oak].seed.unwrap();
    w.spawn_resource_drops(IVec2::new(10, 10), seed, 1);
    until(&mut w, 2200, |w| state(w, tree_id).plant.is_some());
    assert!(!w.dropped_items.iter().any(|item| item.kind == seed));
    w.citizens[0].job = JobId::Trapper;
    let disable = || PlayerCommand::AllowTaming { citizen_id: who, enabled: false };
    w.apply_player_command(1, disable());
    assert!(!w.citizens[0].avoid_taming);
    w.apply_player_command(0, disable());
    assert!(w.citizens[0].avoid_taming);
}
