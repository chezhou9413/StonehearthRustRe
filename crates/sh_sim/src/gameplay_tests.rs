use glam::{IVec2, IVec3, Vec3};
use sh_assets::{AssetDatabase, AssetPaths, loading::Progress, mod_manager::{CORE_ORDER, ModConfig}};
use crate::{CitizenTask, CritterKind, EmbarkConfig, GameWorld, JobId, VoxelMaterial};

pub(crate) mod campaigns;

//在平地上加载核心玩法，不读取玩家模组列表或存档。
fn settlement(count: usize) -> GameWorld {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let paths = AssetPaths::resolve(root, None).unwrap();
    let config = ModConfig { active_order: CORE_ORDER.map(str::to_owned).into(), ..Default::default() };
    let (db, locales) = AssetDatabase::load(&paths, "zh-CN", Some(&config), None, &mut Progress::new(&mut |_, _| {})).unwrap();
    locales.commit();
    let mut world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources, db.crops);
    world.is_camp_placed = true;
    for i in 0..count {
        world.spawn_single_citizen(0, format!("居民{i}"), "工人".into()).unwrap();
        let c = world.citizens.last_mut().unwrap();
        c.pos.x += i as f32;
        c.sleepiness = 0.0;
        c.social_satisfaction = 72.0;
        c.idle_timer = 0.0;
        c.traits.clear();
    }
    world
}

//台地上的成组出水石应形成落水，出水口饱和后不能继续垒高水面。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn waterfall_stones() {
    use crate::hydrology::{WATER_TICK, get_mass, step_water_hydrology};
    let mut world = settlement(0);
    let ground = world.terrain.surface_y(10, 10).unwrap() + 1;
    let outlet = ground + 3;
    for x in 10..17 {
        for z in 10..12 {
            for y in ground..outlet {
                world.set_terrain_voxel(IVec3::new(x, y, z), VoxelMaterial::Rock1);
            }
            world.dev_instant_place_furniture(0, "stonehearth:manipulation:wet_stone".into(),
                IVec3::new(x, outlet, z), 0.0, true);
        }
    }
    let mut downstream = false;
    for _ in 0..200 {
        step_water_hydrology(&mut world, WATER_TICK);
        downstream |= get_mass(&world, IVec3::new(12, ground, 9)) > 0;
        assert!(world.voxel_diffs.iter().all(|(p, (mat, _))| p.y <= outlet || !mat.is_water()));
    }
    assert!(downstream, "台地下方没有水流");
}

//多个职业应能在点火后各自落座，并在同一火塘旁完成交谈。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn evening_by_fire() {
    let mut world = settlement(4);
    let pit = world.camp_center.floor().as_ivec3() + IVec3::Z * 4;
    world.populate_camp_props(0, pit + IVec3::X * 7, pit, 0);
    world.set_time_of_day(22.5);
    let log = world.resources.find("stonehearth:resources:wood:oak_log").unwrap();
    world.spawn_resource_drops(IVec2::splat(10), log, 2);
    world.citizens[1].job = JobId::Carpenter;
    world.citizens[2].job = JobId::Weaver;
    world.citizens[3].job = JobId::Mason;
    let mut seated = false;
    let mut chatting = false;
    for _ in 0..1200 {
        world.step_one_tick();
        let seats: Vec<_> = world.citizens.iter().filter_map(|c| match c.task {
            CitizenTask::AdmireFire { seat, .. } if c.cell_pos() == seat && c.path.is_empty() => Some(seat),
            _ => None,
        }).collect();
        if !seated && seats.len() == 4 {
            assert_eq!(seats.iter().collect::<std::collections::HashSet<_>>().len(), 4);
            seated = true;
            world.citizens[1].social_satisfaction = 55.0;
            world.citizens[1].social_timer = 0.0;
        }
        if seated && world.citizens[1].conversation.is_some() {
            assert_eq!(seats.len(), 4);
            chatting = true;
        }
        if chatting && world.citizens[1].conversation.is_none() && world.citizens[1].social_satisfaction > 55.0 { return; }
    }
    panic!("围炉 {seated}，交谈 {chatting}，火塘 {:?}，任务 {:?}", world.props[1].fire,
        world.citizens.iter().map(|c| c.task).collect::<Vec<_>>());
}

//散货来自有高差的矿坑，接通梯子后应逐件入库并解除预约。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn ore_to_stockpile() {
    let mut world = settlement(3);
    let top = world.terrain.surface_y(5, 5).unwrap() + 1;
    let base = IVec3::new(5, top - 4, 5);
    let ore = world.resources.find("stonehearth:resources:iron:ore").unwrap();
    assert!(world.create_stockpile_rect(IVec2::splat(20), IVec2::splat(26)) >= 36);
    for x in 5..11 {
        for z in 5..11 {
            let p = IVec3::new(x, top, z);
            crate::scheduler::place_owned_resource(&mut world, ore, p, Default::default(), Some(0));
            for y in base.y..top { world.set_terrain_voxel(p.with_y(y), VoxelMaterial::Air); }
        }
    }
    for _ in 0..80 { world.step_one_tick(); }
    assert!(world.dropped_items.iter().all(|d| d.cell.y == base.y && d.reserved_by.is_none()));
    for y in base.y..top { world.terrain.add_built_ladder(base.with_y(y)); }
    for _ in 0..4000 {
        world.step_one_tick();
        if world.dropped_items.len() == 36 && world.dropped_items.iter().all(|d|
            d.stored_slot.is_some() && d.reserved_by.is_none() && d.kind == ore) {
            assert!(world.stockpile_slots.iter().all(|s| s.reserved_by.is_none()));
            return;
        }
    }
    panic!("矿石入库 {} 件，任务 {:?}", world.dropped_items.iter().filter(|d| d.stored_slot.is_some()).count(),
        world.citizens.iter().map(|c| c.task).collect::<Vec<_>>());
}

//移除兔子脚下的岩层，旁边仍有支撑的动物不应移动。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn rabbit_lands_on_mine_floor() {
    let mut world = settlement(1);
    let p = IVec3::new(10, world.terrain.surface_y(10, 10).unwrap() + 1, 10);
    let rabbit = world.spawn_critter(CritterKind::Rabbit, p);
    let neighbor = world.spawn_critter(CritterKind::Rabbit, p + IVec3::X);
    for depth in 1..=4 { world.set_terrain_voxel(p - IVec3::Y * depth, VoxelMaterial::Air); }
    world.step_one_tick();
    assert_eq!(world.wild_critters[rabbit].pos[1], (p.y - 4) as f32);
    assert_eq!(world.wild_critters[neighbor].pos[1], p.y as f32);
    //已有的悬空宠物没有新的开挖事件，饥饿时也要从坑底重新找路。
    let id = world.alloc_entity_id();
    world.adopt_pet(id, CritterKind::Rabbit, p, world.citizens[0].id);
    let pet = world.wild_critters.last().unwrap();
    let diet = pet.pet_profile(&world.resources).unwrap();
    let hours = (world.resources.animal_work.pet_energy_limit - diet.hungry) / diet.hourly_loss;
    world.step_pet_needs(hours);
    assert!(world.wild_critters.last().unwrap().pet_hungry(&world.resources));
    for _ in 0..21 { world.step_one_tick(); }
    let pet = world.wild_critters.iter().find(|w| w.id == id).unwrap();
    assert!(pet.pet_hungry(&world.resources));
    assert_eq!(pet.pos[1], (p.y - 4) as f32);
    assert_eq!(pet.pet_of, Some(world.citizens[0].id));
}

//木窗开口和左右的墙格共同支撑窗帘，空洞本身不能挂窗帘。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn curtains_on_window() {
    let mut world = settlement(1);
    let p = IVec3::new(10, world.terrain.surface_y(10, 10).unwrap() + 2, 10);
    let uri = "stonehearth:decoration:curtains";
    let curtains = world.resources.find(uri).unwrap();
    let normal = IVec3::NEG_Z;
    let dest = p + normal - IVec3::X;
    for x in [-2, 1] { world.terrain.add_built_solid(p + IVec3::X * x); }
    assert!(!world.installation_cell_allowed(curtains, dest, 0.0, None, Some(normal)));
    world.dev_instant_place_furniture(0, "stonehearth:portals:wooden_window_frame".into(), p, 0.0, false);
    let spec = world.resources.get(curtains).meta.furniture.as_ref().unwrap();
    let origin = p.as_vec3() + Vec3::new(0.5, 0.5, -4.0);
    let hit = world.terrain.raycast_window(origin, Vec3::Z, 8.0, |_| true).unwrap();
    assert_eq!(world.terrain.window_at(hit.cell).unwrap().align(hit.cell, hit.normal, spec) + hit.normal, dest);
    for (angle, dir) in [(0, normal), (180, -normal)] {
        let backing = world.terrain.window_at(p).unwrap().align(p, dir, spec);
        assert!(world.installation_cell_allowed(curtains, backing + dir, (angle as f32).to_radians(), None, Some(dir)));
    }
    assert_eq!(world.installation_problem(curtains, dest, 0.0, None, Some(normal), None), None,
        "背板范围 {:?}", spec.fixture_support(0, normal).collect::<Vec<_>>());
    world.spawn_resource_drops(IVec2::splat(14), curtains, 1);
    world.submit_placement(0, uri.into(), dest, 0.0, false, None).unwrap();
    for _ in 0..600 {
        world.step_one_tick();
        if world.furniture.iter().any(|f| f.built && f.cell == dest && f.uri == uri) { return; }
    }
    panic!("窗帘未装好，工人任务 {:?}", world.citizens[0].task);
}
