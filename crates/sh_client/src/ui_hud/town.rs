use sh_assets::i18n as lang;
mod bonuses;
mod inventory;
mod journal;
mod market;
mod overview;
mod titan;

use super::skin;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, fitted_area, skin_tab, window_content};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CitizenRace, GameWorld, MoodBand, PlayerCommand};

const GOLD: Color32 = Color32::from_rgb(254, 219, 23);
const FULL_TIP: &str = "ui.hud.town_storage_full_use_sell";

//概览和库存页统一显示本城的采收上限。
fn inventory_limit(town: &sh_sim::TownState) -> String {
    town.preferences.inventory_limit.map_or_else(|| lang::t("ui.settings.inventory_unlimited"), |n| n.to_string())
}

//概览短时复用上次口粮统计，切换城镇或回到更早的存档时重算。
fn food_outlook(ui: &Ui, world: &GameWorld, owner: u8) -> sh_sim::survival::FoodOutlook {
    let key = egui::Id::new(("town_meals", world.world_seed, owner));
    let now = ui.input(|i| i.time);
    if let Some((at, tick, food)) = ui.data(|d| d.get_temp::<(f64, u64, sh_sim::survival::FoodOutlook)>(key))
        && tick <= world.tick_count && (0.0..0.5).contains(&(now - at)) {
        return food;
    }
    let food = world.food_outlook(owner);
    ui.data_mut(|d| d.insert_temp(key, (now, world.tick_count, food)));
    food
}

//各页共用窗口尺寸，拖动右下角时固定左上角，双击恢复默认布局。
fn town_window(
    ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, minimum: Vec2,
    position: WindowPosition, content: impl FnOnce(&mut Ui, &mut UiTextures),
) -> bool {
    const NAME: &str = "stonehearth_town_overview";
    let id = egui::Id::new(NAME);
    let key = id.with("size");
    let bounds = position.available_rect(ctx);
    let size = ctx.data(|d| d.get_temp::<Vec2>(key)).unwrap_or(minimum).min(bounds.size()).max(minimum);
    fitted_area(ctx, NAME, size, position, |ui, outer| {
        let closed = window_content(ui, tex, assets, lang::tr("ui.hud.town_overview_2"), size, true, content);
        let corner = outer.right_bottom() - vec2(6.0, 6.0);
        let handle = Rect::from_min_max(corner - Vec2::splat(22.0), corner);
        let drag = ui.interact(handle, key, Sense::click_and_drag())
            .on_hover_cursor(egui::CursorIcon::ResizeNwSe)
            .on_hover_text(lang::tr("ui.hud.town_resize"));
        let color = if drag.hovered() || drag.dragged() { GOLD } else { Color32::LIGHT_GRAY };
        for n in [6.0, 12.0, 18.0] {
            ui.painter().line_segment([corner - vec2(n, 0.0), corner - vec2(0.0, n)], (2.0, color));
        }
        if drag.double_clicked() {
            ctx.data_mut(|d| {
                d.remove::<Vec2>(key);
                d.remove::<egui::Pos2>(id.with("position"));
            });
        } else if drag.dragged_by(egui::PointerButton::Primary) {
            let next = (size + drag.drag_delta()).min(bounds.max - outer.min).max(minimum);
            ctx.data_mut(|d| {
                d.insert_temp(key, next);
                d.insert_temp(id.with("position"), outer.min);
            });
        }
        closed
    }) == Some(true)
}

//城镇信息和页签固定在顶部，各页的内容独立滚动。
pub fn draw_original_town_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    owner: u8,
    actions: &mut UiActions,
    favorites: &mut std::collections::BTreeSet<String>,
) {
    if !state.show_town_panel { return; }
    use crate::ui_mods::panels;
    let panel = &assets.ui.panels["stonehearth:ui:town"];
    if let Some(open) = panels::takeover(ctx, tex, assets, world, &panel.id, 0, "", actions) {
        state.show_town_panel = open;
        return;
    }
    let closed = town_window(
        ctx, tex, assets,
        panel.style.size.map_or(vec2(750.0, 650.0), Into::into),
        panel.style.position.map_or(WindowPosition::CenteredDrag, |p| WindowPosition::TitleDrag(p.into())),
        |ui, tex| {
            let available = panels::tabs(panel, "", if world.resources.encounters.market.is_some() { 6 } else { 5 });
            let Some((first, _)) = available.clone().next() else { return };
            if !available.clone().any(|(id, _)| state.town_tab == id) { state.town_tab = first; }
            let body = ui.available_rect_before_wrap();
            let tabs = Rect::from_min_size(body.min + vec2(3.0, 96.0), vec2(body.width() - 6.0, 42.0));
            let well = Rect::from_min_max(pos2(body.left(), tabs.bottom() - 2.0), body.max);
            skin::well(ui, tex, assets, well);
            header(ui, tex, assets, body, world, owner);
            skin::region(ui, tabs, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let story = sh_assets::i18n::t("ui.town.campaigns");
                    let count = available.clone().count() as f32;
                    let width = ((ui.available_width() + 3.0) / count - 3.0).min(121.0);
                    let names = [lang::tr("ui.hud.town_overview"), lang::tr("ui.hud.inventory_2"), lang::tr("ui.hud.log"),
                        lang::tr("ui.hud.add"), story.as_str(), lang::tr("ui.hud.market")];
                    for (tab, w) in available.clone() {
                        let label = if w.title.is_empty() { names[tab as usize] } else { lang::label(&w.title) };
                        let title = if w.icon.is_empty() { label } else { "" };
                        let response = skin_tab(ui, tex, assets, title, vec2(width, 40.0), state.town_tab == tab).on_hover_text(label);
                        panels::tab_icon(ui, tex, assets, response.rect, w);
                        if response.clicked() {
                            panels::click(assets, world, panel, w, 0, actions);
                            state.town_tab = tab;
                            state.journal_day = None;
                            actions.small_click = true;
                        }
                        if tab == 1 && world.town(owner).inventory_full() {
                            let icon = Rect::from_min_size(response.rect.right_top() + vec2(-27.0, 2.0), Vec2::splat(24.0));
                            skin::picture(ui, tex, assets, "stonehearth/ui/common/status_helper/images/error_icon.png", icon);
                            response.on_hover_text(lang::tr(FULL_TIP));
                        }
                    }
                });
            });
            skin::region(ui, well.shrink(12.0), |ui| {
                if let Some((_, tab)) = available.into_iter().find(|(id, w)| *id == state.town_tab && w.native.is_none()) {
                    panels::content(ui, tex, assets, world, panel, Some(tab), 0, "", actions);
                    return;
                }
                match state.town_tab {
                    1 => inventory::draw(ui, tex, assets, world, state, owner, actions, favorites),
                    2 => journal::draw(ui, tex, assets, world, state, owner, actions),
                    tab => {
                        egui::ScrollArea::vertical().id_salt(("town", tab)).auto_shrink([false, false]).show(ui, |ui| {
                            match tab {
                                0 => overview::draw(ui, tex, assets, world, state, owner, actions),
                                3 => bonuses::draw(ui, tex, assets, world, owner),
                                5 => market::draw(ui, tex, assets, world, state, owner, actions),
                                _ => draw_campaigns(ui, tex, assets, world, state, owner, actions),
                            }
                        });
                    }
                }
            });
        },
    );
    if closed {
        state.show_town_panel = false;
        state.journal_day = None;
        actions.closed_menu = true;
    }
}

//城镇和移民报告共用士气中位数，偶数人口取中间两档均值后四舍五入。
pub(crate) fn town_mood(world: &GameWorld, owner: u8) -> MoodBand {
    let mut moods: Vec<_> = world.citizens.iter()
        .filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
        .map(|c| c.mood_band(&world.resources) as usize).collect();
    moods.sort_unstable();
    let n = moods.len();
    let middle = if n == 0 { 2 } else { (moods[(n - 1) / 2] + moods[n / 2]).div_ceil(2) };
    [MoodBand::Depressed, MoodBand::Gloomy, MoodBand::Content, MoodBand::Cheerful, MoodBand::Ecstatic][middle]
}

//显示本城的职业分布、等级和士气旗。
fn header(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, body: Rect, world: &GameWorld, owner: u8) {
    let mut counts = [0usize; 3];
    for c in world.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
        counts[if c.job.is_combat() { 2 } else if c.job.is_crafter(&world.resources) { 1 } else { 0 }] += 1;
    }
    let n = counts.iter().sum::<usize>();
    let band = town_mood(world, owner);
    let name = world.players.iter().find(|p| p.player_id == owner).map_or(&world.town_name, |p| &p.town_name);
    let title = Rect::from_min_size(body.min + vec2(10.0, 8.0), vec2(body.width() - 335.0, 28.0));
    let tier = world.city_tier(owner);
    skin::caption(ui, title, Align2::LEFT_CENTER, &lang::trf("ui.hud.level_towns_first_name_hearthlings", &[format_args!("{}", tier), format_args!("{}", n)]), 18.0, Color32::from_rgb(239, 214, 165));
    let name_rect = Rect::from_min_size(title.left_bottom(), vec2(title.width(), 49.0));
    skin::caption(ui, name_rect, Align2::LEFT_CENTER, name, 34.0, Color32::WHITE);
    ui.interact(name_rect, ui.id().with("name"), Sense::hover()).on_hover_text(name);
    for (i, (icon, label)) in [("worker", lang::tr("ui.hud.workers_other_occupations")), ("crafter", lang::tr("ui.hud.crafter")), ("soldier", lang::tr("ui.hud.combat_occupation"))].into_iter().enumerate() {
        let r = Rect::from_min_size(body.right_top() + vec2(-316.0 + i as f32 * 70.0, 9.0), Vec2::splat(70.0));
        skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/town/images/{icon}_count_bg.png"), r);
        skin::caption(ui, r, Align2::CENTER_CENTER, &counts[i].to_string(), 24.0, Color32::WHITE);
        ui.interact(r, ui.id().with(icon), Sense::hover()).on_hover_text(label);
    }
    let banner = Rect::from_min_size(body.right_top() + vec2(-80.0, -5.0), vec2(71.0, 140.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/game/images/morale_banner.png", banner);
    let text = Rect::from_min_size(banner.min + vec2(0.0, 17.0), vec2(71.0, 22.0));
    skin::caption(ui, text, Align2::CENTER_CENTER, lang::tr("ui.hud.morale"), 15.0, Color32::WHITE);
    let face = Rect::from_min_size(banner.min + vec2(13.0, 48.0), Vec2::splat(45.0));
    skin::picture(ui, tex, assets, mood_icon(band), face);
    ui.interact(banner, ui.id().with("morale"), Sense::hover()).on_hover_text(
        lang::trf("ui.hud.whole_town_s_morale_average", &[format_args!("{}", band.label()),
                    format_args!("{:.0}", sh_sim::survival::morale_for(world, owner))]));
}

//居民表与城镇旗使用同一套五档士气原图。
pub(crate) fn mood_icon(band: MoodBand) -> &'static str {
    match band {
        MoodBand::Depressed => "stonehearth/data/buffs/mood/forlorn/forlorn.png",
        MoodBand::Gloomy => "stonehearth/data/buffs/mood/glum/glum.png",
        MoodBand::Content => "stonehearth/data/buffs/mood/content/content.png",
        MoodBand::Cheerful => "stonehearth/data/buffs/mood/merry/merry.png",
        MoodBand::Ecstatic => "stonehearth/data/buffs/mood/jubilant/jubilant.png",
    }
}

//战役剧情、实体敌营定位与终局泰坦入口。
fn draw_campaigns(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    owner: u8,
    actions: &mut UiActions,
) {
    let c = &world.town(owner).story;
    ui.heading(sh_assets::i18n::t("ui.town.campaigns"));
    ui.label(lang::trf("ui.hud.flag_city", &[format_args!("{}", world.town(owner).banner_buff.label())]));
    let town = world.town(owner);
    ui.label(lang::trf("ui.hud.city_s_military_force_total", &[format_args!("{}", world.town_military_strength(owner))]));
    if let Some(day) = town.cheer_day {
        ui.label(lang::trf("ui.hud.good_morning_next_day_six", &[format_args!("{}", day.label())]));
    }
    if let Some(wave) = town.town_progression.glory_wave {
        let count = world.hostiles.iter().filter(|h| h.wave_id == wave && h.hp > 0.0 && world.hostile_in_view(h)).count();
        ui.label(lang::trf("ui.hud.glory_challenge_s_visual_famous", &[format_args!("{count}")]));
    } else if town.town_progression.glory_level > 511 {
        ui.label(lang::tr("ui.hud.glory_challenge_completed"));
    }
    ui.label(lang::trf("ui.hud.enemy_battalion_cleared_seat_killed", &[format_args!("{}", c.camps_cleared),
            format_args!("{}", c.bosses_defeated),
            format_args!("{}", if c.visits.cats_active() { lang::tr("ui.hud.visiting") } else { lang::tr("ui.hud.yet_visited") })]));
    ui.separator();

    let gw = match c.goblin_war {
        sh_sim::GoblinWarStage::NotStarted | sh_sim::GoblinWarStage::RaidCampActive => world.tribute_status(owner),
        sh_sim::GoblinWarStage::ForwardScoutsPending => lang::tr("ui.hud.chief_down_keep_eye_wolves"),
        sh_sim::GoblinWarStage::ForwardScoutsActive => lang::tr("ui.hud.act_two_front_line_wolf"),
        sh_sim::GoblinWarStage::OgoPending => lang::tr("ui.hud.ogo_army_middle_build_up"),
        sh_sim::GoblinWarStage::OgoInvasionActive => world.expedition_status(owner),
        sh_sim::GoblinWarStage::Completed => lang::tr("ui.hud.goblin_war_over"),
    };
    let ow = world.khan_status(owner);
    let am = match c.amberstone {
        sh_sim::AmberstoneStage::NotStarted => lang::tr("ui.hud.started_second_level_towns_open"),
        sh_sim::AmberstoneStage::Waiting => lang::tr("ui.hud.waiting_next_visit"),
        sh_sim::AmberstoneStage::WaitingForDawn => lang::tr("ui.hud.waiting_m"),
        sh_sim::AmberstoneStage::Pursuit => lang::tr("ui.hud.stop_rabbit_chaser_s_doghead"),
        sh_sim::AmberstoneStage::Charging => lang::tr("ui.hud.set_up_guard_power_base"),
        sh_sim::AmberstoneStage::HoodedVisitorSent => lang::tr("ui.hud.check_clan_s_letters"),
        sh_sim::AmberstoneStage::EnvoyRequestSent => lang::tr("ui.hud.flying_clan_commission"),
        sh_sim::AmberstoneStage::AwaitingDispatch => lang::tr("ui.hud.open_task_selection_resident"),
        sh_sim::AmberstoneStage::FinalTrialSent => lang::tr("ui.hud.field"),
        sh_sim::AmberstoneStage::Housing => lang::tr("ui.hud.prepare_accommodation_two_rabbits"),
    };
    let tg = match world.titan_stage(owner) {
        sh_sim::TitanGaryStage::Locked if world.titan_summoner(owner).is_some() => lang::tr("ui.hud.amberstone_crossbow_deployed_call_titan"),
        sh_sim::TitanGaryStage::Locked => lang::tr("ui.hud.defeat_warchief_answer_titan_quest"),
        sh_sim::TitanGaryStage::GongReady if world.titan_summoner(owner).is_some() => lang::tr("ui.hud.call_device_place"),
        sh_sim::TitanGaryStage::GongReady => lang::tr("ui.hud.please_place_turn_crossbow_furniture"),
        sh_sim::TitanGaryStage::Active => lang::tr("ui.hud.storm_destroy_rotting_organisms_remove"),
        sh_sim::TitanGaryStage::Defeated => lang::tr("ui.hud.storm_calmed_down_hearthlings_were"),
    };
    ui.label(lang::trf("ui.hud.goblin_war", &[format_args!("{gw}")]));
    if let Some((n, total)) = world.tribute_raid_progress(owner) {
        ui.label(lang::trf("ui.hud.sheiks_have_dispatched_boggles", &[format_args!("{n}"), format_args!("{total}")]));
    }
    ui.label(lang::trf("ui.hud.old_khan_orc_war", &[format_args!("{ow}")]));
    if let Some(b) = world.tribute_bulletin(owner) {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(GOLD, lang::resolve_text(&b.title));
            if ui.small_button(lang::tr("ui.bulletins.open_tribute")).clicked() {
                state.show_town_panel = false;
                state.open_bulletin(b, world, owner, actions);
                actions.clicked_ui = true;
            }
        });
    }
    let relations = match c.amberstone_progress.stage {
        0 => lang::tr("ui.hud.first_time"), 1 => lang::tr("ui.hud.transactions"), 10 => lang::tr("ui.hud.friends"), 20 => lang::tr("ui.hud.alliance"),
        30 => lang::tr("ui.hud.research_geology"), 40 => lang::tr("ui.hud.process_exchange"), _ => lang::tr("ui.hud.fight_together"),
    };
    ui.label(lang::trf("ui.hud.amber_stones_reputation", &[format_args!("{relations}"),
                        format_args!("{}", c.amberstone_progress.reputation),
                        format_args!("{am}")]));
    if c.amberstone == sh_sim::AmberstoneStage::Charging {
        ui.label(lang::trf("ui.hud.crystal_recharge_add_points_per", &[format_args!("{}", c.amberstone_progress.charge)]));
    }
    if c.amberstone == sh_sim::AmberstoneStage::Housing {
        if let Some(h) = world.amberstone_housing(owner) {
            ui.label(lang::trf("ui.hud.greco_empty_bed_charm", &[format_args!("{}", h.radius),
                format_args!("{}", h.beds.len()),
                format_args!("{}", h.required),
                format_args!("{:.1}", h.appeal),
                format_args!("{}", h.min_appeal)]));
            ui.horizontal_wrapped(|ui| {
                let locate = crate::ui_game_skin::skin_button(ui, tex, assets, lang::tr("ui.hud.positioning_sedentary_base"), Vec2::new(160.0, 32.0), false);
                if locate.on_hover_text(lang::tr("ui.hud.passenger_beds_beds_removed_removed")).clicked() {
                    actions.focus_pos = Some(h.pos);
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
                if !h.has_entry {
                    ui.colored_label(GOLD, lang::tr("ui.hud.relocations_near_camp"));
                } else if !h.unreachable.is_empty() {
                        let key = ui.id().with(("blocked_bed", h.pedestal));
                    let previous = ui.data(|d| d.get_temp::<u32>(key));
                    let next = h.unreachable.iter().position(|&(id, _)| Some(id) == previous)
                        .map_or(0, |index| (index + 1) % h.unreachable.len());
                    let label = lang::trf("ui.hud.we_re_gonna_have_locate", &[format_args!("{}", next + 1), format_args!("{}", h.unreachable.len())]);
                    if crate::ui_game_skin::skin_button(ui, tex, assets, &label, vec2(190.0, 32.0), false)
                        .on_hover_text(lang::tr("ui.hud.check_empty_beds_locks_stairs")).clicked() {
                        let (id, pos) = h.unreachable[next];
                        ui.data_mut(|d| d.insert_temp(key, id));
                        actions.focus_pos = Some(pos);
                        actions.select_target = Some(crate::ui::SelectedTarget::Furniture(id));
                        actions.clicked_ui = true;
                        actions.small_click = true;
                    }
                }
            });
        } else {
            ui.label(lang::tr("ui.hud.please_place_settlement_base_offered"));
        }
    }
    ui.label(lang::trf("ui.hud.final_corrupt_titan", &[format_args!("{tg}")]));
    if let Some(guard) = c.visits.dragon_guard.filter(|g| g.visible()) {
        use sh_sim::campaigns_visitors::DragonGuard;
        if guard.fighting() {
            let enemies = world.hostiles.iter().filter(|h| h.wave_id == guard.wave && h.hp > 0.0 && world.hostile_in_view(h)).count();
            ui.label(lang::trf("ui.hud.guard_dragon_king_s_visual", &[format_args!("{enemies}"), format_args!("{:.1}", guard.hours_left(world))]));
            let gate = guard.gate_hp.map_or_else(|| lang::tr("ui.hud.gate_broken").into(), |hp| lang::trf("ui.hud.gate", &[format_args!("{hp:.0}"), format_args!("{:.0}", DragonGuard::GATE_HEALTH)]));
            ui.label(lang::trf("ui.hud.dragon_king_please_protect_eggs", &[format_args!("{gate}"),
                format_args!("{:.0}", guard.king_hp),
                format_args!("{:.0}", DragonGuard::KING_HEALTH)]));
        } else {
            ui.label(lang::tr("ui.hud.they_re_clear_dragon_king"));
        }
        ui.horizontal_wrapped(|ui| {
            for (text, point) in [(lang::tr("ui.hud.positioning_gate"), guard.gate), (lang::tr("ui.hud.we_ll_locate_dragon_king"), guard.king), (lang::tr("ui.hud.we_ll_locate_copper_eggs"), guard.egg)] {
                if crate::ui_game_skin::skin_button(ui, tex, assets, text, Vec2::new(120.0, 32.0), false).clicked() {
                    actions.focus_pos = Some(glam::Vec3::from_array(point));
                    actions.clicked_ui = true;
                }
            }
        });
    }

    titan::draw(ui, tex, assets, world, owner, actions);
    if let Some(furniture_id) = world.titan_summoner(owner) {
        ui.add_space(6.0);
        if crate::ui_game_skin::skin_button(
            ui,
            tex,
            assets,
            if world.furniture.iter().any(|f| f.id == furniture_id && f.uri == sh_sim::campaigns_titan::GONG) {
                lang::tr("ui.hud.knocking_orcs_turn_calling_corruption")
            } else { lang::tr("ui.hud.call_corruption_titan_through_amber") },
            Vec2::new(340.0, 36.0),
            false,
        )
        .clicked()
        {
            actions.player_commands.push(PlayerCommand::SummonTitan { furniture_id });
            actions.clicked_ui = true;
        }
    }

    ui.add_space(10.0);
    let camps = world.known_enemy_camps();
    let count = camps.clone().count();
    ui.heading(lang::trf("ui.hud.enemy_s_camp_discovered", &[format_args!("{count}")]));
    if count == 0 {
        ui.weak(lang::tr("ui.hud.active_enemy_camp_found_yet"));
    }
    for camp in camps {
        let alive = world.visible_camp_guards(camp.id);
        ui.horizontal_wrapped(|ui| {
            let status = if camp.peaceful_truce { lang::tr("ui.hud.cease_fire") } else { lang::tr("ui.hud.hostile") };
            ui.label(lang::trf("ui.hud.visible_guard_hearthlings_reward_g", &[format_args!("{}", world.campaign_title(camp.owner, camp.name.clone())),
                    format_args!("{status}"),
                    format_args!("{alive}"),
                    format_args!("{}", camp.reward_gold)]));
            if ui.small_button(lang::tr("ui.hud.positioning_camera")).clicked() {
                actions.focus_pos = Some(world.camp_objective(camp).map_or_else(|| camp.center.into(),
                    |part| camp.prop_world_pos(&world.terrain, part)));
                actions.small_click = true;
            }
            if !camp.peaceful_truce {
                ui.menu_button(lang::tr("ui.hud.clear_camp"), |ui| {
                    let mut available = false;
                    for party in &town.parties {
                        if !world.citizens.iter().any(|c| c.owner == owner && c.party == Some(party.index) && !c.is_incapacitated()) {
                            continue;
                        }
                        available = true;
                        if ui.button(&party.name).clicked() {
                            actions.player_commands.push(PlayerCommand::AttackCamp {
                                party_idx: party.index, citizen_id: None, camp_id: camp.id,
                                part: world.camp_objective(camp).filter(|_| camp.kind == sh_sim::CampKind::UndeadCrypt),
                            });
                            actions.select_target = Some(crate::ui::SelectedTarget::Party(party.index));
                            actions.small_click = true;
                            ui.close_menu();
                        }
                    }
                    if !available { ui.weak(lang::tr("ui.hud.let_s_start_soldiers")); }
                });
            }
        });
    }
}
