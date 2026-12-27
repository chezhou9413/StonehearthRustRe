use glam::{IVec3, Vec3};
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, SimEvent};

//实际派工直到该轮动作完成，超时报告现场预约和工人状态。
fn finish(w: &mut GameWorld, id: u32) {
    for _ in 0..3200 {
        if w.alteration_order(0, id).is_none() { return; }
        w.step_one_tick();
    }
    panic!("现场作业未完成，目标 {id}，当前任务 {:?}", w.citizens[0].task);
}

//检查实物消耗、已安装物品的自动派工和联机城镇边界。
pub(super) fn run(db: &sh_assets::AssetDatabase) {
    let a = &db.resources.encounters.alterations;
    assert_eq!(a.options.iter().filter(|c| c.auto).count(), 8);
    assert_eq!(a.options.iter().filter(|c| !c.drops.is_empty()).count(), 8);
    assert_eq!(a.options.iter().filter(|c| !c.inputs.is_empty()).count(), 12);
    assert_eq!(a.options.iter().filter(|c| c.sculpture.is_some()).count(), 3);
    assert!(a.options.iter().any(|c| c.stop.as_deref() == Some("stonehearth_ace:trees:almond:medium")));
    for s in a.options.iter().filter_map(|c| c.sculpture.as_ref()) { db.load_qb(&s.model).unwrap(); }
    for path in &a.effects {
        let doc = db.registry.load_merged_json(&db.vfs, path).unwrap();
        assert!(doc["tracks"].is_object(), "{path}");
    }
    let parties = &db.vanilla.celebrations.festivals;
    assert_eq!(parties["stonehearth_ace:story_completed_celebration"].guests.len(), 11);
    assert_eq!(parties["stonehearth_ace:firstbloom_celebration"].guests.len(), 4);
    assert_eq!(parties["stonehearth_ace:frostfeast_celebration"].guests.len(), 3);
    let fresh = |key: &str, job| {
        let mut w = GameWorld::menu_world(&EmbarkConfig::new(89, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
        w.is_camp_placed = true;
        let y = w.terrain.surface_y(12, 12).unwrap() + 1;
        w.spawn_single_citizen(0, "行家".into(), "工人".into()).unwrap();
        w.citizens[0].pos = Vec3::new(9.5, y as f32, 12.5);
        w.citizens[0].job = job;
        w.citizens[0].job_level = 1;
        let id = w.dev_instant_place_furniture(0, key.into(), IVec3::new(12, y, 12), 0.0, false);
        (w, id, a.fixtures[key][0])
    };
    let cmd = |id, order| PlayerCommand::Alter { id, order };
    let (mut w, id, n) = fresh("stonehearth_ace:gizmos:fireworks:blue", JobId::Worker);
    assert_eq!(w.alteration_order(0, id), Some(n));
    w.apply_player_command(1, cmd(id, None));
    assert_eq!(w.alteration_order(0, id), Some(n));
    w.apply_player_command(0, cmd(id, None));
    assert!(w.alteration_order(0, id).is_none());
    w.apply_player_command(0, cmd(id, Some(n)));
    assert_eq!(w.alteration_order(0, id), Some(n));
    finish(&mut w, id);
    assert!(w.furniture.is_empty());
    assert!(w.events.iter().any(|e| matches!(e, SimEvent::AlterEffect { effect, .. } if Some(*effect) == a.options[n as usize].effect_index)));

    let (mut w, id, n) = fresh("stonehearth_ace:decoration:dynasty_gong", JobId::Worker);
    w.apply_player_command(0, cmd(id, Some(n)));
    finish(&mut w, id);
    assert_eq!(w.active_instrument(0), Some(n));
    assert_eq!(w.furniture.len(), 1);
    w.remove_furniture(id);
    assert!(w.active_instrument(0).is_none());

    let (mut w, id, n) = fresh("stonehearth_ace:decoration:frostfeast:present:small", JobId::Worker);
    w.apply_player_command(0, cmd(id, Some(n)));
    finish(&mut w, id);
    assert_eq!(w.dropped_items.len(), 2);
    assert!(w.furniture.is_empty());

    let (mut w, id, n) = fresh("stonehearth_ace:furniture:counter:shop:wood:mid", JobId::Worker);
    w.mod_supplies(0, a.options[n as usize].inputs[0], 1);
    w.apply_player_command(0, cmd(id, Some(n)));
    finish(&mut w, id);
    assert_eq!(w.furniture[0].uri, *a.options[n as usize].target.as_ref().unwrap());
    assert!(w.dropped_items.is_empty());

    let (mut w, id, n) = fresh("stonehearth_ace:boulder:block_marble:small", JobId::Mason);
    w.apply_player_command(0, cmd(id, Some(n)));
    for _ in 0..1600 {
        w.step_one_tick();
        if w.furniture[0].sculpture.is_some() { break; }
    }
    assert_eq!(w.furniture[0].sculpture, Some(n));
    w.apply_domain_snapshot(w.capture_domain_snapshot()).unwrap();
    assert_eq!(w.alteration_order(0, id), Some(n));
    finish(&mut w, id);
    assert!(a.options[n as usize].sculpture.as_ref().unwrap().products.iter().any(|(uri, _)| w.furniture[0].uri == *uri));
}
