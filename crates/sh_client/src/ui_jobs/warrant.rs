use sh_assets::i18n as lang;
use egui::{Align2, Color32, CursorIcon, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::promotion_pickup::{PromotionOption, PromotionStage};
use sh_sim::{Citizen, CitizenRace, GameWorld, JobId, PromotionRequest};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, control_font, script_font, skin_button_variant};
use crate::ui_hud::skin;

mod stamp;

const IMAGES: &str = "stonehearth/ui/game/promotion_tree/images";
const INK: Color32 = Color32::from_rgb(55, 51, 40);
const ERR_INK: Color32 = Color32::from_rgb(148, 22, 22);
const OK_INK: Color32 = Color32::from_rgb(28, 108, 44);
const INFO_INK: Color32 = Color32::from_rgb(24, 86, 128);

//读取本机语言包的委任状文字。
fn label(key: &str) -> String {
    t(&format!("stonehearth.ui.game.promotion_tree.{key}"))
}

//按最大宽度收敛字号，避免长中文职业名或居民姓名溢出卷轴。
fn fitted_font_size(
    ui: &Ui,
    text: &str,
    font: impl Fn(f32) -> FontId,
    max_w: f32,
    max_size: f32,
    min_size: f32,
) -> f32 {
    let limit = max_w.max(1.0);
    let measured = ui.painter().layout_no_wrap(text.to_owned(), font(max_size), INK).size().x;
    if measured <= limit {
        max_size
    } else {
        (max_size * (limit / measured)).clamp(min_size.min(max_size), max_size)
    }
}

//委任状只写年月日，英文日期按使用序数词。
fn date(world: &GameWorld) -> String {
    let date = &world.calendar;
    let mut day = date.day.to_string();
    if sh_assets::i18n::current_language().starts_with("en") {
        day.push_str(match date.day {
            11..=13 => "th",
            d if d % 10 == 1 => "st",
            d if d % 10 == 2 => "nd",
            d if d % 10 == 3 => "rd",
            _ => "th",
        });
    }
    let long = t("stonehearth.ui.game.calendar.date_format_long_ordinal")
        .replace("i18n(stonehearth:ui.game.calendar.month_format)", &t(&format!("stonehearth.ui.game.calendar.months.{}", date.month)))
        .replace("[str(date.year)]", &date.year.to_string())
        .replace("[str(ord_day)]", &day);
    label("text_2").replace("[str(date)]", &long)
}

//查找本城已解锁且可产出目标职业信物的工坊配方。
fn find_talisman_recipe(world: &GameWorld, c: &Citizen, job: JobId) -> Option<(JobId, String, String)> {
    let tool = world.job_definition(c.owner, job)?.talisman_resource?;
    JobId::crafters(&world.resources).find_map(|crafter| {
        world.workshop_recipes(c.owner, crafter).find(|rec| {
            rec.produces.iter().any(|&(kind, _)| kind == tool)
        }).map(|rec| (rec.job, rec.id.clone(), rec.name.clone()))
    })
}

//浅色纸张上的小字直接使用深色墨水，避免黑色描边填满汉字笔画。
fn paint_status_bar(ui: &Ui, rect: Rect, text: &str, fill: Color32, border: Color32, fg: Color32) {
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, fill);
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    let size = fitted_font_size(ui, text, control_font, rect.width() - 12.0, 14.0, 11.0);
    painter.text(rect.center(), Align2::CENTER_CENTER, text, control_font(size), fg);
}

//说明文字按滚动区的实际宽度换行，滚动条宽度由界面库扣除。
fn note(ui: &mut Ui, text: impl Into<String>, color: Color32) {
    ui.add(egui::Label::new(RichText::new(text).size(14.0).color(color)).wrap());
}

//正文、署名和日期顺排，较长的居民名缩小后仍可折行。
fn inscription(ui: &mut Ui, world: &GameWorld, c: &Citizen, compact: bool) {
    note(ui, label("text_1"), INK);
    let max_size = if compact { 23.0 } else { 30.0 };
    let size = fitted_font_size(ui, &c.name, script_font, ui.available_width() - 8.0, max_size, 17.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Label::new(RichText::new(&c.name).font(script_font(size)).color(INK)).wrap());
        note(ui, date(world), INK);
    });
}

//委任和等候补货都能直接打开制作信物的配方。
fn open_recipe(state: &mut UiState, actions: &mut UiActions, crafter: JobId, recipe_id: String) {
    state.show_citizens_panel = false;
    state.open_workshop(crafter, Some(recipe_id));
    actions.opened_menu = true;
}

//当前职业、条件不足和可盖章时分别显示对应委任状与明确操作提示。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, paper: Rect,
    world: &GameWorld, c: &Citizen, option: &PromotionOption,
    state: &mut UiState, actions: &mut UiActions) -> bool {
    let now = ui.input(|i| i.time);
    let anim = state.promotion_stamp_anim.filter(|(id, _, _)| *id == c.id);
    let elapsed = anim.map_or(0.0, |(_, _, start)| (now - start) as f32);
    if elapsed >= 1.08 { return true; }
    if anim.is_some() { ui.ctx().request_repaint(); }
    let job = anim.map_or(state.promotion_selected_job, |(_, j, _)| j);
    let current = job == c.job && anim.is_none();
    let stage = c.promotion_stage(job);
    let in_progress = stage.is_some();
    let enabled = anim.is_some() || (!current && !in_progress && option.reason.is_none());
    let def = world.job_definition(c.owner, job);
    let name = world.job_display_name(c.owner, job);
    let tool_id = def.and_then(|d| d.talisman_resource);
    let tool_name = tool_id.map(|id| world.resources.get(id).display_name.as_str());
    let eligible = c.race != CitizenRace::Construct
        && c.allows_job(job, &world.resources)
        && !c.is_incapacitated()
        && def.is_some_and(|d| d.display_order > 0)
        && !world.on_expedition(c);
    let missing_tool = eligible && job != JobId::Worker && tool_id.is_some() && !option.has_tool();
    let busy_tools = if missing_tool && !in_progress && !current {
        tool_id.map_or(0, |id| world.undeployed_units(c.owner, id))
    } else { 0 };
    let unmet = world.promotion_requirement(c, job)
        .filter(|rule| eligible && rule.parent != JobId::Worker && !rule.met());
    let parent_unmet = unmet.is_some();

    skin::picture(ui, tex, assets, &format!("{IMAGES}/scroll.png"), paper);

    let inset_x = (paper.width() * 0.075).clamp(18.0, 24.0);
    let inner_left = paper.left() + inset_x;
    let inner_right = paper.right() - inset_x;
    let inner_w = (inner_right - inner_left).max(120.0);
    let bottom_y = paper.bottom() - 16.0;

    let title = label("promotion_title").replace("[str(job_name)]", name);
    let title_color = if enabled { Color32::from_rgb(255, 192, 0) } else { Color32::from_gray(152) };
    let title_rect = Rect::from_min_size(pos2(inner_left, paper.top() + 18.0), vec2(inner_w, 34.0));
    if skin::fitted_caption(ui, title_rect, Align2::CENTER_CENTER, &title, 26.0, 14.0, title_color) {
        ui.interact(title_rect, ui.id().with(("warrant_title", c.id, job)), Sense::hover())
            .on_hover_text(&title);
    }

    let status_rect = Rect::from_min_size(pos2(inner_left, title_rect.bottom() + 4.0), vec2(inner_w, 24.0));
    let (status_text, status_fill, status_border, status_fg) = if anim.is_some() {
        (lang::tr("ui.jobs.s_being_stamped_approval"), Color32::from_rgba_unmultiplied(242, 212, 128, 170), Color32::from_rgb(176, 130, 34), INK)
    } else if state.promotion_error.is_some() {
        (lang::tr("ui.jobs.mandate_failed"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if let Some(stage) = stage {
        let status = match stage {
            PromotionStage::Waiting if option.waiting_level => lang::tr("ui.jobs.waiting_level_title"),
            PromotionStage::Waiting => lang::tr("ui.jobs.appointed_awaiting_receipt_tokens"),
            PromotionStage::Collecting => lang::tr("ui.jobs.i_m_my_way_get"),
            PromotionStage::Changing => lang::tr("ui.jobs.transfer_ceremony_under_way"),
        };
        (status, Color32::from_rgba_unmultiplied(186, 218, 232, 170), INFO_INK, INFO_INK)
    } else if current {
        (lang::tr("ui.jobs.current_occupation_3"), Color32::from_rgba_unmultiplied(192, 224, 186, 170), OK_INK, OK_INK)
    } else if enabled && option.tools == 0 && option.in_transit > 0 {
        (lang::tr("ui.jobs.s_way_have_advance"), Color32::from_rgba_unmultiplied(192, 224, 186, 185), OK_INK, OK_INK)
    } else if enabled {
        (lang::tr("ui.jobs.condition_fulfilled_transfer_may_authorized"), Color32::from_rgba_unmultiplied(192, 224, 186, 185), OK_INK, OK_INK)
    } else if option.can_reserve {
        (lang::tr("ui.jobs.reserve_available"), Color32::from_rgba_unmultiplied(186, 218, 232, 170), INFO_INK, INFO_INK)
    } else if missing_tool && busy_tools > 0 && parent_unmet {
        (lang::tr("ui.jobs.missing_pre_grade_letters_available"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool && busy_tools > 0 {
        (lang::tr("ui.jobs.organisation_available_time_being"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool && parent_unmet {
        (lang::tr("ui.jobs.lack_pre_grades_transfers"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool {
        (lang::tr("ui.jobs.lack_conversions_make_acquire_first"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else {
        (lang::tr("ui.jobs.transfer_conditions_met_time_being"), Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    };
    paint_status_bar(ui, status_rect, status_text, status_fill, status_border, status_fg);

    let recipe = if !enabled && !current && missing_tool && (!in_progress || stage == Some(PromotionStage::Waiting)) {
        find_talisman_recipe(world, c, job)
    } else {
        None
    };
    let content_top = status_rect.bottom() + 6.0;
    let avail_h = bottom_y - content_top;
    let footer_h = if enabled {
        (avail_h - 166.0).clamp(106.0, 226.0)
    } else if option.can_reserve {
        if recipe.is_some() { 84.0 } else { 40.0 }
    } else if in_progress || recipe.is_some() {
        40.0
    } else {
        0.0
    };
    let footer = Rect::from_min_size(pos2(inner_left, bottom_y - footer_h), vec2(inner_w, footer_h));
    let body = Rect::from_min_max(pos2(inner_left, content_top), pos2(inner_right, footer.top() - 6.0));
    let mut close = false;

    //只固定操作区，卷轴内文共用一个滚动区，避免两处独立裁切。
    skin::region(ui, body, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("warrant", c.id, job, enabled, in_progress))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = if body.height() < 130.0 { 1.0 } else { 3.0 };
                if let Some(error) = &state.promotion_error {
                    note(ui, lang::trf("ui.jobs.previous_appointment_failed", &[format_args!("{error}")]), ERR_INK);
                }
                if current {
                    note(ui, label("text_current"), INK);
                    ui.add_space(8.0);
                    note(ui, lang::tr("ui.jobs.click_left_occupational_tree_select"), INK);
                    return;
                }
                inscription(ui, world, c, body.height() < 180.0);
                if anim.is_some() { return; }
                if enabled {
                    let message = match tool_name {
                        Some(tool) if option.tools == 0 => lang::trf("ui.jobs.way_copies_received_after_delivery", &[format_args!("{tool}"), format_args!("{}", option.in_transit)]),
                        Some(tool) => lang::trf("ui.jobs.receivable_2", &[format_args!("{tool}"), format_args!("{}", option.tools)]),
                        None => lang::tr("ui.jobs.don_t_need_token_click").to_owned(),
                    };
                    note(ui, message, OK_INK);
                } else if let Some(stage) = stage {
                    let message = match stage {
                        PromotionStage::Waiting => super::promotion::waiting_note(option),
                        PromotionStage::Collecting => lang::tr("ui.jobs.when_withdraw_will_release_appointment"),
                        PromotionStage::Changing => lang::tr("ui.jobs.withdraw_before_change"),
                    };
                    note(ui, message, INFO_INK);
                    if let Some((crafter, recipe_id, name)) = &recipe
                        && ui.link(lang::trf("ui.jobs.go_factory", &[format_args!("{name}")])).clicked() {
                        open_recipe(state, actions, *crafter, recipe_id.clone());
                        close = true;
                    }
                } else {
                    if let Some(rule) = unmet {
                        let parent = world.job_display_name(c.owner, rule.parent);
                        note(ui, lang::trf("ui.jobs.yes_level_current_levels", &[format_args!("{parent}"), format_args!("{}", rule.required), format_args!("{}", rule.reached)]), ERR_INK);
                    }
                    if missing_tool && let Some(tool) = tool_name {
                        let message = if busy_tools > 0 {
                            lang::trf("ui.jobs.s_one_town_items_available", &[format_args!("{busy_tools}"), format_args!("{tool}")])
                        } else if recipe.is_some() {
                            lang::trf("ui.jobs.missing_inventory", &[format_args!("{tool}")])
                        } else {
                            lang::trf("ui.jobs.missing_unlocked_formulation_yet_available", &[format_args!("{tool}")])
                        };
                        note(ui, message, ERR_INK);
                    } else if !parent_unmet && let Some(error) = &option.reason
                        && state.promotion_error.as_ref() != Some(error) {
                        note(ui, error, ERR_INK);
                    }
                    if !option.can_reserve { stamp::denied(ui, tex, assets); }
                }
            });
    });

    if !enabled {
        if in_progress || recipe.is_some() || option.can_reserve {
            skin::region(ui, footer, |ui| {
                ui.vertical_centered(|ui| {
                    let size = vec2(inner_w.min(228.0), 38.0);
                    if option.can_reserve && skin_button_variant(ui, tex, assets, lang::tr("ui.jobs.reserve_promotion"),
                        size, SkinButtonStyle::Blue).on_hover_text(super::promotion::waiting_note(option)).clicked() {
                        actions.promote_citizen = Some((c.id, PromotionRequest::Appoint(job)));
                        state.promotion_error = None;
                        close = true;
                    }
                    if in_progress {
                        if skin_button_variant(ui, tex, assets, lang::tr("ui.jobs.withdrawal_appointment"), size, SkinButtonStyle::Warn).clicked() {
                            actions.promote_citizen = Some((c.id, PromotionRequest::Withdraw(job)));
                            state.promotion_error = None;
                            close = true;
                        }
                    } else if let Some((crafter, recipe_id, recipe_name)) = recipe {
                        let workshop = world.job_display_name(c.owner, crafter);
                        let button = lang::trf("ui.jobs.go_ahead_workshop_production", &[format_args!("{workshop}")]);
                        if skin_button_variant(ui, tex, assets, &button, size, SkinButtonStyle::Gold)
                            .on_hover_text(lang::trf("ui.jobs.open_workshop_location_recipe", &[format_args!("{workshop}"), format_args!("{recipe_name}")])).clicked() {
                            open_recipe(state, actions, crafter, recipe_id);
                            close = true;
                        }
                    }
                });
            });
        }
        return close;
    }

    let approve_tip = lang::trf("ui.jobs.click_approval_will_transferred", &[format_args!("{}", c.name), format_args!("{}", name)]);
    let (target, hit) = stamp::approval(ui, tex, assets, footer, elapsed);
    let click_rect = hit.union(target).intersect(footer);
    if anim.is_none() {
        if job == JobId::Carpenter && crate::ui_tutorial::step(world) == sh_sim::tutorial::IntroTutorial::Carpenter {
            crate::ui_tutorial::highlight(ui, hit, lang::tr("ui.jobs.click_stamp_approve_transfer"), lang::tr("ui.jobs.hearthlings_will_collect_carpenter_saws"), 0.0);
        }
        let stamp_resp = ui
            .interact(click_rect, ui.id().with(("approve_stamper", c.id, job)), Sense::click())
            .on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text(&approve_tip);
        if stamp_resp.hovered() {
            ui.painter().rect_stroke(
                target.shrink2(vec2(1.0, 2.0)),
                2.0,
                Stroke::new(2.0_f32, Color32::from_rgb(218, 162, 32)),
                StrokeKind::Inside,
            );
        }
        if stamp_resp.clicked() {
            state.promotion_error = None;
            state.promotion_stamp_anim = Some((c.id, job, now));
            actions.promote_citizen = Some((c.id, PromotionRequest::Appoint(job)));
            actions.play_prom_stamp = true;
        }
    }
    false
}
