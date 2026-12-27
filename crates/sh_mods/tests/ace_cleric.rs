pub mod common;

use sh_sim::{EmbarkConfig, GameWorld, JobId, WeatherKind, buffs::BuffKind, calendar::SIM_SECONDS_PER_HOUR};

//同一名牧师转换装备角色后，治疗继续生效，虚弱只施加给近处敌军。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_cleric() {
    let db = common::ace_assets().unwrap();
    let mut runtime = sh_mods::ModRuntime::load(&db);
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.players[0].is_camp_placed = true;
    w.players[0].online = true;
    w.paused = false;
    w.set_weather(WeatherKind::Sunny);
    let id = w.spawn_single_citizen(0, "牧师".into(), "工人".into()).unwrap();
    w.spawn_single_citizen(0, "同伴".into(), "工人".into()).unwrap();
    let cell = glam::IVec3::new(10, w.terrain.surface_y(10, 10).unwrap() + 1, 10);
    w.citizens[0].pos = cell.as_vec3();
    w.citizens[1].pos = cell.as_vec3() + glam::Vec3::Z;
    w.citizens[0].job = JobId::Cleric;
    w.citizens[0].job_level = 2;
    let roles = &w.job_definition(0, JobId::Cleric).unwrap().equipment_roles;
    assert_eq!(roles[0].key, "healing_cleric");
    assert_eq!(roles[1].key, "support_cleric");
    let minor = roles[1].auras[0].1;
    let major = roles[1].auras[1].1;
    assert_eq!((minor.radius_sq, minor.amount, major.amount), (225.0, 0.96, 0.93));
    assert!((minor.period * 60.0 - 20.0).abs() < 0.001);
    assert!((major.duration * 60.0 - 22.0).abs() < 0.001);
    let stats = |job: JobId| w.job_definition(0, job).unwrap().benefits[6].battle;
    assert_eq!(stats(JobId::Cleric).willpower, 120.0);
    assert_eq!(stats(JobId::Knight).willpower, 80.0);
    assert_eq!(stats(JobId::Footman).muscle, 40.0);
    assert_eq!(stats(JobId::Archer).muscle, 60.0);
    let can_heal = w.citizens[0].cleric_treatment(&w).unwrap();
    let foe = "stonehearth_ace:monsters:candledark:pumpling";
    w.spawn_encounter(0, cell + glam::IVec3::X * 8, foe, None);
    w.spawn_encounter(0, cell + glam::IVec3::X * 20, foe, None);
    let power = w.hostile_power(&w.hostiles[0]);
    w.step_one_tick();
    assert!(w.citizens[1].buffs.has(BuffKind::ClericMinorMuscleAura));
    assert_eq!(w.hostile_power(&w.hostiles[0]), power);
    w.mod_state.actions.push((0, "stonehearth_ace:set_gear".into(), "support_cleric".into(), i64::from(id)));
    runtime.advance(&mut w, 0.05, |_| {});
    assert_eq!(w.citizens[0].gear.preference, 1);
    w.step_one_tick();
    assert_eq!(w.citizens[0].cleric_treatment(&w).unwrap().amount, can_heal.amount);
    assert!((w.hostile_power(&w.hostiles[0]) - power * 0.96).abs() < 0.001);
    assert!(!w.hostiles[1].buffs.has(BuffKind::Weakening(minor.effect_id)));
    w.citizens[0].job_level = 5;
    for _ in 0..6 {
        w.set_equipment_role(0, id, 0);
        w.set_equipment_role(0, id, 1);
        w.step_one_tick();
    }
    let weakened = BuffKind::Weakening(major.effect_id);
    let enemy = &mut w.hostiles[0];
    assert!(!enemy.buffs.has(BuffKind::Weakening(minor.effect_id)));
    assert_eq!(enemy.buffs.active.iter().find(|b| b.kind == weakened).unwrap().stacks, 5);
    enemy.buffs.tick(major.duration * SIM_SECONDS_PER_HOUR, &db.resources);
    assert_eq!(enemy.buffs.active.iter().find(|b| b.kind == weakened).unwrap().stacks, 4);
    enemy.buffs.tick(2.0 * SIM_SECONDS_PER_HOUR, &db.resources);
    assert!(!enemy.buffs.has(weakened));
    assert_eq!(w.hostile_power(&w.hostiles[0]), power);
    rebuke(&mut w, id);
    bedside(&db);
}

//满血伤员到优先护理床接受净化，之后在魔法冷却内仍能由草药师交付一份实体解毒药。
fn bedside(db: &sh_assets::AssetDatabase) {
    let mut w = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    w.is_camp_placed = true;
    w.players[0].is_camp_placed = true;
    w.players[0].online = true;
    w.paused = false;
    w.set_weather(WeatherKind::Sunny);
    let base = glam::IVec3::new(10, w.terrain.surface_y(10, 10).unwrap() + 1, 10);
    w.spawn_single_citizen(0, "照护者".into(), "工人".into()).unwrap();
    let patient = w.spawn_single_citizen(0, "病人".into(), "工人".into()).unwrap();
    w.citizens[0].pos = base.as_vec3();
    w.citizens[1].pos = (base + glam::IVec3::Z).as_vec3();
    w.citizens[0].job = JobId::Cleric;
    w.citizens[0].job_level = 2;
    let benefits = &w.job_definition(0, JobId::Cleric).unwrap().benefits;
    assert!(benefits[1].magic_medic.is_none());
    for (level, expected) in [(2, (1, 50.0, 5.0, 8.0)), (4, (2, 100.0, 10.0, 6.0)), (6, (3, 200.0, 20.0, 4.0))] {
        let m = benefits[level].magic_medic.unwrap();
        assert_eq!((m.count, m.hp, m.guts, m.cooldown), expected);
    }
    let rules = db.resources.sleep_rules().health.special.as_ref().unwrap();
    assert_eq!((rules.magic_hours, rules.treated_hours, rules.rest_hours), (4.0, 12.0, 4.0));
    assert_eq!(rules.hp_limits, [0.1, 0.75, 0.95]);
    assert!(w.medic_slots(&w.citizens[0]) > 0, "牧师没有接诊名额");
    let bed = "stonehearth_ace:furniture:comfy_bed:herbalist";
    assert!(db.resources.get(db.resources.find(bed).unwrap()).meta.furniture.as_ref().unwrap().priority_care);
    for (n, distance) in [(0, 2), (1, 4)] {
        let mut f = sh_sim::PlacedFurniture::new(5100 + n, bed.into(), base + glam::IVec3::X * distance, 0.0, true, true, None);
        f.is_bed = true;
        f.priority_care = n == 1;
        w.furniture.push(f);
    }
    assert!(w.inflict_condition(patient, "stonehearth_ace:buffs:wounds:scratch"));
    assert!(w.citizens[1].needs_condition_care(&w));
    let mut cast = false;
    for _ in 0..1500 {
        w.step_one_tick();
        if let sh_sim::CitizenTask::HealPatient { magic: true, bed_id, .. } = w.citizens[0].task {
            assert_eq!(bed_id, Some(5101));
            cast = true;
        }
        if w.citizens[1].conditions(&db.resources).next().is_none() { break; }
    }
    assert!(cast, "牧师未获派床边施法任务，牧师 {:?}，病人 {:?}", w.citizens[0].task, w.citizens[1].task);
    assert!(w.citizens[1].conditions(&db.resources).next().is_none());
    assert_eq!(w.citizens[1].tonic_cd_hours, 0.0);
    w.citizens[0].job = JobId::Herbalist;
    w.citizens[0].job_level = 6;
    let medicine = db.resources.find("stonehearth_ace:consumables:strong_antidote").unwrap();
    w.spawn_resource_drops(glam::IVec2::new(10, 10), medicine, 1);
    assert!(w.inflict_condition(patient, "stonehearth_ace:buffs:poison:major_poison"));
    let mut delivered = false;
    for _ in 0..1500 {
        w.step_one_tick();
        delivered |= w.citizens[0].carrying == Some(medicine);
        if w.citizens[1].conditions(&db.resources).next().is_none() { break; }
    }
    assert!(delivered, "未取用解毒药，医护 {:?}，病人 {:?}", w.citizens[0].task, w.citizens[1].task);
    assert!(w.citizens[1].conditions(&db.resources).next().is_none());
    //强效解毒药保证清除用药间隔，可以继续治疗其他伤口。
    assert_eq!(w.citizens[1].tonic_cd_hours, 0.0);
    assert!(w.dropped_items.iter().all(|d| d.kind != medicine));
    assert!(w.citizens.iter().all(|c| c.carrying != Some(medicine)));
}

//命中概率取各权杖自身的阈值。低级效果不得覆盖高级，续期和自然消退共用敌方状态时钟。
fn rebuke(w: &mut GameWorld, caster: u32) {
    let db = &w.resources;
    let target = &mut w.hostiles[0];
    target.hp = 1.0;
    let initial = target.effective_courage(db);
    let weapons = ["bronze", "silver", "gold"].map(|name| db.find(&format!("stonehearth_ace:weapons:{name}_scepter")).unwrap());
    for (i, weapon) in weapons.into_iter().enumerate() {
        let chance = [0.33, 0.50, 0.66][i];
        let kind = BuffKind::Rebuke(weapon);
        target.rebuke_on_hit(db, caster, weapon, chance);
        assert!(!target.buffs.has(kind));
        target.rebuke_on_hit(db, caster, weapon, chance - 0.001);
        assert!(target.buffs.has(kind));
        if i > 0 { assert!(!target.buffs.has(BuffKind::Rebuke(weapons[i - 1]))); }
        assert!((target.effective_courage(db) - initial * [0.9, 0.8, 0.7][i]).abs() < 0.001);
        assert!((target.received_healing(db, 10.0) - [6.0, 4.0, 2.0][i]).abs() < 0.001);
    }
    let highest = BuffKind::Rebuke(weapons[2]);
    target.buffs.tick(SIM_SECONDS_PER_HOUR * 0.4, db);
    target.rebuke_on_hit(db, caster, weapons[2], 0.0);
    target.buffs.tick(SIM_SECONDS_PER_HOUR * 0.4, db);
    target.rebuke_on_hit(db, caster, weapons[0], 0.0);
    assert!(target.buffs.has(highest));
    target.buffs.tick(SIM_SECONDS_PER_HOUR * 0.11, db);
    assert!(!target.buffs.has(highest));
    assert_eq!(target.effective_courage(db), initial);
    assert_eq!(target.received_healing(db, 10.0), 10.0);
}
