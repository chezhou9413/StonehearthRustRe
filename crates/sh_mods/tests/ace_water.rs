pub mod common;

use glam::IVec3;
use sh_sim::{EmbarkConfig, GameWorld, VoxelMaterial, hydrology};

//封住末端后只能增加泵内储水，拆除阻挡再统一排出。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_water() {
    let db = common::ace_assets().unwrap();
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(18, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    let ns = "stonehearth_ace";
    let cell = IVec3::new(10, 7, 10);
    let id = w.dev_instant_place_furniture(0, format!("{ns}:gizmos:water_pump"), cell, 0.0, false);
    let source = cell + IVec3::new(0, -1, -1);
    let outlet = cell + IVec3::X * 4;
    assert!(!w.can_set_water_pipe(1, ns, id, 4, 3));
    assert!(!w.can_set_water_pipe(0, "sh_core", id, 4, 3));
    assert!(!w.can_set_water_pipe(0, ns, id, 4, 7));
    assert!(w.can_set_water_pipe(0, ns, id, 4, 6));
    w.set_water_pipe(0, ns, id, 4, 3);
    let pump = |w: &GameWorld| w.furniture.iter().find(|f| f.id == id).unwrap().water_device;
    let model = w.furniture.iter().find(|f| f.id == id).unwrap().pipe_model(&db.resources).unwrap();
    assert!(model.ends_with("pipe_xz.qb"));
    db.load_qb(model).unwrap();
    w.set_terrain_voxel(source, VoxelMaterial::WaterDeep);
    w.set_terrain_voxel(outlet, VoxelMaterial::Rock1);
    assert!(!w.can_set_water_pipe(0, ns, id, 4, 4));
    w.set_water_device(0, ns, id, 1);
    for _ in 0..2 { w.step_one_tick(); }
    assert_eq!(pump(&w).stored, 2);
    assert_eq!(hydrology::get_mass(&w, source), 14);
    w.set_water_device(0, ns, id, 0);
    w.step_one_tick();
    assert_eq!(pump(&w).stored, 2);
    w.set_terrain_voxel(outlet, VoxelMaterial::Air);
    w.set_water_device(0, ns, id, 1);
    w.step_one_tick();
    assert_eq!((pump(&w).stored, pump(&w).moved), (0, 4));
    let gate = w.dev_instant_place_furniture(0, format!("{ns}:gizmos:greater_water_gate"),
        cell + IVec3::new(0, 0, 8), 0.0, false);
    let corners = [IVec3::new(8, 3, 17), IVec3::new(11, 6, 17)];
    for p in corners { w.set_terrain_voxel(p, VoxelMaterial::WaterDeep); }
    w.set_water_device(0, ns, gate, 1);
    for _ in 0..2 { w.step_one_tick(); }
    for p in corners {
        assert_eq!(hydrology::get_mass(&w, p), 0);
        assert_eq!(hydrology::stored_mass(&w, p), 16);
    }
    w.set_water_device(0, ns, gate, 0);
    for _ in 0..2 { w.step_one_tick(); }
    for p in corners { assert_eq!(hydrology::get_mass(&w, p), 16); }
}
