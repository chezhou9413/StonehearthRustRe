use glam::IVec3;
use sh_assets::AssetDatabase;
use sh_sim::{EmbarkConfig, GameWorld, PlayerCommand, VoxelMaterial, activities::Order, hydrology};

//每段只能绘制约定的矩阵。桥梁、绳梯和齿轮箱都经联机指令改变长度。
pub(super) fn verify(db: &AssetDatabase) -> Result<(), Box<dyn std::error::Error>> {
    let rules = &db.resources.fixtures.rules;
    assert_eq!(rules.values().filter(|r| r.extension.is_some()).count(), 30);
    assert_eq!(rules.values().filter(|r| r.floating_mm.is_some()).count(), 7);
    for key in rules.values().filter_map(|r| r.extension.as_ref()).flat_map(|r| &r.axes)
        .flat_map(|a| &a.model).collect::<std::collections::BTreeSet<_>>() {
        let (file, matrix) = key.rsplit_once('#').unwrap();
        assert!(db.load_qb(file)?.matrices.iter().any(|m| m.name.eq_ignore_ascii_case(matrix)), "{key}");
    }
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(23, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.players[0].is_camp_placed = true;
    w.players[0].online = true;
    let bridge = w.dev_instant_place_furniture(0, "stonehearth_ace:construction:plank_bridge".into(),
        IVec3::new(10, 10, 18), 0.0, false);
    let rope = w.dev_instant_place_furniture(0, "stonehearth_ace:construction:ladder_rope".into(),
        IVec3::new(16, 11, 18), 0.0, false);
    let gearbox = w.dev_instant_place_furniture(0, "stonehearth_ace:gizmos:axles:gear_box".into(),
        IVec3::new(22, 8, 18), 0.0, false);
    let send = |w: &mut GameWorld, owner, furniture_id, axis, length|
        w.apply_player_command(owner, PlayerCommand::ExtendFixture { furniture_id, axis, length });
    send(&mut w, 1, bridge, 0, 3);
    send(&mut w, 0, bridge, 0, 13);
    assert!(!w.terrain.is_solid_support(10, 10, 15));
    send(&mut w, 0, bridge, 0, 3);
    send(&mut w, 0, rope, 0, 4);
    send(&mut w, 0, gearbox, 0, 3);
    send(&mut w, 0, gearbox, 1, 2);
    let snap = w.capture_domain_snapshot();
    w.apply_domain_snapshot(snap)?;
    assert!((9..=11).all(|x| w.terrain.is_walkable(x, 11, 15)));
    assert!((7..=11).all(|y| w.terrain.is_ladder(16, y, 18)));
    assert_eq!(w.extension_poses(w.furniture.iter().find(|f| f.id == gearbox).unwrap()).count(), 7);
    send(&mut w, 0, bridge, 0, 1);
    assert!(!w.terrain.is_solid_support(10, 10, 15) && w.terrain.is_solid_support(10, 10, 17));
    w.remove_furniture(rope);
    assert!((7..=11).all(|y| !w.terrain.is_ladder(16, y, 18)));
    let pool = IVec3::new(5, 7, 5);
    hydrology::apply_voxel_level(&mut w, pool, VoxelMaterial::WaterShallow, 8);
    w.dev_instant_place_furniture(0, "stonehearth_ace:plants:water_lily:white".into(), pool, 0.0, false);
    let height = |w: &GameWorld| w.floating_height(w.furniture.last().unwrap()).unwrap();
    let low = height(&w);
    hydrology::apply_voxel_level(&mut w, pool, VoxelMaterial::WaterDeep, 16);
    assert!((height(&w) - low - 0.5).abs() < 0.001);
    for material in ["wooden", "stone", "clay"] {
        let key = format!("stonehearth_ace:portals:{material}_animal_door");
        let rows = &db.resources.activities.refits[&key];
        assert_eq!(rows.iter().filter_map(|o| o.door).collect::<Vec<_>>(), [true, false]);
        assert!(rows.iter().all(|o| o.jobs == ["stonehearth:jobs:shepherd"]));
        let id = w.dev_instant_place_furniture(0, key, IVec3::new(10, 7, 25), 0.0, false);
        let order = |n| PlayerCommand::Activity { furniture_id: id, order: Order::Refit(Some(n)) };
        w.apply_player_command(0, order(1));
        assert_eq!(w.furniture.last().unwrap().refit(), None);
        w.apply_player_command(0, order(0));
        assert_eq!(w.furniture.last().unwrap().refit(), Some(0));
        w.remove_furniture(id);
    }
    Ok(())
}
