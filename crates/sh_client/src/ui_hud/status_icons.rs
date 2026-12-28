use sh_assets::i18n::{self as lang, ExpectText as _};
use egui::{Area, Color32, Context, Order, Rect, Sense, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, buffs::BuffKind};
use crate::ui_assets::UiTextures;

//使用对应状态的图标，持续时间由模拟状态给出。
pub(super) fn icon(kind: BuffKind, resources: &sh_assets::defs::ResourceCatalog) -> &str {
    match kind {
        BuffKind::Guest(id, _) => &resources.encounters.guest_effects[id as usize].icon,
        BuffKind::Weakening(id) => &resources.vanilla.as_ref().unwrap().jobs.weaknesses[&id].icon,
        BuffKind::Rebuke(item) => &resources.get(item).meta.equipment.as_ref().unwrap().rebuke.as_ref().unwrap().icon,
        BuffKind::Hamstrung => &resources.vanilla.as_ref().unwrap().constants.archery.arrows.slow.icon,
        BuffKind::Bleeding => "stonehearth/data/buffs/hothead/furious_buff.png",
        BuffKind::Demoralized => "stonehearth/data/buffs/hothead/winded_buff.png",
        BuffKind::Furious => "stonehearth/data/buffs/hothead/furious_buff.png",
        BuffKind::Winded => "stonehearth/data/buffs/hothead/winded_buff.png",
        BuffKind::Groggy => "stonehearth/data/buffs/groggy/groggy_buff.png",
        BuffKind::UndeadInfection => &resources.vanilla.as_ref().expect_text("ui.hud.infection_requires_definition_combat").constants.melee.infection_icon,
        BuffKind::Stenched | BuffKind::MinorStench => "stonehearth/data/buffs/shepherding/stenched_shepherd_buff.png",
        BuffKind::StrengthTonic => "stonehearth/data/buffs/strength_tonic/strength_tonic_buff.png",
        BuffKind::StaminaTonic => "stonehearth/data/buffs/stamina_tonic/stamina_tonic_buff.png",
        BuffKind::CourageTonic => "stonehearth/data/buffs/courage_tonic/courage_tonic_buff.png",
        BuffKind::Potion(item) => resources.get(item).icon_path.as_deref().unwrap_or_default(),
        BuffKind::EnergyTonic => "stonehearth/data/buffs/energy_tonic/energy_tonic_buff.png",
        BuffKind::ClericMinorMuscleAura | BuffKind::ClericMajorMuscleAura => {
            let icons = &resources.vanilla.as_ref().expect_text("ui.hud.power_halo_needs_career_chart").constants.cleric_spell.muscle_icons;
            &icons[usize::from(kind == BuffKind::ClericMajorMuscleAura)]
        }
        BuffKind::ClericHealing(_) => unreachable!("{}", lang::tr("ui.hud.short_term_effect_treating_halo")),
        BuffKind::KnightCourageAura => "stonehearth/jobs/knight/knight_buffs/knight_buff_is_inspired.png",
        BuffKind::KnightTaunted => &resources.vanilla.as_ref().expect_text("ui.hud.knight_s_sarcasm_requires_career").constants.melee.taunt_icon,
        BuffKind::FireArrowDot => &resources.vanilla.as_ref().expect_text("ui.hud.burning_requires_arrow_bag_definition").constants.archery.arrows.fire.icon,
        BuffKind::CrippledSlow => &resources.vanilla.as_ref().expect_text("ui.hud.slow_down_requires_arrow_bag").constants.archery.arrows.slow.icon,
        BuffKind::TrapSlow(item) => &resources.get(item).meta.siege_gizmo.as_ref()
            .and_then(|spec| spec.trap.as_ref()).expect_text("ui.hud.lack_status_definition_trap_deceleration").icon,
        BuffKind::ShepherdSolitary => "stonehearth/data/buffs/shepherding/shepherd_solitary_buff.png",
        BuffKind::WeatherChill => "stonehearth/data/buffs/weather/cold_debuff.png",
        BuffKind::WolfBlessing(_) | BuffKind::DeityBlessing(_) | BuffKind::Cheer(_) => kind.town_bonus_icon(resources),
        BuffKind::AmberstoneVisit => &resources.vanilla.as_ref().expect_text("ui.hud.visiting_schools_need_clan_definition").amberstone.visit.icon,
        BuffKind::Lucky => "stonehearth/data/buffs/weather/lucky_buff.png",
        BuffKind::Lightning => "stonehearth/data/buffs/weather/hit_by_lightning_debuff.png",
        BuffKind::TitanWave => "stonehearth/data/buffs/weather/hit_by_titanstorm_debuff.png",
        BuffKind::Sandstorm => "stonehearth/data/buffs/weather/hit_by_sandstorm_debuff.png",
        BuffKind::TownAlertCourage => "stonehearth/data/buffs/town_alert/town_alert_courage_buff.png",
        BuffKind::AlertReady => "stonehearth/data/buffs/minor_courage_buff/minor_courage_buff_buff.png",
    }
}

//把居民状态的持续秒数折算成游戏分钟。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &sh_sim::GameWorld, c: &Citizen, frame: Rect) {
    let mut statuses = super::care::derived_states(world, c);
    statuses.extend(c.buffs.visible().map(|s| (
        icon(s.kind, &world.resources), s.status_label(&world.resources),
        s.remaining_minutes().unwrap_or(0.0),
    )));
    draw_icons(ctx, tex, assets, frame, statuses.iter().map(|(icon, label, min)| (*icon, label.as_str(), *min)));
}

//敌人与猎物共用受击状态显示，只有实际生效的状态才占用位置。
pub(super) fn combat(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, buffs: &sh_sim::buffs::BuffSet, frame: Rect) {
    let hide_taunt = assets.vanilla.constants.melee.taunt_hidden;
    let statuses: Vec<_> = buffs.visible().filter(|s| !hide_taunt || s.kind != BuffKind::KnightTaunted).map(|s| {
        (icon(s.kind, &assets.resources), s.status_label(&assets.resources), s.remaining_minutes().unwrap_or(0.0))
    }).collect();
    draw_icons(ctx, tex, assets, frame, statuses.iter().map(|(path, label, min)| (*path, label.as_str(), *min)));
}

//关怀和受冻按剩余分钟显示，营养不良持续到重新进食。
pub(super) fn livestock(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, a: &sh_sim::LivestockAnimal, frame: Rect) {
    let mut states = Vec::new();
    if a.malnourished(&assets.resources) {
        states.push(("stonehearth/data/buffs/starving/starving_buff.png", lang::tr("ui.hud.malnutrition_urgent_need_feed"), 0.0));
    }
    if let Some(label) = a.climate_label() {
        let kind = if a.climate.is_some_and(|v| v.rank > 0) { BuffKind::Sandstorm } else { BuffKind::WeatherChill };
        states.push((icon(kind, &assets.resources), label, a.climate_left * 60.0));
    }
    if a.care_hours > 0.0 {
        let care = if a.improved_care { lang::tr("ui.hud.take_care") } else { lang::tr("ui.hud.care_3") };
        states.push(("stonehearth/data/buffs/shepherding/compassionate_shepherd_buff.png", care, a.care_hours * 60.0));
    }
    draw_icons(ctx, tex, assets, frame, states.into_iter());
}

//从右下向上排列两行。左边放不下时移到信息框上方，避免覆盖头像。
fn draw_icons<'a>(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, frame: Rect,
    icons: impl ExactSizeIterator<Item = (&'a str, &'a str, f32)>) {
    let count = icons.len();
    if count == 0 { return; }
    let width = count.div_ceil(2) as f32 * 34.0;
    let offset = if frame.left() - width >= ctx.screen_rect().left() {
        frame.left_bottom() - egui::vec2(width, 76.0)
    } else {
        //小队命令占据左上方，状态从右上往左排列。
        let above_commands = if width + 250.0 * frame.height() / 116.0 > frame.width() { 46.0 } else { 0.0 };
        egui::pos2((frame.right() - width).max(ctx.screen_rect().left()), frame.top() - 70.0 - above_commands)
    };
    Area::new(egui::Id::new("unit_status_icons")).order(Order::Background)
        .movable(false).fixed_pos(offset).constrain_to(ctx.screen_rect()).show(ctx, |ui| {
            let (area, _) = ui.allocate_exact_size(Vec2::new(width, 66.0), Sense::hover());
            for (idx, (path, label, minutes)) in icons.enumerate() {
                let pos = area.right_bottom() - egui::vec2(34.0 * (1 + idx / 2) as f32, 32.0 * (1 + idx % 2) as f32);
                let r = Rect::from_min_size(pos, Vec2::splat(30.0));
                if let Some(image) = tex.get_or_load_icon(ctx, assets, path) {
                    super::skin::icon(ui, &image, r, Color32::WHITE);
                }
                ui.interact(r, ui.id().with(idx), Sense::hover())
                    .on_hover_text(if minutes > 0.0 {
                        lang::trf("ui.hud.remaining_minutes", &[format_args!("{}", label), format_args!("{:.0}", minutes.ceil())])
                    } else { label.to_owned() });
            }
        });
}
