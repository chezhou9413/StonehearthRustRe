pub mod common;

use common::core_assets;
use glam::{IVec2, IVec3, Vec3};
use sh_assets::profile;
use sh_mods::ModRuntime;
use sh_sim::{CitizenTask, EmbarkConfig, GameWorld, VoxelMaterial, calendar::FIXED_TICK_DT};

//两名饥饿居民困在坑底。只改变梯段，核对两人能在原来的寻路冷却到期前重新取餐。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn meals_after_ladder() -> Result<(), Box<dyn std::error::Error>> {
    let db = core_assets()?;
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    let mut scripts = ModRuntime::load(&db);
    scripts.fire_world_init(&mut world);
    let top = world.terrain.surface_y(5, 5).unwrap() + 1;
    let base = IVec3::new(5, top - 4, 5);
    for dx in 0..2 {
        for y in base.y..top {
            world.set_terrain_voxel(IVec3::new(5 + dx, y, 5), VoxelMaterial::Air);
        }
        world.spawn_single_citizen(0, format!("居民{dx}"), "工人".to_owned()).unwrap();
        let c = world.citizens.last_mut().unwrap();
        c.pos = base.as_vec3() + Vec3::new(dx as f32 + 0.5, 0.0, 0.5);
        c.food_energy = 0.0;
        c.sleepiness = 0.0;
    }
    let food = db.resources.find("stonehearth:rabbit_jerky").unwrap();
    world.spawn_resource_drops(IVec2::splat(20), food, 400);
    assert_eq!(world.dropped_items.len(), 400);
    assert!(world.dropped_items.iter().all(|d| d.cell.y == top && d.food.portions > 0));
    profile::enable(true);
    for _ in 0..60 { scripts.advance(&mut world, FIXED_TICK_DT, |_| {}); }
    profile::enable(false);
    let batch = profile::collect();
    let meals = batch.functions["sh_sim::survival_tasks::meal::try_begin_eat"];
    let searches = batch.functions.get("sh_sim::build_scheduler::retreat::site_path").map_or(0, |s| s.calls);
    println!("受困 60 步，检查取餐 {} 次，计算路径 {searches} 次，找饭累计 {} 微秒", meals.calls, meals.total_ns / 1000);
    assert!(meals.calls >= 4);
    assert_eq!(searches, 0);
    assert!(world.citizens.iter().all(|c| c.pos.y < top as f32 && c.food_energy == 0.0));
    for y in base.y..top { world.terrain.add_built_ladder(base.with_y(y)); }
    for _ in 0..20 { scripts.advance(&mut world, FIXED_TICK_DT, |_| {}); }
    assert!(world.citizens.iter().all(|c| matches!(c.task, CitizenTask::SeekFood { .. })));
    for tick in 21..=600 {
        scripts.advance(&mut world, FIXED_TICK_DT, |_| {});
        if world.citizens.iter().all(|c| c.pos.y >= top as f32 && c.food_energy > 0.0) {
            println!("接梯后 {tick} 步，两人均已爬出并进食");
            return Ok(());
        }
    }
    panic!("接梯后未能完成取餐");
}
