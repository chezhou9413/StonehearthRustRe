use sh_assets::i18n as lang;
pub(crate) mod perks;
mod promotion;
mod warrant;
pub use promotion::draw_promotion_tree_modal;
mod roster;
pub(crate) use roster::personal_orders;

use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenRace, GameWorld, OutfitStyle};

use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_character_sheet::{trait_rows, trait_tooltip};
use crate::ui_game_skin::{
    VanillaBarStyle, WindowPosition, game_window, skin_button, vanilla_progress_bar,
};
use crate::ui_hud::skin;
use crate::ui_shell_kit::ui_icon_contain;

//居民名册左栏显示当前居民，右侧表格把姓名、三项能力和工作开关排在同一行。
pub fn draw_original_citizens_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    owner: sh_sim::PlayerId,
    selected: Option<SelectedTarget>,
    state: &mut UiState,
    actions: &mut UiActions,
) {
    if !state.show_citizens_panel {
        return;
    }
    let chosen = selected
        .and_then(|target| match target {
            SelectedTarget::Citizen(id) => world.citizens.iter().find(|c| c.id == id && c.owner == owner && c.race != CitizenRace::Construct),
            _ => None,
        })
        .or_else(|| world.citizens.iter().find(|c| c.owner == owner && c.race != CitizenRace::Construct));
    let teach = crate::ui_tutorial::step(world) == sh_sim::tutorial::IntroTutorial::Carpenter
        && state.promotion_citizen_id.is_none();
    let picked = matches!(selected, Some(SelectedTarget::Citizen(id)) if chosen.is_some_and(|c| c.id == id));
    let mut open = true;
    game_window(
        ctx,
        tex,
        assets,
        "stonehearth_citizens_manager",
        &sh_assets::i18n::t("ui.dock.citizens"),
        Vec2::new(1420.0, 820.0),
        WindowPosition::CenteredDrag,
        &mut open,
        |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let info = Rect::from_min_size(body.min, egui::vec2(252.0, body.height()));
            let table = Rect::from_min_max(info.right_top() + egui::vec2(10.0, 0.0), body.max);
            let heading = Rect::from_min_size(info.min, egui::vec2(info.width(), 46.0));
            skin::caption(ui, heading, Align2::CENTER_CENTER, lang::tr("ui.jobs.details_population"), 22.0, Color32::WHITE);
            let info = Rect::from_min_max(heading.left_bottom(), info.max);
            skin::well(ui, tex, assets, info);
            if teach && !picked {
                crate::ui_tutorial::highlight(ui, table, lang::tr("ui.jobs.choose_resident_appoint"), lang::tr("ui.jobs.click_resident_s_name_line"), 80.0);
            }
            if let Some(c) = chosen {
                skin::region(ui, info.shrink(8.0), |ui| {
                    egui::ScrollArea::vertical().id_salt("resident_details").show(ui, |ui| {
                        ui.vertical_centered(|ui| {
                            if let Some(portrait) = tex.get_or_render_member_portrait(ctx, assets, c.race, c.outfit_style, c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard")) {
                                ui_icon_contain(ui, &portrait, Vec2::splat(128.0));
                            }
                            ui.heading(&c.name);
                            ui.label(lang::trf("ui.jobs.levels", &[format_args!("{}", world.job_label(c)), format_args!("{}", c.job_level)]));
                            if let Some(icon) = tex.get_or_load_icon(ctx, assets, world.job_icon(c)) {
                                ui_icon_contain(ui, &icon, Vec2::splat(45.0));
                            }
                            let target = c.xp_to_next_level(&world.resources);
                            let maxed = !world.job_can_level(c);
                            let xp = c.job_xp / target as f32;
                            let label = if world.job_definition(c.owner, c.job).is_some_and(|d| d.no_levels) { lang::tr("ui.jobs.level").to_owned() }
                                else if maxed { lang::tr("ui.jobs.full").to_owned() } else { lang::trf("ui.jobs.experience", &[format_args!("{}", c.job_xp.floor() as u32), format_args!("{target}")]) };
                            vanilla_progress_bar(
                                ui,
                                tex,
                                assets,
                                Vec2::new(ui.available_width().min(196.0), 20.0),
                                if maxed { 1.0 } else { xp.clamp(0.0, 1.0) },
                                VanillaBarStyle::Exp,
                                Some(&label),
                            );
                            let mut traits = trait_rows(&c.traits, &c.extra_traits, assets).peekable();
                            if traits.peek().is_some() {
                                ui.horizontal_wrapped(|ui| {
                                    ui.spacing_mut().item_spacing.x = 4.0;
                                    for (name, description, path) in traits {
                                        let response = if let Some(img) = path.and_then(|p| tex.get_or_load_icon(ctx, assets, p)) {
                                            let (r, resp) = ui.allocate_exact_size(egui::vec2(60.0, 40.0), Sense::hover());
                                            skin::icon(ui, &img, r, Color32::WHITE);
                                            resp
                                        } else {
                                            ui.label(name)
                                        };
                                        trait_tooltip(response, &c.name, name, description);
                                    }
                                });
                            }
                            let promote = skin_button(ui, tex, assets, lang::tr("ui.jobs.change_profession"),
                                egui::vec2(ui.available_width().min(200.0), 40.0), false);
                            if teach && picked && state.tutorial_stats_seen {
                                crate::ui_tutorial::highlight(ui, promote.rect, lang::tr("ui.jobs.click_change_career"), lang::tr("ui.jobs.choose_new_occupation_resident"), 0.0);
                            }
                            if promote.clicked() {
                                state.promotion_citizen_id = Some(c.id);
                                state.promotion_selected_job = c.pending_promotion().unwrap_or(c.job);
                                state.promotion_error = None;
                                state.promotion_stamp_anim = None;
                                actions.play_prom_scroll_open = true;
                            }
                            if skin_button(
                                ui,
                                tex,
                                assets,
                                lang::tr("ui.jobs.role_details_card"),
                                egui::vec2(ui.available_width().min(200.0), 34.0),
                                false,
                            )
                            .clicked()
                            {
                                state.character_sheet_citizen_id = Some(c.id);
                                actions.opened_menu = true;
                            }
                            if world.players.len() > 1 {
                                let response = skin_button(ui, tex, assets, lang::tr("ui.jobs.change_employment"), egui::vec2(200.0, 38.0), false);
                                roster::choose_player(ui, tex, assets, world, owner, Some(c), response, actions);
                            }
                            draw_appearance(ui, tex, assets, c, actions);
                            ui.label(c.status_text(&world.resources));
                        });
                    });
                });
            }
            skin::region(ui, table, |ui| {
                roster::draw(ui, tex, assets, world, owner, chosen, teach && picked, state, actions);
            });
        },
    );
    if !open {
        state.show_citizens_panel = false;
        actions.play_jobs_close = true;
    }
}

//外观选项附在所选居民资料内，工作表格仍按职业与任务排列。
fn draw_appearance(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    c: &Citizen,
    actions: &mut UiActions,
) {
    for (outfit, label) in [(false, c.race.label(&assets.vanilla)), (true, c.outfit_style.label())] {
        let response = skin_button(
            ui,
            tex,
            assets,
            label,
            egui::vec2(ui.available_width().min(152.0), 36.0),
            false,
        );
        let id = response.id.with("appearance");
        if response.clicked() {
            ui.memory_mut(|m| m.toggle_popup(id));
        }
        egui::popup_below_widget(ui, id, &response, egui::PopupCloseBehavior::CloseOnClick, |ui| {
            egui::ScrollArea::vertical().max_height(290.0).show(ui, |ui| {
                let size = egui::vec2(140.0, 34.0);
                if outfit {
                    for choice in OutfitStyle::ALL {
                        // 禁止免费点击切冬装绕过织布机御寒服装系统
                        if matches!(choice, OutfitStyle::Winter | OutfitStyle::Northern) && c.outfit_style != choice {
                            continue;
                        }
                        if skin_button(ui, tex, assets, choice.label(), size, c.outfit_style == choice).clicked() {
                            actions.set_citizen_outfit = Some((c.id, choice));
                            actions.small_click = true;
                        }
                    }
                } else {
                    for choice in assets.vanilla.races.choices() {
                        if skin_button(ui, tex, assets, choice.label(&assets.vanilla), size, c.race == choice).clicked() {
                            actions.set_citizen_race = Some((c.id, choice));
                            actions.small_click = true;
                        }
                    }
                }
            });
        });
    }
}
