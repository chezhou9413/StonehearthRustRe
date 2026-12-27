pub mod common;

use glam::{IVec2, Vec3};
use sh_sim::{EmbarkConfig, FarmPlotState, GameWorld, JobId, PlayerCommand,
    farming::FertilizerChoice as Choice, storage::ItemQuality};

//推进至农夫实际完成目标动作，避免用硬编码动画时长判断成功。
fn until(w: &mut GameWorld, done: impl Fn(&GameWorld) -> bool) {
    for _ in 0..2200 {
        if done(w) { return; }
        w.step_one_tick();
    }
    assert!(done(w), "任务 {:?}，农田 {:?}", w.citizens[0].task, w.farm_plots);
}

//先播种再提供一袋肥料。检验所有权、等级、消耗、巨型概率和撤田后的余量。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_fertilizer() {
    let db = common::ace_assets().unwrap();
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(21, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    let lookup = |tail: &str| db.resources.find(&format!("stonehearth_ace:consumables:fertilizer{tail}")).unwrap();
    for (name, doses, giant) in [("", 10, 1.0), ("_upgrade", 12, 1.0), ("_upgrade_2", 16, 1.0),
        ("_megacrop", 20, 50.0), ("_hearth", 33, 30.0)] {
        let item = lookup(name);
        let rule = &db.crops.fertilizers[&item];
        assert_eq!((rule.doses, rule.giant), (doses, giant));
        let recipe = w.workshop_recipes(0, JobId::Shepherd)
            .chain(w.dev_locked_recipes().filter(|r| r.job == JobId::Shepherd))
            .find(|r| r.produces.iter().any(|&(id, _)| id == item)).expect("缺少牧羊人肥料配方");
        assert_eq!(recipe.manual_unlock, name == "_hearth");
    }
    let perks = &w.job_definition(0, JobId::Farmer).unwrap().benefits;
    assert!(!perks[2].fertilize && perks[3].fertilize);
    let y = w.terrain.surface_y(12, 12).unwrap() + 1;
    w.spawn_single_citizen(0, "农夫".into(), "工人".into()).unwrap();
    w.citizens[0].pos = Vec3::new(9.5, y as f32, 12.5);
    w.citizens[0].job = JobId::Farmer;
    w.citizens[0].job_level = 6;
    w.unlock_crop_for(0, "pumpkin");
    let zone_id = w.create_farm_layout(0, IVec2::splat(12), IVec2::new(12, 14), y, 0, false).unwrap();
    w.farm_zones[0].crop = w.crops.find("pumpkin");
    w.farm_zones[0].has_set_crop = true;
    let item = lookup("_hearth");
    let set = |choice| PlayerCommand::SetFarmFertilizer { zone_id, choice };
    w.apply_player_command(0, set(Choice::Only(item)));
    w.apply_player_command(1, set(Choice::Off));
    assert_eq!(w.farm_zones[0].fertilizer, Choice::Only(item));
    until(&mut w, |w| w.farm_plots.iter().all(|p| matches!(p.state, FarmPlotState::Growing { .. })));
    assert!(w.farm_plots.iter().all(|p| p.fertilizer.is_none()));
    for p in &mut w.farm_plots {
        p.giant_roll = Some(0.02);
        p.giant_scale = 1.0;
    }
    w.spawn_resource_drops(IVec2::new(10, 12), item, 1);
    until(&mut w, |w| w.farm_plots.iter().all(|p| p.fertilizer == Some(item)));
    assert!(!w.dropped_items.iter().any(|d| d.kind == item));
    assert!(w.farm_plots.iter().all(|p| p.quality > ItemQuality::Normal && p.giant_scale > 1.0));
    assert_eq!(w.citizens[0].fertilizer_bags[0].doses, 30);
    let saved = w.capture_domain_snapshot();
    w.apply_domain_snapshot(saved).unwrap();
    for _ in 0..90 { w.step_one_tick(); }
    w.remove_farm_zone(zone_id);
    assert_eq!(w.citizens[0].fertilizer_bags[0].doses, 30);

    //两株小麦装进同一篮，先采到的普通麦不能覆盖施肥后的高品质。
    let wheat = w.crops.find("wheat").unwrap();
    w.unlock_crop_for(0, "wheat");
    let zone = w.create_farm_layout(0, IVec2::splat(12), IVec2::new(12, 13), y, 0, false).unwrap();
    let field = w.farm_zones.iter_mut().find(|f| f.id == zone).unwrap();
    field.crop = Some(wheat);
    field.has_set_crop = true;
    let stage = w.crops.get(wheat).mature_stage();
    for (n, p) in w.farm_plots.iter_mut().enumerate() {
        p.state = FarmPlotState::Mature { crop: wheat, stage, rot_remaining: None };
        p.quality = if n == 0 { ItemQuality::Normal } else { ItemQuality::Excellent };
    }
    until(&mut w, |w| w.citizens[0].carrying_food.harvest_stacks >= 40
        && w.farm_plots.iter().all(|p| !matches!(p.state, FarmPlotState::Mature { .. })));
    assert_eq!(w.citizens[0].carrying_quality, ItemQuality::Excellent);
    assert!(w.citizens[0].carrying_food.harvest_stacks <= 80);
}
