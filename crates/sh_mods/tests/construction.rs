pub mod common;

use common::core_assets;
use sh_assets::building_template::TowerLayout;
use sh_mods::ModRuntime;
use sh_sim::{ConstructionPhase, GameWorld, calendar::FIXED_TICK_DT};

//用游戏内的酒馆和十层炮楼核对从取料到竣工、撤架的完整工期。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn complete_buildings() -> Result<(), Box<dyn std::error::Error>> {
    let db = core_assets()?;
    for tower in [false, true] {
        let layout = tower.then(|| TowerLayout::load(&db)).transpose()?;
        let (mut world, id) = GameWorld::new_construction_test(db.resources.clone(), db.crops.clone(),
            &db.building_templates, layout, |_, _| {})?;
        world.time_scale = 1.0;
        let mut scripts = ModRuntime::load(&db);
        scripts.fire_world_init(&mut world);
        let mut held = vec![false; world.citizens.len()];
        let mut pickups = 0;
        let mut previous = None;
        for tick in 1..=100_000 {
            scripts.advance(&mut world, FIXED_TICK_DT, |_| {});
            world.events.clear();
            //只统计空手变为带货的施工人员，配件也算一次领货。
            for (c, had) in world.citizens.iter().zip(&mut held) {
                let has = c.carrying.is_some();
                if has && !*had && c.construction_site() == Some(id) { pickups += 1; }
                *had = has;
            }
            let site = world.building(id).unwrap();
            if previous != Some(site.phase) {
                println!("{} {tick} 步 {:?}，已砌 {} 格，安装 {} 件，领货 {pickups} 次，梯段 {}，站板 {}",
                    site.name, site.phase, site.placed_voxel_count(), site.fixtures.iter().filter(|f| f.placed).count(),
                    site.ladders.iter().filter(|l| l.built && !l.removed).count(),
                    site.scaffolds.iter().filter(|s| s.built && !s.removed).count());
                previous = Some(site.phase);
            }
            if site.phase == ConstructionPhase::Completed { break; }
        }
        let site = world.building(id).unwrap();
        assert_eq!(site.phase, ConstructionPhase::Completed, "{} 尚余 {} 格，{:?} {:?}",
            site.name, site.voxels.len() - site.placed_voxel_count(), site.missing_reason, site.closing_status());
        assert!(site.voxels.iter().all(|v| v.placed));
        assert!(site.fixtures.iter().all(|f| f.placed));
        assert!(site.ladders.iter().all(|l| !l.built || l.removed));
        assert!(site.scaffolds.iter().all(|s| !s.built || s.removed));
    }
    Ok(())
}
