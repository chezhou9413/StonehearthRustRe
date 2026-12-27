pub mod common;

use glam::{IVec2, IVec3};
use sh_sim::{EmbarkConfig, GameWorld, JobId, LivestockKind, PlayerCommand};

//模拟果园画框、暂停采收、快照恢复和撤田，边界留空的地块也须正确占用和释放。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_agriculture() {
    let db = common::ace_assets().unwrap();
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    fruit_tree(&db);
    let index = |key: &str| db.crops.layouts.iter().position(|s| s.key == key).unwrap();
    assert_eq!(index("farm"), 0);
    let orchard = index("orchard") as u8;
    let bush = &db.crops.layouts[index("bush_farm")];
    assert_eq!(bush.snap(6, 8, false), Some((3, 7)));
    assert_eq!(bush.snap(6, 8, true), Some((5, 7)));
    let trees = &db.crops.layouts[index("treefarm")];
    assert_eq!(trees.snap(31, 28, false), Some((31, 19)));
    assert_eq!(trees.snap(6, 31, true), None);
    let a = IVec2::splat(2);
    let b = IVec2::splat(8);
    let y = world.terrain.surface_y(2, 2).unwrap() + 1;
    let corner = IVec3::new(2, y, 2);
    let mut peer = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    let mut sent = world.capture_domain_snapshot();
    assert_eq!(world.farm_layout_endpoint(corner, IVec2::splat(11), orchard, false), Some(b));
    assert!(world.create_farm_layout(0, a, b + IVec2::X, y, orchard, false).is_none());
    let id = world.create_farm_layout(0, a, b, y, orchard, false).unwrap();
    assert_eq!(world.farm_plots.len(), 9);
    let planted: Vec<_> = world.farm_plots.iter().filter(|p| !p.is_furrow).map(|p| p.cell).collect();
    assert_eq!(planted, [IVec3::new(5, y, 5)]);
    let apple = db.crops.find("apple_tree").unwrap();
    assert!(world.farm_zones[0].allows(&world, apple));
    assert!(!world.farm_zones[0].allows(&world, db.crops.find("oak_tree").unwrap()));
    let rule = db.crops.get(apple).renewal.unwrap();
    assert_eq!(rule.spread, 18.0 / 96.0);
    assert_eq!(rule.duration.iter().flatten().count(), 2);
    world.apply_player_command(0, PlayerCommand::SetFarmHarvest { zone_id: id, enabled: false });
    peer.apply_domain_changes(sent.take_changes(&world).unwrap()).unwrap();
    assert_eq!(peer.farm_zone_at(corner), Some(id));
    assert_eq!(peer.farm_zones, world.farm_zones);
    assert_eq!(peer.farm_plots, world.farm_plots);
    let snap = world.capture_domain_snapshot();
    world.remove_farm_zone(id);
    assert_eq!(world.farm_zone_at(corner), None);
    world.apply_domain_snapshot(snap).unwrap();
    assert_eq!(world.farm_zone_at(corner), Some(id));
    assert!(world.farm_zones[0].harvest_disabled);
    world.remove_farm_zone(id);

    let flowers = index("decorative_flowers") as u8;
    let flower_id = world.create_farm_layout(0, a, a, y, flowers, false).unwrap();
    world.apply_player_command(0, PlayerCommand::SetFarmHarvest { zone_id: flower_id, enabled: true });
    assert!(world.farm_zones[0].harvest_disabled);
    world.remove_farm_zone(flower_id);

    world.create_pasture_rect(0, a, IVec2::splat(11)).unwrap();
    let rabbit = LivestockKind::Rabbit;
    assert!(!rabbit.can_introduce(&world, 0));
    world.spawn_single_citizen(0, "牧羊人".into(), "工人".into()).unwrap();
    let shepherd = world.citizens.last_mut().unwrap();
    shepherd.job = JobId::Shepherd;
    shepherd.job_level = 1;
    assert!(rabbit.can_introduce(&world, 0));
    assert!(!LivestockKind::Sheep.can_introduce(&world, 0));
    let pen = &mut world.pasture_zones[0];
    assert_eq!(pen.capacity_for(&db.resources, rabbit), Some(2));
    pen.max_xz = [51, 51];
    assert_eq!(pen.capacity_for(&db.resources, rabbit), Some(24));
    for (name, hours, jitter) in [("duck", 40.0, 24), ("oinker", 36.0, 72), ("moomoo", 22.0, 6), ("ostrich", 32.0, 12)] {
        let uri = format!("stonehearth_ace:{name}");
        let slot = db.resources.habitats.species.iter().position(|s| s == &uri).unwrap();
        let kind = LivestockKind::from_u8(slot as u8);
        let products = kind.pasture_definition(&db.resources).products.as_ref().unwrap();
        assert_eq!(products.renewal.hours, hours);
        assert_eq!(products.renewal.jitter_seconds, jitter * 3600);
        assert_eq!(products.collect_node, name == "oinker");
        assert!(products.renewal.product.extra.is_some());
        assert!(products.slaughter.extra.is_some());
        assert_eq!(kind.renewal_hours(&world), Some(products.interval_hours(world.season)));
        if name == "duck" {
            assert_eq!(products.interval_hours(sh_assets::palette::Season::Winter), [100.0, 160.0]);
        }
    }
    shepherd_care(&mut world, corner);
}

//在育苗盆产出的树苗落地后推进到结果期，采果和清除分别结算两种资源。
fn fruit_tree(db: &sh_assets::AssetDatabase) {
    use sh_sim::calendar::{SIM_SECONDS_PER_HOUR, FIXED_TICK_DT};
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    let cell = IVec3::new(13, w.terrain.surface_y(13, 13).unwrap() + 1, 13);
    w.submit_placement(0, "stonehearth_ace:trees:apple:sapling".into(), cell, 0.0, true, None).unwrap();
    let id = w.harvest_nodes.last().unwrap().id;
    let (_, hours) = w.next_plant_growth(w.harvest_node(id).unwrap()).unwrap();
    w.tick_count += ((hours + 1.0) * SIM_SECONDS_PER_HOUR / FIXED_TICK_DT) as u64;
    w.step_one_tick();
    let tree = w.harvest_node(id).unwrap();
    let def = tree.kind.landscape(&w.resources, w.biome).unwrap();
    let (fruit, wood, hits) = (def.harvest.unwrap(), def.timber.unwrap(), def.durability);
    assert!(hits > 1);
    w.spawn_single_citizen(0, "采集者".into(), "工人".into()).unwrap();
    w.citizens[0].pos = cell.as_vec3() + glam::Vec3::new(-3.5, 0.0, 0.5);
    assert!(w.request_harvest_node(0, id));
    for _ in 0..1500 {
        if w.harvest_node(id).unwrap().depleted { break; }
        w.step_one_tick();
    }
    let tree = w.harvest_node(id).unwrap();
    assert!(tree.depleted);
    assert_eq!(tree.durability, hits as f32);
    assert_eq!(w.dropped_items.iter().filter(|d| d.kind == fruit).count(), 1);
    //提前摘空小树不应中止生长，长成中树也不能立即刷出第二轮果实。
    let (_, hours) = w.next_plant_growth(tree).unwrap();
    w.citizens[0].pos = cell.as_vec3() + glam::Vec3::new(-4.5, 0.0, 0.5);
    w.tick_count += ((hours + 1.0) * SIM_SECONDS_PER_HOUR / FIXED_TICK_DT) as u64;
    w.step_one_tick();
    let tree = w.harvest_node(id).unwrap();
    let grown = tree.kind.landscape(&w.resources, w.biome).unwrap();
    assert_eq!(grown.uri, "stonehearth_ace:trees:apple:medium");
    assert!(tree.depleted && tree.regrow_timer > 0.0);
    let hits = grown.durability;
    w.apply_player_command(0, PlayerCommand::ClearHarvestNode { node_id: id });
    assert_eq!(w.harvest_node(id).unwrap().harvest_products(&w.resources, w.biome).next(), Some(wood));
    for _ in 0..2500 {
        if w.harvest_node(id).is_none() { break; }
        w.step_one_tick();
    }
    assert!(w.harvest_node(id).is_none());
    assert_eq!(w.dropped_items.iter().filter(|d| d.kind == wood).count(), hits);
}

//让牧羊人从城外带回一只兔子，在两次治疗之间恢复快照，再通过牧场指令屠宰。
fn shepherd_care(w: &mut GameWorld, corner: IVec3) {
    use sh_sim::{buffs::BuffKind, calendar::SIM_SECONDS_PER_HOUR};
    let benefits = &w.job_definition(0, JobId::Shepherd).unwrap().benefits;
    assert!(!benefits[5].improved_care && benefits[6].improved_care);
    let ordinary = w.resources.herding.shepherd(false);
    let improved = w.resources.herding.shepherd(true);
    assert_eq!((ordinary.care_hours, ordinary.stench_hours), (4.0, 8.0));
    assert_eq!((improved.care_hours, improved.stench_hours), (8.0, 4.0));
    for (rule, amount, immediate) in [(ordinary, 5, false), (improved, 8, true)] {
        let pulse = rule.healing.unwrap();
        assert_eq!((pulse.amount, pulse.immediate, pulse.on_end), (amount, immediate, true));
        assert!((pulse.pulse_hours * 60.0 - 20.0).abs() < 0.001);
        assert_eq!((rule.reproduction_multiplier, rule.renewal_multiplier, rule.stench_compassion), (0.5, 0.5, 0.1));
    }
    //平地地图边长为 32 格，营地靠角才能在距离 20 格外找到动物。
    w.is_camp_placed = true;
    w.camp_center = glam::Vec3::new(0.5, corner.y as f32, 0.5);
    w.players[0].is_camp_placed = true;
    w.players[0].camp_center = w.camp_center.to_array();
    w.pasture_zones[0].max_xz = [11, 11];
    let zone_id = w.pasture_zones[0].id;
    let order = |sub_opt, mask| PlayerCommand::SetZoneConfig {
        zone_id, zone_kind: 2, mask, sub_opt, crop_key: None, delete: false,
    };
    w.citizens[0].job_level = 6;
    w.citizens[0].spirit = 10;
    assert!(w.citizens[0].compassion(w) * w.resources.animal_care().care_chance >= 100.0);
    w.apply_player_command(0, order(LivestockKind::Rabbit.index() as u16, 0));
    w.pasture_zones[0].max_animals = 1;
    for _ in 0..1500 {
        w.step_one_tick();
        if !w.livestock.is_empty() { break; }
    }
    let animal = w.livestock.first_mut().expect("牧羊人未认领家兔");
    assert!(animal.improved_care && animal.care_hours > 7.9);
    let (id, max_hp) = (animal.id, animal.hp);
    animal.hp = 1;
    for _ in 0..100 { w.step_one_tick(); }
    assert_eq!(w.livestock[0].hp, 1);
    let saved = w.capture_domain_snapshot();
    w.apply_domain_snapshot(saved).unwrap();
    for _ in 0..120 { w.step_one_tick(); }
    assert_eq!(w.livestock[0].hp, max_hp.min(9));
    let compassion = w.citizens[0].compassion(w);
    w.apply_player_command(0, order(99, u128::from(id)));
    for _ in 0..1000 {
        w.step_one_tick();
        if w.livestock.is_empty() { break; }
    }
    assert!(w.livestock.is_empty());
    let buffs = &w.citizens[0].buffs;
    let stench = buffs.active.iter().find(|b| b.kind == BuffKind::MinorStench).unwrap();
    assert!(!buffs.has(BuffKind::Stenched));
    assert!((stench.remaining_secs / SIM_SECONDS_PER_HOUR - 4.0).abs() < 0.01);
    assert!((w.citizens[0].compassion(w) - compassion * 0.1).abs() < 0.001);
}
