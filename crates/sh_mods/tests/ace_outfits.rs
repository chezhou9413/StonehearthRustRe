pub mod common;

use sh_sim::{AnimState, CitizenTask, EmbarkConfig, GameWorld, GearSlot, JobId, PlayerCommand, Season, VoxelMaterial, WeatherKind};
use sh_sim::mod_combat::Unit;

//同一名弓箭手跨季节检查披风资格、暴雪伤害、部分防护和快照恢复。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_outfits() {
    let db = common::ace_assets().unwrap();
    drinks(&db);
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    world.is_camp_placed = true;
    world.spawn_single_citizen(0, "试衣".to_owned(), "工人".to_owned()).unwrap();
    let i = world.citizens.len() - 1;
    world.citizens[i].job = JobId::Archer;
    seasons(&world);
    let id = world.citizens[i].id;
    let crossbow = db.resources.find("stonehearth_ace:weapons:crossbow").unwrap();
    let role = |role| PlayerCommand::SetEquipmentRole { citizen_id: id, role };
    let score = world.gear_score(&world.citizens[i], crossbow).unwrap();
    assert_eq!(world.gear_quality_value(sh_sim::storage::ItemQuality::Normal), 0.1);
    assert_eq!(world.gear_quality_value(sh_sim::storage::ItemQuality::Masterwork), 0.4);
    world.set_equipment_role(1, id, 1);
    assert_eq!(world.citizens[i].gear.preference, 0);
    world.apply_player_command(0, role(1));
    assert_eq!(world.gear_score(&world.citizens[i], crossbow), Some(score * 10.0));
    world.apply_player_command(0, role(255));
    assert_eq!(world.citizens[i].gear.preference, 1);
    let cape = db.resources.find("stonehearth_ace:combat:outfit:freezing").unwrap();
    let eq = db.resources.get(cape).meta.equipment.as_ref().unwrap();
    assert_eq!(GearSlot::from_vanilla_slot(&eq.slot), GearSlot::Cape);
    assert_eq!(eq.bonuses.cold_resist, 3);
    world.set_season(Season::Summer);
    assert!(!world.can_upgrade_gear(&world.citizens[i], cape));
    world.set_season(Season::Winter);
    assert!(world.can_upgrade_gear(&world.citizens[i], cape));
    let rules = world.weather_definition(WeatherKind::Blizzard).exposure.as_ref().unwrap();
    assert_eq!(rules.town.as_ref().unwrap().modifiers.rank, -2);
    let frost = rules.outdoors.as_ref().unwrap();
    let wound = frost.wound.unwrap();
    assert_eq!((wound.chance, wound.rank, wound.stacks, wound.hp_penalty), (0.004, 2, 12, 0.04));
    let mut injured = serde_json::to_value(&world.citizens[i]).unwrap();
    let mut healthy: sh_sim::Citizen = serde_json::from_value(injured.clone()).unwrap();
    injured["buffs"]["cold_wound"] = serde_json::json!([wound, 2]);
    let mut injured: sh_sim::Citizen = serde_json::from_value(injured).unwrap();
    healthy.reset_vitals(&world);
    injured.reset_vitals(&world);
    assert!((injured.max_hp / healthy.max_hp - 0.92).abs() < 0.0001);
    let salve = |key| db.resources.get(db.resources.find(key).unwrap()).meta.consumable_heal.as_ref().unwrap().cures[sh_assets::vanilla::medicine::COLD];
    assert!(injured.can_cure_cold_wound(salve("stonehearth_ace:consumables:rough_salve")));
    assert!(!injured.can_cure_cold_wound(salve("stonehearth_ace:consumables:simple_ointment")));
    let ice = rules.livestock.unwrap();
    assert!(ice.percentage && ice.immediate);
    assert_eq!((ice.damage, ice.minimum), (0.05, 0.2));
    let partial = frost.damage(2).unwrap();
    assert!(partial.amount < frost.damage(0).unwrap().amount);
    assert!((partial.minimum - 0.7).abs() < 0.001);
    let warm = frost.adjusted_damage(0, true).unwrap();
    assert!(warm.amount < frost.damage(0).unwrap().amount);
    let water = rules.in_water.as_ref().unwrap();
    assert_eq!(water.modifiers.rank, -4);
    assert_eq!(water.damage(0).unwrap().minutes, 15.0);
    let hp = world.citizens[i].hp;
    world.set_weather(WeatherKind::Blizzard);
    world.step_one_tick();
    assert_eq!(world.citizens[i].exposure_rank(), -3);
    assert!(world.citizens[i].hp < hp);
    //居民的装备和天气状态保存在存档的 citizens 段，独立于家具等领域快照。
    let citizens = serde_json::to_vec(&world.citizens).unwrap();
    world.citizens[i].gear.bonuses = eq.bonuses;
    world.citizens[i].gear.preference = 0;
    world.step_one_tick();
    assert_eq!(world.citizens[i].exposure_rank(), 0);
    world.citizens = serde_json::from_slice(&citizens).unwrap();
    assert_eq!(world.citizens[i].gear.preference, 1);
    assert_eq!(world.citizens[i].exposure_rank(), -3);
    world.set_weather(WeatherKind::Sandy);
    world.step_one_tick();
    assert_eq!(world.citizens[i].exposure_rank(), 1);

    //真正的热汤和冰淇淋分别对应暖胃与清凉，两者在有效期内互相排斥。
    let food = |uri| db.resources.find(uri).unwrap();
    let slot = |name: &str| db.resources.abilities.status_ids[&format!("stonehearth_ace:{name}")];
    let warm = slot("warm_belly");
    let cool = slot("refreshed_belly");
    let broth = food("stonehearth_ace:food:broth");
    let ice = food("stonehearth_ace:food:dairy:ice_cream");
    let eat = |w: &mut GameWorld, item| {
        let serving = db.resources.get(item).meta.food.as_ref().unwrap();
        let c = &mut w.citizens[i];
        c.path.clear();
        c.set_anim(AnimState::EatGround, true);
        c.task = CitizenTask::Eat {
            food: Some(item), remaining: 0.001, food_quality: serving.quality_tier,
            item_quality: sh_sim::storage::ItemQuality::Normal, satisfaction: serving.satisfaction,
            chair_satisfaction: serving.chair_satisfaction, chair_id: None, seat_approach: None,
        };
        w.step_one_tick();
    };
    eat(&mut world, broth);
    assert_eq!(world.climate_protection(&world.citizens[i]), (2, 0));
    eat(&mut world, ice);
    assert_eq!(world.mod_state.battle.status(Unit::citizen(id), slot("sweet_energy"), world.tick_count).0, 1);
    assert_eq!(world.climate_protection(&world.citizens[i]), (2, 0));
    world.set_mod_status(0, id, Unit::citizen(id), warm, true);
    eat(&mut world, ice);
    assert_eq!(world.climate_protection(&world.citizens[i]), (0, 2));
    assert!(world.heatstroke_protected(&world.citizens[i]));
    world.set_mod_status(0, id, Unit::citizen(id), cool, true);
    let storm = world.weather_definition(WeatherKind::Sandstorm).exposure.as_ref().unwrap();
    let herd = storm.livestock.unwrap();
    assert_eq!((herd.speed, herd.renewal, herd.reproduction, herd.damage), (0.8, 3.0, 5.0, 2.0));
    assert!(!herd.immediate);
    assert_eq!(storm.livestock_night.unwrap().damage, 0.0);
    let heat = storm.outdoors.as_ref().unwrap();
    let risk = heat.evolution.as_ref().unwrap();
    assert_eq!((heat.max_stacks, heat.remove_on_expire, risk.chance), (10, 6, 0.004));
    assert!(heat.modifiers.stacked(10).drink_loss > heat.modifiers.stacked(4).drink_loss);
    assert_eq!(risk.effect.modifiers.collapse_loss, 8.0);
    assert_eq!(risk.effect.duration, 240.0);
    assert_eq!(risk.effect.damage(0).unwrap().amount, 0.1);
    let cover = |uri| db.resources.get(food(uri)).meta.furniture.as_ref().unwrap().sleeping_cover;
    assert_eq!(cover("stonehearth:furniture:stone_bed"), 1);
    assert_eq!(cover("stonehearth:furniture:comfy_bed"), 2);
    assert_eq!(cover("stonehearth_ace:furniture:sleeping_bag"), 3);

    //水面与脚下一格同时为水才属于深水。重新上岸后立即解除浸水状态。
    let cell = world.citizens[i].cell_pos();
    let below = cell - glam::IVec3::Y;
    let floor = world.terrain.get(below.x, below.y, below.z);
    world.set_terrain_voxel(below, VoxelMaterial::WaterDeep);
    world.set_terrain_voxel(cell, VoxelMaterial::WaterDeep);
    world.set_weather(WeatherKind::Snow);
    world.step_one_tick();
    assert_eq!(world.citizens[i].exposure_rank(), -4);
    world.set_terrain_voxel(below, floor);
    world.set_terrain_voxel(cell, VoxelMaterial::Air);
    world.step_one_tick();
    assert_eq!(world.citizens[i].exposure_rank(), 0);

    //从睡袋上读档后仍有保暖，起身后即使预约尚未清掉也不能继续生效。
    let bed = world.place_furniture_blueprint(0, "stonehearth_ace:furniture:sleeping_bag".to_owned(), cell, 0.0, false);
    let fixture = world.furniture.last_mut().unwrap();
    fixture.built = true;
    fixture.occupant_citizen = Some(id);
    world.citizens[i].task = CitizenTask::Sleep {
        in_bed: true, bed_id: Some(bed), approach: Some(cell),
        remaining: 30.0, total_duration: 30.0, for_injury: false,
    };
    let snapshot = world.capture_domain_snapshot();
    let citizens = serde_json::to_vec(&world.citizens).unwrap();
    world.apply_domain_snapshot(snapshot).unwrap();
    world.citizens = serde_json::from_slice(&citizens).unwrap();
    assert_eq!(world.climate_protection(&world.citizens[i]).0, 3);
    if let CitizenTask::Sleep { approach, .. } = &mut world.citizens[i].task { *approach = None; }
    assert_eq!(world.climate_protection(&world.citizens[i]).0, 0);
    outdoor_weather(&db);
}

//不同天气共享基础渲染编号，但预报仍保留实际温度和户外伤害。
fn seasons(world: &GameWorld) {
    use sh_assets::vanilla::weather::exposure::Kind;
    let ec = &world.resources.vanilla.as_ref().unwrap().ecology;
    let biome = ec.biome(world.biome);
    let find = |uri: &str| biome.weather.iter().find(|def| def.uri == uri).unwrap().exposure.as_ref().unwrap();
    let scorching = find("stonehearth_ace:weather:sunny:sweltering");
    assert_eq!(scorching.minutes, 25.0);
    assert_eq!(scorching.at(14.0, false).unwrap().outdoors.as_ref().unwrap().modifiers.rank, 2);
    let night = scorching.at(23.0, true).unwrap();
    assert!(night.outdoors.is_none());
    assert_eq!(night.town.as_ref().unwrap().modifiers.rank, 1);
    assert_eq!(night.livestock.unwrap().rank, 1);
    let snow = find("stonehearth_ace:weather:whiteout");
    let blind = snow.at(12.0, false).unwrap().secondary.iter().find(|e| e.modifiers.kind == Kind::Whiteout).unwrap();
    let storm = blind.whiteout.unwrap();
    assert_eq!((storm.panic_minutes, storm.minutes, storm.immunity), (20.0, 25.0, 3));
    assert_eq!(storm.wound.chance, 0.003);
    let full = blind.modifiers.stacked(blind.max_stacks);
    assert_eq!((full.min_speed, full.range, full.calorie_burn), (8.0, -15.0, 3.0));
    assert_eq!(snow.at(9.0, false).unwrap().outdoors.as_ref().unwrap().modifiers.rank, -2);
    assert_eq!(snow.at(12.0, false).unwrap().outdoors.as_ref().unwrap().modifiers.rank, -3);
    let hail = find("stonehearth_ace:weather:hailstorm");
    let injury = hail.secondary.iter().find(|s| s.modifiers.kind == Kind::Hail).unwrap();
    assert_eq!(injury.damage(0).unwrap().amount, 0.01);
    assert_eq!(injury.damage(1).unwrap().amount, 0.005);
    assert!(hail.secondary.iter().any(|s| s.modifiers.kind == Kind::Soaked));
    let spring = biome.season_config(Season::Spring);
    assert_eq!(spring.forecast.choose_variant(0, 0).0, WeatherKind::Snow);
    assert_ne!(spring.forecast.choose_variant(0, spring.duration_days - 1).0, WeatherKind::Snow);
    let summer = biome.season_config(Season::Summer);
    assert!((0..100).any(|roll| {
        let (kind, variant) = summer.forecast.choose_variant(roll * (u32::MAX / 100), summer.duration_days / 2);
        kind == WeatherKind::Sunny && biome.weather[variant as usize].uri == "stonehearth_ace:weather:sunny:sweltering"
    }));
}

//固定升级抽签的结果，分别覆盖半退、醉酒、自然宿醉与主动醒酒。
fn drinks(db: &sh_assets::AssetDatabase) {
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(18, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    let id = w.spawn_single_citizen(0, "酒馆".to_owned(), "工人".to_owned()).unwrap();
    let unit = Unit::citizen(id);
    let slot = |name: &str| db.resources.abilities.status_ids[&format!("stonehearth_ace:{name}")];
    let light = slot("light_headed");
    let drunk = slot("quite_woozy");
    let after = slot("morning_after");
    let coffee = slot("coffee_energy");
    let effect = |w: &GameWorld, n| w.mod_state.battle.status(unit, n, w.tick_count);
    let count = |w: &GameWorld, key: &str| w.title_record(sh_assets::components::Kind::Citizen, id)
        .and_then(|r| r.counts.get(key)).copied().unwrap_or(0);
    let next = db.resources.abilities.statuses[light].evolve.as_ref().unwrap();
    assert_eq!((next.slot, next.chance), (drunk, 0.5));
    assert_eq!(db.resources.abilities.statuses[coffee].on_expire.as_ref().unwrap().chance, 0.3);
    std::sync::Arc::make_mut(&mut w.resources).abilities.statuses[light].evolve.as_mut().unwrap().chance = 1.0;
    for _ in 0..4 { w.set_mod_status(0, id, unit, light, false); }
    w.tick_count += effect(&w, light).1 - 1;
    w.step_one_tick();
    assert_eq!(effect(&w, light), (1, 6 * 648));
    for _ in 0..5 { w.set_mod_status(0, id, unit, light, false); }
    assert_eq!(effect(&w, light).0, 0);
    assert_eq!(effect(&w, drunk), (1, 6 * 648));
    let effects = w.mod_state.resident_effects(&w.resources, &w.citizens[0]);
    assert_eq!((effects.rates.willpower, effects.rates.social_loss), (0.5, 20.0));
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    for _ in 0..648 { w.step_one_tick(); }
    assert_eq!(count(&w, "buffs_duration/drunk"), 60);
    w.tick_count += effect(&w, drunk).1 - 1;
    w.step_one_tick();
    assert_eq!(effect(&w, after), (1, 12 * 648));
    assert_eq!(count(&w, "buffs_gained/morning_after"), 1);
    w.set_mod_status(0, id, unit, coffee, false);
    w.set_mod_status(0, id, unit, light, false);
    assert_eq!((effect(&w, after).0, effect(&w, light).0), (0, 0));
    assert_eq!(count(&w, "buffs_gained/coffee_energy"), 1);
    let traits = &db.vanilla.traits_thoughts;
    for name in ["braggart", "modest", "coffee_love", "dairy_intolerance"] {
        assert!(traits.get_trait(&format!("stonehearth_ace:traits:{name}")).is_some());
    }
    assert!(db.resources.abilities.tastes.iter().any(|p|
        p.trait_uri == "stonehearth_ace:traits:dairy_intolerance" && p.preference < 0));
    let cheese = slot("cheese_flavors");
    let serenity = slot("serenity");
    w.set_mod_status(0, id, unit, cheese, false);
    let effects = w.mod_state.resident_effects(&w.resources, &w.citizens[0]);
    assert_eq!((effects.collapse_loss, effects.rates.healing), (-2.0, 1.5));
    w.set_mod_status(0, id, unit, serenity, false);
    assert_eq!(effect(&w, slot("elevated_character")), (1, 12 * 648));
    assert_eq!((effect(&w, cheese).0, effect(&w, serenity).0), (0, 0));
    w.set_mod_status(0, id, unit, slot("toxin_resist"), false);
    assert!(!w.inflict_condition(id, "stonehearth_ace:buffs:toxin:sleeping"));
    assert!(w.inflict_condition(id, "stonehearth_ace:buffs:toxin:paralysis"));
}

//同一片空地上的兽人受严寒影响，矿石魔像免疫，屋顶下的成员不触发新状态。
fn outdoor_weather(db: &sh_assets::AssetDatabase) {
    use sh_assets::vanilla::{orc_war::Role, raids::PartyRole, weather::exposure::Kind};
    use glam::IVec3;
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(20, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    let orc = "orcs/footman";
    let golem = "stonehearth_ace:monsters:forest:little_iron_golem";
    //用同一个现场遭遇入口生成已加载的兽人步兵模板，避开战役生成营地的随机地形要求。
    let spawns = &mut std::sync::Arc::make_mut(&mut w.resources).creatures.spawns;
    let mut footman = spawns[golem].clone();
    footman.role = PartyRole::Orc(Role::Footman);
    spawns.insert(orc.to_owned(), footman);
    let y = w.terrain.surface_y(10, 10).unwrap() + 1;
    let cell = IVec3::new(10, y, 10);
    let shelter = cell + IVec3::X * 4;
    w.set_terrain_voxel(shelter + IVec3::Y * 3, VoxelMaterial::Rock1);
    assert!(w.terrain.is_sheltered(shelter.x, shelter.y, shelter.z));
    w.spawn_encounter(0, cell, orc, None);
    w.spawn_encounter(0, shelter, orc, None);
    w.spawn_encounter(0, cell + IVec3::Z * 5, golem, None);
    let power = w.hostile_power(&w.hostiles[0]);
    w.set_weather(WeatherKind::Sunny);
    w.set_weather(WeatherKind::Blizzard);
    w.step_one_tick();
    assert_eq!(w.hostiles[0].climate_modifiers().unwrap().speed, 0.6);
    assert_eq!(w.hostile_power(&w.hostiles[0]), power * 0.8);
    assert!(w.hostiles[1].climate_modifiers().is_none());
    assert!(w.hostiles[2].climate_modifiers().is_none());
    w.set_weather(WeatherKind::Sandy);
    w.step_one_tick();
    assert_eq!(w.hostiles[0].climate_modifiers().unwrap().speed, 0.8);
    assert_eq!(w.hostile_power(&w.hostiles[0]), power);
    w.set_weather(WeatherKind::Rain);
    w.step_one_tick();
    assert_eq!(w.hostiles[0].climate_modifiers().unwrap().kind, Kind::Soaked);
    let rules = w.weather_definition(WeatherKind::SnowSunny).exposure.as_ref().unwrap();
    assert_eq!(rules.npc.as_ref().unwrap().modifiers.rank, -1);
    assert_eq!(rules.npc_night.as_ref().unwrap().modifiers.rank, -2);
    assert!(rules.npc_populations.contains("human_npcs"));
}
