pub mod common;

use glam::{IVec2, IVec3, Vec3};
use sh_sim::{EmbarkConfig, GameWorld, JobId, PlayerCommand, activities::Order, storage::ItemQuality};

//保留工人行走、预约、工坊加工与搬运的实际步骤。
fn until(w: &mut GameWorld, done: impl Fn(&GameWorld) -> bool) {
    for _ in 0..4800 {
        if done(w) { return; }
        w.step_one_tick();
    }
    assert!(done(w), "工人 {:?}，地面 {} 件，设施 {:?}，工单 {:?}",
        w.citizens[0].task, w.dropped_items.len(),
        w.furniture.iter().map(|f| (&f.uri, f.built, &f.activity, f.reserved_by)).collect::<Vec<_>>(),
        w.workshops[JobId::Carpenter.index()].orders);
}

//混合木材合堆、搬运、安装、分批返还与双端核对。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_piles() {
    let db = common::ace_assets().unwrap();
    let defs = &db.resources.activities.piles;
    assert_eq!(defs.len(), 24);
    for (name, rate, count) in [("tin_ingot", 1, 24), ("hunk_of_hard_coal", 2, 18), ("thatch", 3, 15)] {
        let pile = defs[&format!("stonehearth_ace:containers:{name}_pile")];
        assert_eq!((pile.rate, pile.unit.unwrap().1), (rate, count));
    }
    let fresh = || GameWorld::menu_world(&EmbarkConfig::new(21, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    let mut w = fresh();
    w.is_camp_placed = true;
    let y = w.terrain.surface_y(12, 12).unwrap() + 1;
    let uri = "stonehearth:containers:log_pile";
    let pile = w.resources.find(uri).unwrap();
    let job = JobId::Carpenter;
    let recipe = w.workshop_recipes(0, job).find(|r| r.produces == [(pile, 1)]).unwrap();
    let recipe_id = recipe.id.clone();
    let station = recipe.workshop_uri.clone().unwrap();
    assert_eq!(recipe.ingredients[0].amount, 18);
    let logs = recipe.ingredients[0].choices();
    let (a, b) = (logs[0], logs[1]);
    w.dev_instant_place_furniture(0, station, IVec3::new(12, y, 12), 0.0, false);
    w.spawn_single_citizen(0, "堆料".into(), "工人".into()).unwrap();
    let c = &mut w.citizens[0];
    c.pos = Vec3::new(9.5, y as f32, 12.5);
    c.job = job;
    c.job_level = 6;
    w.spawn_resource_drops(IVec2::new(7, 13), a, 9);
    w.spawn_resource_drops(IVec2::new(7, 8), b, 9);
    for drop in &mut w.dropped_items {
        if drop.kind == b { drop.quality = ItemQuality::Fine; }
    }
    assert!(w.create_stockpile_rect(IVec2::new(4, 4), IVec2::new(5, 5)) > 0);
    w.apply_player_command(0, PlayerCommand::EnqueueCraft { job_idx: job.index(), recipe_id, maintain: false, count: 1, front: false });
    until(&mut w, |w| w.dropped_items.iter().any(|d| d.kind == pile && d.reserved_by.is_none()));
    w.citizens[0].job = JobId::Worker;
    let target = IVec3::new(15, y, 7);
    let id = w.submit_placement(0, uri.to_owned(), target, 0.0, false, None).unwrap().furniture_id.unwrap();
    until(&mut w, |w| w.furniture.iter().any(|f| f.id == id && f.built));
    let find = |w: &GameWorld| w.furniture.iter().position(|f| f.id == id).unwrap();
    let f = &w.furniture[find(&w)];
    assert_eq!(f.quality, ItemQuality::Fine);
    let original = w.pile_contents(f).unwrap().to_vec();
    assert_eq!(original.len(), 18);
    assert_eq!(original.iter().filter(|v| v.resource_id() == b && v.quality == ItemQuality::Fine).count(), 9);
    let mut peer = fresh();
    let mut baseline = w.capture_domain_snapshot();
    peer.apply_domain_snapshot(baseline.clone()).unwrap();
    let order = |order| PlayerCommand::Activity { furniture_id: id, order };
    w.apply_player_command(1, order(Order::Unpack { all: false }));
    assert!(!w.furniture[find(&w)].opening_pile());
    w.apply_player_command(0, order(Order::Unpack { all: false }));
    until(&mut w, |w| !w.furniture[find(w)].opening_pile());
    peer.apply_domain_changes(baseline.take_changes(&w).unwrap()).unwrap();
    for world in [&w, &peer] {
        let f = &world.furniture[find(world)];
        assert_eq!(world.pile_contents(f).unwrap(), &original[..15]);
        assert_eq!(f.quality, original[..15].iter().map(|item| item.quality).max().unwrap());
    }
    let corner = IVec2::new(target.x, target.z);
    assert_eq!(w.mark_harvest_rect(0, corner, corner, target.y), 1);
    until(&mut w, |w| w.furniture[find(w)].reserved_by.is_some());
    w.apply_player_command(0, order(Order::CancelUnpack));
    let f = &w.furniture[find(&w)];
    assert!(f.reserved_by.is_none() && !f.opening_pile());
    assert_eq!(w.pile_contents(f).unwrap().len(), 15);
    w.apply_player_command(0, order(Order::Unpack { all: true }));
    until(&mut w, |w| w.furniture.iter().all(|f| f.id != id));
    assert_eq!(w.dropped_items.iter().filter(|d| d.kind == a && d.quality == ItemQuality::Normal).count(), 9);
    assert_eq!(w.dropped_items.iter().filter(|d| d.kind == b && d.quality == ItemQuality::Fine).count(), 9);
    assert!(w.dropped_items.iter().all(|d| d.kind != pile));
    peer.apply_domain_changes(baseline.take_changes(&w).unwrap()).unwrap();
    assert!(peer.furniture.iter().all(|f| f.id != id));
}
