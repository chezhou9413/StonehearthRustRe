pub mod common;

use glam::{IVec2, IVec3, Vec3};
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR}};

//临时平地上的一批陈年奶酪。只跳过无人操作的计时段，上料和收尾走实际派工。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_processing() {
    let db = common::ace_assets().unwrap();
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    let recipes = &db.resources.vanilla.as_ref().unwrap().recipes.recipes;
    for (key, min, max) in [("ace_black_tea", 5, 7), ("ace_coffee", 7, 9), ("ace_ale", 4, 6), ("ace_mead", 4, 5)] {
        let recipe = recipes.iter().find(|r| r.key == key).unwrap();
        assert_eq!(recipe.produces[0].1, min);
        assert_eq!(recipe.variable_yields, [(0, max)]);
    }
    let job = JobId::Shepherd;
    let slot = job.index();
    let cheese = db.resources.find("stonehearth_ace:food:dairy:cheese_aged").unwrap();
    let recipe = world.workshop_recipes(0, job).find(|r| r.produces == [(cheese, 4)]).unwrap();
    let recipe_id = recipe.id.clone();
    let station = recipe.workshop_uri.clone().unwrap();
    let y = world.terrain.surface_y(12, 12).unwrap() + 1;
    let bench = world.place_furniture_blueprint(0, station, IVec3::new(12, y, 12), 0.0, false);
    world.furniture.last_mut().unwrap().built = true;
    world.spawn_single_citizen(0, "牧羊人".into(), "工人".into()).unwrap();
    let worker = world.citizens.last_mut().unwrap();
    worker.pos = Vec3::new(9.5, y as f32, 12.5);
    worker.job = job;
    worker.job_level = 6;
    world.spawn_resource_drops(IVec2::splat(9), db.resources.find("stonehearth_ace:food:dairy:curdling_mixture").unwrap(), 1);
    world.apply_player_command(0, PlayerCommand::EnqueueCraft { job_idx: slot, recipe_id, maintain: false, count: 1, front: false });
    for _ in 0..1200 {
        world.step_one_tick();
        if world.workshops[slot].orders[0].unattended_stage().is_some() { break; }
    }
    let ticks = (SIM_SECONDS_PER_HOUR / FIXED_TICK_DT).round() as u64;
    let pause = || PlayerCommand::CraftQueueOp { job_idx: slot, op: 0, order_id: 0 };
    world.apply_player_command(0, pause());
    for (stage, min, max) in [(1, 22, 28), (2, 48, 54), (3, 120, 128)] {
        let batch = &world.workshops[slot].orders[0];
        assert_eq!(batch.bench_id, Some(bench));
        assert!(batch.assigned_to.is_none());
        assert_eq!(batch.unattended_stage(), Some(stage));
        let (start, end) = batch.unattended_period().unwrap();
        assert!((min * ticks..=max * ticks).contains(&(end - start)));
        let snapshot = world.capture_domain_snapshot();
        world.apply_domain_snapshot(snapshot).unwrap();
        assert_eq!(world.workshops[slot].orders[0].unattended_period(), Some((start, end)));
        world.tick_count = end - 1;
        for _ in 0..64 {
            world.step_one_tick();
            if world.workshops[slot].orders[0].unattended_stage() != Some(stage) { break; }
        }
    }
    let mature = &world.workshops[slot].orders[0];
    assert!(mature.unattended_period().is_none());
    assert!(!mature.has_expired_items(world.tick_count));
    world.apply_player_command(0, pause());
    for _ in 0..1800 {
        world.step_one_tick();
        if world.workshops[slot].orders.first().is_some_and(|o| o.completed == 1) { break; }
    }
    let finished = &world.workshops[slot].orders[0];
    assert_eq!(finished.completed, 1);
    assert_eq!(finished.products.len(), 4);
    assert!(finished.supplies.is_empty());
}
