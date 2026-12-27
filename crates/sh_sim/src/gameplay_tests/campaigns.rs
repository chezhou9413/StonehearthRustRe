use super::{EmbarkConfig, GameWorld, IVec3, Vec3, VoxelMaterial, settlement};
use crate::{VoxelWorld, calendar::SIM_SECONDS_PER_HOUR, storage::ItemQuality};

//保留原始战役距离，给两座城镇和各自的据点留出空间。
pub(crate) fn towns() -> GameWorld {
    let base = settlement(0);
    let n = 448 / crate::CHUNK_SIZE;
    let mut w = GameWorld::with_terrain(&EmbarkConfig::new(17, 2, base.resources.vanilla.as_deref().unwrap()), base.resources, base.crops,
        VoxelWorld::generate_superflat(n, 32usize.div_ceil(crate::CHUNK_SIZE), n));
    w.game_mode = crate::embark::GameModeKind::Normal;
    w.is_camp_placed = true;
    assert_eq!(w.add_remote_player("访客".into(), "北镇".into(), w.kingdom, None), Some(1));
    for p in &mut w.players {
        p.is_camp_placed = true;
        p.online = true;
    }
    w
}

//高差和积水藏在四角之间时仍应排除，找不到完整地面不得发任务。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn crypt_ground() {
    let mut w = towns();
    let data = w.resources.vanilla.clone().unwrap();
    let r = data.crypt.radius as i32;
    let center = w.camp_center.floor().as_ivec3();
    let inner = center + IVec3::new(2, 0, r - 1);
    assert!(w.level_ground(center, r));
    w.set_terrain_voxel(inner, VoxelMaterial::WaterShallow);
    assert!(!w.level_ground(center, r));
    w.set_terrain_voxel(inner, VoxelMaterial::Air);
    let mut peaks = Vec::new();
    for x in (r..w.terrain.size_x()).step_by((2 * r) as usize) {
        for z in (r..w.terrain.size_z()).step_by((2 * r) as usize) {
            let point = IVec3::new(x, center.y, z);
            peaks.push(point);
            w.set_terrain_voxel(point, VoxelMaterial::Rock1);
        }
    }
    let before = w.bulletins.len();
    assert_eq!(w.spawn_wild_crypt(1), None);
    assert_eq!(before, w.bulletins.len());
    assert!(w.enemy_camps.is_empty() && w.campaigns.active_quests.is_empty());
    for p in peaks { w.set_terrain_voxel(p, VoxelMaterial::Air); }
    let id = w.spawn_wild_crypt(1).unwrap();
    let camp = &w.enemy_camps[0];
    assert_eq!(camp.id, id);
    assert_eq!(camp.props.len(), data.crypt.parts.len());
    assert!(w.level_ground(Vec3::from_array(camp.center).floor().as_ivec3(), r));
    assert!(camp.props.iter().all(|p| p.offset[1] == 0.0));
    let b = &w.bulletins[0];
    assert!(b.visible_for(1) && !b.visible_for(0));
    assert_eq!(b.focus_pos, Some(camp.center));
    assert_eq!(w.camp_objective(camp), Some(data.crypt.core));
    assert_eq!(b.quest_id, Some(w.campaigns.active_quests[0].id));
    w.enemy_camps[0].props[data.crypt.core].hp -= 1.0;
    w.step_campaigns(0.0);
    assert!(w.hostiles.iter().any(|h| h.camp_id == Some(id) && h.target_town == Some(1)));
}

//实际地形应能容纳两座不重叠的营地。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn natural_ground() {
    let base = settlement(0);
    let mut cfg = EmbarkConfig::new(1702, 2, base.resources.vanilla.as_deref().unwrap());
    cfg.game_mode = crate::embark::GameModeKind::Normal;
    let mut w = GameWorld::new_from_embark(&cfg, base.resources, base.crops, |_, _| {}).unwrap();
    w.finalize_camp_placement(w.initial_camp_cell().unwrap(), 0, 0);
    let data = w.resources.vanilla.clone().unwrap();
    let id = w.spawn_wild_crypt(0).expect("天然地图未找到可容纳墓穴的平地");
    let camp = w.enemy_camps.iter().find(|c| c.id == id).unwrap();
    assert!(w.level_ground(Vec3::from_array(camp.center).floor().as_ivec3(), data.crypt.radius as i32));
    let rules = &data.tribute;
    let stores: Vec<_> = rules.stockpiles.iter().map(|s| s.offset).collect();
    let pos = w.campaign_camp_site(0, rules.camp_range, rules.camp_radius, &stores).unwrap();
    assert!(w.level_ground(Vec3::from_array(pos).floor().as_ivec3(), rules.camp_radius as i32));
}

//两城同时被索贡，拒绝、暂离和货物交付都只影响收件城镇。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn tribute_replies() {
    let mut w = towns();
    let data = w.resources.vanilla.clone().unwrap();
    let rules = &data.tribute;
    let letter = |w: &GameWorld, owner| w.town(owner).story.tribute.bulletin.unwrap();
    let advance = |w: &mut GameWorld, hours: f32| {
        w.sim_time += hours * SIM_SECONDS_PER_HOUR;
        w.step_campaigns(0.0);
    };
    for town in &mut w.towns { town.scores.buildings = rules.threshold[1] + 1; }
    advance(&mut w, 0.0);
    advance(&mut w, rules.check_hours);
    advance(&mut w, 0.0);
    let (host, guest) = (letter(&w, 0), letter(&w, 1));
    assert_ne!(host, guest);
    let check = |w: &GameWorld, from| {
        let b = w.tribute_bulletin(1).unwrap();
        assert_eq!(b.continued_from, from);
        assert!(b.visible_for(1) && !b.visible_for(0));
        let text = sh_assets::i18n::resolve_text;
        assert!(text(&b.title).contains("北镇"));
        for raw in [&b.title, &b.message, b.speaker_name.as_ref().unwrap()].into_iter().chain(&b.choices) {
            let line = text(raw);
            assert!(!line.is_empty() && !line.contains("i18n(") && !line.contains("i18n_data"), "{line}");
        }
    };
    check(&w, None);
    let title = &w.tribute_bulletin(1).unwrap().title;
    assert!(sh_assets::i18n::resolve_text(title).contains("索贡"));
    assert!(sh_assets::i18n::set_language("en"));
    check(&w, None);
    assert!(sh_assets::i18n::resolve_text(title).contains("tribute"));
    assert!(sh_assets::i18n::set_language("zh-CN"));
    w.resolve_bulletin(0, guest, 1);
    assert_eq!(letter(&w, 1), guest);
    w.resolve_bulletin(1, guest, 0);
    let preparing = letter(&w, 1);
    check(&w, Some(guest));
    assert!(w.tribute_progress(1, preparing).unwrap().preparing_hours.unwrap() > 0.0);
    w.resolve_bulletin(1, guest, 1);
    assert_eq!(letter(&w, 1), preparing);
    w.resolve_bulletin(0, host, 1);
    assert!(w.enemy_camps.iter().any(|c| c.owner == 0 && !c.peaceful_truce));
    assert!(w.enemy_camps.iter().any(|c| c.owner == 1 && c.peaceful_truce));
    w.players[1].online = false;
    advance(&mut w, 0.0);
    advance(&mut w, rules.collect_hours + 1.0);
    w.players[1].online = true;
    advance(&mut w, 0.0);
    assert_eq!(letter(&w, 1), preparing);
    advance(&mut w, rules.collect_hours + 0.1);
    let due = letter(&w, 1);
    check(&w, Some(preparing));
    let demand = w.tribute_progress(1, due).unwrap();
    assert!(demand.due && !demand.payable() && !demand.items.is_empty());
    let lots: Vec<_> = demand.items.iter().map(|&(id, _, n)| (id, n as usize, ItemQuality::Normal)).collect();
    w.land_supplies(0, [2, 6], &lots);
    assert!(!w.tribute_progress(1, due).unwrap().payable());
    let stock = w.physical_stock(0);
    w.resolve_bulletin(1, due, 0);
    check(&w, Some(due));
    let due = letter(&w, 1);
    assert_eq!(w.tribute_progress(1, due).unwrap().items, demand.items);
    w.land_supplies(1, [2, 6], &lots);
    assert!(w.tribute_progress(1, due).unwrap().payable());
    w.resolve_bulletin(0, due, 0);
    assert_eq!(letter(&w, 1), due);
    w.resolve_bulletin(1, due, 0);
    let paid = letter(&w, 1);
    check(&w, Some(due));
    assert_ne!(paid, due);
    w.resolve_bulletin(1, due, 0);
    assert_eq!(letter(&w, 1), paid);
    assert_eq!(stock, w.physical_stock(0));
    assert!(w.physical_stock(1).iter().all(|&n| n == 0));
    for round in 2..=rules.successes {
        w.resolve_bulletin(1, letter(&w, 1), 0);
        advance(&mut w, rules.next_hours + 0.1);
        check(&w, None);
        let offer = letter(&w, 1);
        assert_eq!(w.tribute_progress(1, offer).unwrap().round, Some((round, rules.successes)));
        w.resolve_bulletin(1, offer, 0);
        advance(&mut w, rules.collect_hours + 0.1);
        let due = letter(&w, 1);
        let lots: Vec<_> = w.tribute_progress(1, due).unwrap().items.into_iter()
            .map(|(kind, _, n)| (kind, n as usize, ItemQuality::Normal)).collect();
        w.land_supplies(1, [2, 6], &lots);
        w.resolve_bulletin(1, due, 0);
        check(&w, Some(due));
    }
    w.resolve_bulletin(1, letter(&w, 1), 0);
    advance(&mut w, rules.call_hours + 0.1);
    check(&w, None);
    for _ in 0..rules.recall.nodes.len() {
        let Some(page) = w.tribute_bulletin(1) else { break };
        let previous = page.id;
        w.resolve_bulletin(1, previous, 0);
        if w.tribute_bulletin(1).is_some() { check(&w, Some(previous)); }
    }
    assert!(w.tribute_bulletin(1).is_none());
    assert!(!w.enemy_camps.iter().any(|c| c.owner == 1));
    w.resolve_bulletin(0, letter(&w, 0), 0);
    advance(&mut w, 0.0);
    assert_eq!(w.tribute_raid_progress(0), Some((1, rules.raid_count)));
    assert!(w.hostiles.iter().any(|h| h.raiding && h.target_town == Some(0)));
    //酋长阵亡后，掠夺方收件人应能完整翻完遗言，另一座城不受影响。
    w.hostiles.retain(|h| h.kind != crate::MonsterKind::GoblinChieftain);
    advance(&mut w, 0.0);
    let is_death = |b: &crate::BulletinItem| b.ref_id == Some(crate::campaigns_step::EVT_CHIEF_DEATH);
    let mut previous = None;
    for _ in &rules.aftermath.death {
        let b = w.bulletins.iter().find(|b| is_death(b)).unwrap();
        assert!(b.visible_for(0) && !b.visible_for(1));
        assert_eq!(b.continued_from, previous);
        assert!(sh_assets::i18n::resolve_text(&b.title).contains("已被击败"));
        assert!(!sh_assets::i18n::resolve_text(&b.choices[0]).contains("i18n("));
        previous = Some(b.id);
        w.resolve_bulletin(0, b.id, 0);
    }
    assert!(!w.bulletins.iter().any(is_death));
}

//共享警报由各城单独处理，整队离场后不再保留空目标。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn raid_notices() {
    let mut w = towns();
    let pos = w.player_camp(1).to_array();
    w.place_enemy_camp(1, crate::CampKind::GoblinRaidCamp, "营地", pos,
        vec![(crate::MonsterKind::GoblinRaider, None)]);
    let wave = w.wave_counter;
    w.announce_raid(1, wave, Some((1, 2)), "掠夺队".into(), String::new(), pos, false);
    let b = &w.bulletins[0];
    assert!(b.visible_for(0) && b.visible_for(1) && b.title.contains("北镇"));
    assert!(!sh_assets::i18n::resolve_text(&b.message).contains("i18n("));
    let id = b.id;
    w.handle_bulletin(0, id);
    assert!(!w.bulletins[0].visible_for(0) && w.bulletins[0].visible_for(1));
    w.post_wave_alert(1, wave, true, "专属".into(), String::new(), pos);
    assert!(!w.bulletins[0].visible_for(0) && w.bulletins[0].visible_for(1));
    w.hostiles.clear();
    w.prune_bulletins();
    assert!(w.bulletins.iter().all(|b| b.raid_wave != Some(wave)));
}

//同一封来信在两种收信语言中都应有正文和可读选项。
pub(crate) fn check_letter(w: &GameWorld, id: u32) {
    let b = w.bulletins.iter().find(|b| b.id == id).unwrap();
    assert!(b.visible_for(1) && !b.visible_for(0));
    for locale in ["en", "zh-CN"] {
        assert!(sh_assets::i18n::set_language(locale));
        for raw in [&b.title, &b.message].into_iter().chain(&b.speaker_name).chain(&b.choices) {
            let text = w.bulletin_text(b, raw);
            assert!(!text.contains("i18n(") && !text.contains("i18n_data") && !text.is_empty(), "{locale} {raw} → {text}");
        }
    }
}

//建城赠礼衔接本国使者的告别页，过期和越权点击均不重复发放。
#[test]
#[ignore = "需要本地媒体包和已构建的 sh_core.dll"]
fn town_letters() {
    let mut w = towns();
    for kingdom in crate::embark::KingdomKind::ALL {
        w.players[1].kingdom_idx = kingdom as u8;
        w.begin_town_letter(1, "town_founding_food_donation");
        let id = w.bulletins[0].id;
        check_letter(&w, id);
        w.resolve_bulletin(0, id, 0);
        assert_eq!(w.bulletins[0].id, id);
        w.resolve_bulletin(1, id, 0);
        let next = &w.bulletins[0];
        assert_eq!(next.continued_from, Some(id));
        check_letter(&w, next.id);
        let n = w.bulletins.len();
        w.resolve_bulletin(1, id, 0);
        assert_eq!(w.bulletins.len(), n);
    }
}
