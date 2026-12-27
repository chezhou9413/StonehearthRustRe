use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, vanilla::landmarks::ScenarioKind};
use sh_sim::{CritterKind, EmbarkConfig, GameWorld, PlayerCommand, VoxelMaterial, activities::Order, hydrology};
use sh_sim::calendar::{FIXED_TICK_DT, SIM_SECONDS_PER_HOUR};

const HOUR_TICKS: u64 = (SIM_SECONDS_PER_HOUR / FIXED_TICK_DT + 0.5) as u64;

//临时小池中放生一尾鱼，核对孵化、干涸、复水与窒息。修改时钟只跳过漫长的孵化等待。
pub(super) fn verify(db: &AssetDatabase) -> Result<(), Box<dyn std::error::Error>> {
    let data = &db.resources.activities.aquatic;
    let landmarks = &db.vanilla.landmarks;
    assert_eq!((data.len(), landmarks.aquatic_roe.len()), (8, 8));
    assert_eq!(landmarks.foraging_spots.len(), 13);
    for &id in &landmarks.foraging_spots {
        let flora = &landmarks.flora[id as usize];
        assert!(flora.node.loot.is_some());
        assert_eq!(db.resources.titles.harvest[&flora.node.uri], "resource_harvest/foraging_spots");
    }
    assert!(landmarks.flora.iter().any(|row| row.node.uri == "stonehearth:rabbit:statue"));
    for uri in ["poyo:wild:nest", "duck:wild:nest", "big_bird:nest"] {
        let uri = format!("stonehearth_ace:{uri}");
        assert!(landmarks.entries.iter().any(|e| matches!(&e.kind,
            ScenarioKind::Nest { animals, .. } if animals.contains(&uri))));
        assert_eq!(db.resources.titles.harvest[&uri], "resource_harvest/nests");
    }
    for (i, fish) in data.iter().enumerate() {
        db.load_rig(&fish.rig)?;
        for clip in &fish.motions { db.load_animation("fish", clip)?; }
        for stage in &fish.stages { db.load_qb(&stage.model)?; }
        assert_eq!(landmarks.flora[landmarks.aquatic_roe[i] as usize].node.uri, fish.roe);
        assert!(landmarks.entries.iter().any(|e| matches!(&e.kind,
            ScenarioKind::Nest { animals, .. } if animals.contains(&fish.roe))));
    }
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(59, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.players[0].is_camp_placed = true;
    w.players[0].online = true;
    w.paused = false;
    let p = IVec3::new(10, 5, 10);
    let fill = |w: &mut GameWorld, wet| {
        for q in [p, p + IVec3::Y] {
            let (mat, mass) = if wet { (VoxelMaterial::WaterDeep, 16) } else { (VoxelMaterial::Air, 0) };
            hydrology::apply_voxel_level(w, q, mat, mass);
        }
    };
    fill(&mut w, true);
    let id = w.dev_instant_place_furniture(0, data[0].captive.clone(), p + IVec3::Y * 2, 0.0, false);
    let release = || PlayerCommand::Activity { furniture_id: id, order: Order::ReleaseAquatic };
    w.apply_player_command(1, release());
    assert!(w.wild_critters.is_empty());
    w.apply_player_command(0, release());
    assert!(!w.furniture.iter().any(|f| f.id == id));
    //临时水池旁的动物提供野性值，重复框选不生成额外的任务。
    let mut meadow = GameWorld::menu_world(&EmbarkConfig::new(59, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    meadow.set_season(sh_sim::Season::Spring);
    let sage = db.resources.find("stonehearth_ace:resources:herb:sage").unwrap();
    assert!(meadow.can_forage(sage));
    meadow.set_season(sh_sim::Season::Winter);
    assert!(!meadow.can_forage(sage));
    meadow.set_season(sh_sim::Season::Spring);
    let (a, b) = (IVec2::splat(2), IVec2::splat(29));
    assert_eq!(meadow.forage_rect(0, a, b, 7), 0);
    let mut animal = w.wild_critters[0].clone();
    animal.kind = CritterKind::Rabbit;
    animal.pos = [11.5, 7.0, 12.5];
    meadow.wild_critters.push(animal);
    assert_eq!(meadow.forage_rect(0, a, b, 7), 1);
    assert_eq!(meadow.forage_rect(0, a, b, 7), 0);
    let spot = meadow.marked_harvest_nodes().next().unwrap().id;
    assert!(!meadow.cancel_harvest_node(1, spot));
    assert!(meadow.cancel_harvest_node(0, spot));
    assert!(meadow.harvest_node(spot).is_none());
    let hive = db.resources.activities.gathering.as_ref().unwrap().hive.as_ref().unwrap();
    let live = &landmarks.flora[landmarks.gathering[&hive.live] as usize];
    let dead = &landmarks.flora[landmarks.gathering[&hive.dead] as usize];
    assert_eq!(live.node.harvest, dead.node.harvest);
    assert!(live.node.loot.is_some() && dead.node.loot.is_some());
    let health = db.resources.sleep_rules().health.special.as_ref().unwrap();
    let swarm = health.condition(&hive.swarm).unwrap();
    assert_eq!(health.conditions[swarm].on_expire, health.condition(&hive.cooldown));
    assert_eq!(health.conditions[swarm].gained_stat.as_deref(), Some("buffs_gained/bee_swarmed"));
    assert_eq!(health.conditions[health.condition(&hive.attack).unwrap()].evolve, Some((swarm, 0.3)));
    let actions = health.conditions[swarm].compelled_panic.unwrap();
    assert_eq!((actions.cower, actions.wander, actions.loops, actions.radius), (1, 5, 20, [1, 8]));
    swarm_actions(db, &hive.swarm, &hive.cooldown);
    let adult = &mut w.wild_critters[0];
    assert!(matches!(adult.kind, CritterKind::Aquatic { owner: Some(0), fry: false, .. }));
    adult.wool_left = 0.0;
    w.step_one_tick();
    let eggs = w.harvest_nodes.iter().find(|node| node.cell == p).unwrap().id;
    assert!(w.request_harvest_node(0, eggs));
    assert!(w.cancel_harvest_node(0, eggs));
    w.tick_count += u64::from(data[0].incubation) * HOUR_TICKS;
    for _ in 0..24 { w.step_one_tick(); }
    assert!(w.harvest_node(eggs).is_none());
    assert!(matches!(w.wild_critters[1].kind, CritterKind::Aquatic { fry: true, .. }));
    w.wild_critters[1].growth_left = 0.0;
    w.step_one_tick();
    assert!(matches!(w.wild_critters[1].kind, CritterKind::Aquatic { fry: false, .. }));
    fill(&mut w, false);
    for _ in 0..125 { w.step_one_tick(); }
    assert_eq!(w.wild_critters[0].aquatic_health(&db.resources), Some((8, 10)));
    fill(&mut w, true);
    for _ in 0..130 { w.step_one_tick(); }
    assert!(matches!(w.wild_critters[0].kind, CritterKind::Aquatic { dry: 0, .. }));
    assert_eq!(w.wild_critters[0].aquatic_health(&db.resources), Some((8, 10)));
    fill(&mut w, false);
    for _ in 0..465 { w.step_one_tick(); }
    assert!(w.wild_critters.iter().all(|w| !matches!(w.kind, CritterKind::Aquatic { .. })));
    assert!(w.dropped_items.iter().any(|item| Some(item.kind) == data[0].product));
    Ok(())
}

//封闭房间只能蜷缩，梯上只能慌走，状态结束后不应遗留强制任务。
fn swarm_actions(db: &AssetDatabase, swarm: &str, cooldown: &str) {
    use sh_sim::{AnimState, CitizenTask};
    for ladder in [false, true] {
        let mut w = GameWorld::menu_world(&EmbarkConfig::new(37, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
        w.is_camp_placed = true;
        w.players[0].is_camp_placed = true;
        w.players[0].online = true;
        w.paused = false;
        let id = w.spawn_single_citizen(0, "采蜜人".into(), "工人".into()).unwrap();
        let p = w.citizens[0].cell_pos();
        if ladder {
            w.terrain.add_built_ladder(p);
        } else {
            for offset in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] {
                for y in 0..=1 {
                    w.terrain.set_voxel(p + offset + IVec3::Y * y, VoxelMaterial::Dirt);
                }
            }
        }
        assert!(w.inflict_condition(id, swarm));
        w.step_one_tick();
        let c = &w.citizens[0];
        assert!(matches!(c.task, CitizenTask::Panic { threat: 0, cower } if cower != ladder));
        if ladder {
            let goal = c.path.back().copied().unwrap_or_else(|| c.cell_pos());
            assert!((1..=64).contains(&(goal - p).length_squared()));
        } else {
            assert_eq!(c.anim_state, AnimState::Cower);
            assert!(c.path.is_empty());
        }
        w.tick_count += HOUR_TICKS;
        w.step_one_tick();
        let c = &w.citizens[0];
        assert!(!matches!(c.task, CitizenTask::Panic { .. }));
        assert!(c.conditions(&db.resources).any(|(d, _, _)| d.uri == cooldown));
    }
}
