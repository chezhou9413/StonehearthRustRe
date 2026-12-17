use egui::{Align2, Color32, CursorIcon, FontId, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::promotion_pickup::PromotionStage;
use sh_sim::{Citizen, CitizenRace, GameWorld, JobId, PromotionRequest};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, control_font, script_font, skin_button_variant};
use crate::ui_hud::skin;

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

//委任状只写年月日，英文日期按原版使用序数词。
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
            rec.produces.iter().any(|&(kind, qty)| kind == tool && qty > 0)
                || (rec.produces.is_empty() && rec.talisman_job == Some(job))
        }).map(|rec| (rec.job, rec.id.clone(), rec.name.clone()))
    })
}

//读取前置职业等级要求与当前进度，供委任状展示清晰缺口。
fn parent_status(world: &GameWorld, c: &Citizen, job: JobId) -> Option<(String, u8, u8, bool)> {
    let rule = world.promotion_requirement(c, job)?;
    if rule.parent == JobId::Worker { return None; }
    let parent_def = world.job_definition(c.owner, rule.parent)?;
    Some((parent_def.display_name.clone(), rule.required, rule.reached, rule.met()))
}

//绘制卷轴顶部的单行状态条，超宽时先缩字再按字符省略并返回是否截断。
fn paint_status_bar(ui: &Ui, rect: Rect, text: &str, fill: Color32, border: Color32, fg: Color32) -> bool {
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(rect, 3.0, fill);
    painter.rect_stroke(rect, 3.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    skin::fitted_caption(ui, rect.shrink2(vec2(6.0, 0.0)), Align2::CENTER_CENTER, text, 13.5, 10.5, fg)
}

//拒批印迹作为水印居中绘制在说明区后方并严格裁剪，不遮挡按钮或卷轴正文。
fn denied(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect) {
    if !area.is_positive() {
        return;
    }
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let center = area.center();
    let angle = -12.0_f32.to_radians();
    let rotate = egui::emath::Rot2::from_angle(angle);
    let tint = Color32::from_rgba_unmultiplied(165, 138, 92, 115);
    let wrap_w = (area.width() - 28.0).clamp(110.0, 232.0);
    let text = painter.layout(label("denied"), control_font(24.0), tint, wrap_w);
    let size = vec2(
        (area.width() - 10.0).clamp(80.0, 264.0),
        (text.size().y + 20.0).clamp(40.0, (area.height() - 8.0).max(40.0)),
    );
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/approved_stamp.png")) {
        let mut mesh = egui::Mesh::with_texture(img.id());
        mesh.add_rect_with_uv(
            Rect::from_center_size(center, size),
            Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)),
            Color32::from_white_alpha(96),
        );
        for v in &mut mesh.vertices {
            v.pos = center + rotate * (v.pos - center);
        }
        painter.add(mesh);
    }
    let origin = center - rotate * (text.size() * 0.5);
    painter.add(egui::epaint::TextShape::new(origin, text, tint).with_angle(angle));
}

//印章按可用高度等比缩放并相对批准框落印，避免在窄屏或矮屏覆盖卷轴正文。
fn stamper(
    ui: &Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    target: Rect,
    clip: Rect,
    scale: f32,
    elapsed: f32,
) -> Rect {
    let ease = |t: f32| 0.5 - 0.5 * (std::f32::consts::PI * t.clamp(0.0, 1.0)).cos();
    let stamp_size = vec2(174.0, 168.0) * scale;
    let bottom = (58.0 - 50.0 * ease(elapsed / 0.13) + 150.0 * ease((elapsed - 0.33) / 0.15)) * scale;
    let stamp = Rect::from_center_size(
        target.center_bottom() - vec2(0.0, bottom + stamp_size.y * 0.5),
        stamp_size,
    );
    let painter = ui.painter().with_clip_rect(clip.intersect(ui.clip_rect()));
    if let Some(img) = tex.get_or_load_icon(ui.ctx(), assets, &format!("{IMAGES}/approve_stamper.png")) {
        painter.image(img.id(), stamp, Rect::from_min_max(Pos2::ZERO, pos2(1.0, 1.0)), Color32::WHITE);
    }
    let max_text_w = (stamp.width() - 26.0 * scale).max(40.0);
    for (key, y, base_size) in [("stamper_top_text", 33.0, 15.0), ("stamper_bottom_text", 15.0, 21.0)] {
        let text = label(key);
        let size = fitted_font_size(ui, &text, control_font, max_text_w, base_size * scale, 10.5);
        let at = stamp.center_bottom() - vec2(0.0, y * scale);
        painter.text(at + vec2(0.0, 1.0), Align2::CENTER_CENTER, &text, control_font(size), Color32::from_rgb(128, 119, 93));
        painter.text(at, Align2::CENTER_CENTER, &text, control_font(size), INK);
    }
    stamp
}

//绘制卷轴上的居民姓名与委任日期，失败提示置顶以免在短窗口下被滚出可视区。
fn draw_warrant_body(
    ui: &mut Ui,
    world: &GameWorld,
    c: &Citizen,
    job: JobId,
    body_rect: Rect,
    current: bool,
    extra_line: Option<(&str, Color32, bool)>,
) {
    skin::region(ui, body_rect, |ui| {
        egui::ScrollArea::vertical()
            .id_salt(("warrant_body", c.id, job))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width((body_rect.width() - 14.0).max(80.0));
                if let Some((note, color, true)) = extra_line {
                    ui.add(egui::Label::new(RichText::new(note).size(13.5).strong().color(color)).wrap());
                    ui.add_space(4.0);
                }
                let key = if current { "text_current" } else { "text_1" };
                ui.add(egui::Label::new(RichText::new(label(key)).size(15.0).color(INK)).wrap());
                if !current {
                    ui.add_space(2.0);
                    let name_size = fitted_font_size(ui, &c.name, script_font, body_rect.width() - 20.0, 32.0, 18.0);
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Label::new(RichText::new(&c.name).font(script_font(name_size)).color(INK).strong()).truncate())
                            .on_hover_text(&c.name);
                        ui.add(egui::Label::new(RichText::new(date(world)).size(14.0).color(INK)).wrap());
                    });
                }
                if let Some((note, color, false)) = extra_line {
                    ui.add_space(4.0);
                    ui.add(egui::Label::new(RichText::new(note).size(13.5).color(color)).wrap());
                }
            });
    });
}

//当前职业、条件不足和可盖章时分别显示对应委任状与明确操作提示。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, paper: Rect,
    world: &GameWorld, c: &Citizen, option: &sh_sim::promotion_pickup::PromotionOption,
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
        && c.allows_job(job)
        && !c.is_incapacitated()
        && def.is_some_and(|d| d.display_order > 0)
        && !world.on_expedition(c);
    let missing_tool = eligible && job != JobId::Worker && tool_id.is_some() && !option.has_tool();
    let busy_tools = if missing_tool && !in_progress && !current {
        tool_id.map_or(0, |id| world.undeployed_units(c.owner, id))
    } else { 0 };
    let parent = parent_status(world, c, job);
    let parent_unmet = eligible && parent.as_ref().is_some_and(|(_, _, _, met)| !*met);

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
        ("正在盖章批准…", Color32::from_rgba_unmultiplied(242, 212, 128, 170), Color32::from_rgb(176, 130, 34), INK)
    } else if let Some(error) = state.promotion_error.as_deref() {
        (error, Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if let Some(stage) = stage {
        let status = match stage {
            PromotionStage::Waiting => "已委任，等候领取信物",
            PromotionStage::Collecting => "正在前往领取转职信物",
            PromotionStage::Changing => "正在执行转职仪式",
        };
        (status, Color32::from_rgba_unmultiplied(186, 218, 232, 170), INFO_INK, INFO_INK)
    } else if current {
        ("当前在任职业", Color32::from_rgba_unmultiplied(192, 224, 186, 170), OK_INK, OK_INK)
    } else if enabled && option.tools == 0 && option.in_transit > 0 {
        ("信物在途，可提前委任", Color32::from_rgba_unmultiplied(192, 224, 186, 185), OK_INK, OK_INK)
    } else if enabled {
        ("条件已满足 · 可批准转职", Color32::from_rgba_unmultiplied(192, 224, 186, 185), OK_INK, OK_INK)
    } else if missing_tool && busy_tools > 0 && parent_unmet {
        ("缺少前置等级 · 信物暂不可领取", Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool && busy_tools > 0 {
        ("已有信物 · 暂不可领取", Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool && parent_unmet {
        ("缺少前置等级与转职信物", Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else if missing_tool {
        ("缺少转职信物 · 需先制作或获取", Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    } else {
        ("暂未满足转职条件", Color32::from_rgba_unmultiplied(234, 194, 184, 185), ERR_INK, ERR_INK)
    };
    let status_clipped = paint_status_bar(ui, status_rect, status_text, status_fill, status_border, status_fg);
    if status_clipped {
        ui.interact(status_rect, ui.id().with(("warrant_status", c.id, job)), Sense::hover())
            .on_hover_text(status_text);
    }

    let content_top = status_rect.bottom() + 6.0;
    let avail_h = (bottom_y - content_top).max(120.0);

    if current {
        let hint_h = 56.0_f32.min(avail_h * 0.35);
        let body_rect = Rect::from_min_max(
            pos2(inner_left, content_top),
            pos2(inner_right, (bottom_y - hint_h - 8.0).max(content_top + 60.0)),
        );
        draw_warrant_body(ui, world, c, job, body_rect, true, None);
        let hint_rect = Rect::from_min_max(pos2(inner_left, body_rect.bottom() + 8.0), pos2(inner_right, bottom_y));
        ui.painter().rect_filled(hint_rect, 3.0, Color32::from_rgba_unmultiplied(212, 196, 158, 150));
        ui.painter().rect_stroke(hint_rect, 3.0, Stroke::new(1.0_f32, Color32::from_rgb(166, 144, 102)), StrokeKind::Inside);
        skin::region(ui, hint_rect.shrink2(vec2(8.0, 6.0)), |ui| {
            ui.add(egui::Label::new(
                RichText::new("点击左侧职业树中的其他职业即可查看要求并切换委任状。").size(13.5).color(INK),
            ).wrap());
        });
        return false;
    }

    if !enabled {
        let mut close = false;
        let recipe = if missing_tool && (!in_progress || stage == Some(PromotionStage::Waiting)) {
            find_talisman_recipe(world, c, job)
        } else {
            None
        };
        let action_h = if in_progress || recipe.is_some() { 44.0 } else { 0.0 };
        let action_gap = if action_h > 0.0 { 6.0 } else { 0.0 };
        let reason_limit = bottom_y - action_h - action_gap;
        let max_body_h = (reason_limit - content_top - 6.0 - 56.0).max(48.0);
        let body_h = (avail_h * 0.32).clamp(48.0, 122.0).min(max_body_h);
        let body_rect = Rect::from_min_size(pos2(inner_left, content_top), vec2(inner_w, body_h));
        draw_warrant_body(ui, world, c, job, body_rect, false, None);

        let reason_top = body_rect.bottom() + 6.0;
        let reason_bottom = reason_limit.max(reason_top + 16.0);
        let reason_rect = Rect::from_min_max(pos2(inner_left, reason_top), pos2(inner_right, reason_bottom));
        if !in_progress { denied(ui, tex, assets, reason_rect); }
        skin::region(ui, reason_rect.shrink2(vec2(4.0, 4.0)), |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("warrant_denied_reason", c.id, job))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_max_width((reason_rect.width() - 18.0).max(80.0));
                    if let Some(stage) = stage {
                        let note = match stage {
                            PromotionStage::Waiting => super::promotion::waiting_note(option),
                            PromotionStage::Collecting => "居民正在领取信物。撤回后会释放预约，保留原职业。",
                            PromotionStage::Changing => "居民已领取信物。换装前可以撤回，信物会放回居民脚边。",
                        };
                        ui.add(egui::Label::new(RichText::new(note).size(14.0).color(INFO_INK)).wrap());
                        if let Some((crafter, recipe_id, name)) = &recipe
                            && ui.link(format!("前往工坊制作「{name}」")).clicked() {
                            state.show_citizens_panel = false;
                            state.open_workshop(*crafter, Some(recipe_id.clone()));
                            actions.opened_menu = true;
                            close = true;
                        }
                    } else if let Some(error) = option.reason.as_ref().or(state.promotion_error.as_ref()) {
                        ui.add(egui::Label::new(RichText::new(error).size(14.5).strong().color(ERR_INK)).wrap());
                    }
                    if eligible && let Some((parent_name, req, reached, false)) = &parent {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(
                            RichText::new(format!("• 前置职业：需「{parent_name}」达到 {req} 级（当前 {reached} 级）"))
                                .size(13.5).color(ERR_INK),
                        ).wrap());
                    }
                    if missing_tool && !in_progress && let Some(t_name) = tool_name {
                        ui.add_space(4.0);
                        let tool_tip = if busy_tools > 0 {
                            if let Some((crafter, _, r_name)) = &recipe {
                                let crafter_name = world.job_display_name(c.owner, *crafter);
                                format!("本城有 {busy_tools} 件「{t_name}」，目前都不可领取。可查看库存，或前往{crafter_name}工坊制作「{r_name}」。")
                            } else {
                                format!("本城有 {busy_tools} 件「{t_name}」，目前都不可领取。可在城镇库存查看去向。")
                            }
                        } else if let Some((crafter, _, r_name)) = &recipe {
                            let crafter_name = world.job_display_name(c.owner, *crafter);
                            format!("• 缺少信物：「{t_name}」（库存 0），可点击下方按钮前往{crafter_name}工坊制作「{r_name}」。")
                        } else {
                            format!("• 缺少信物：「{t_name}」（库存 0），当前暂无已解锁制作配方，请先培养对应工匠或通过贸易获取。")
                        };
                        ui.add(egui::Label::new(RichText::new(tool_tip).size(13.5).color(ERR_INK)).wrap());
                    }
                });
        });

        if in_progress {
            let area = Rect::from_min_max(pos2(inner_left, bottom_y - 40.0), pos2(inner_right, bottom_y));
            skin::region(ui, area, |ui| {
                ui.vertical_centered(|ui| {
                    if skin_button_variant(ui, tex, assets, "撤回委任", vec2(inner_w.min(228.0), 38.0),
                        SkinButtonStyle::Warn).clicked() {
                        actions.promote_citizen = Some((c.id, PromotionRequest::Withdraw(job)));
                        state.promotion_error = None;
                        close = true;
                    }
                });
            });
        } else if let Some((crafter, recipe_id, recipe_name)) = recipe {
            let area = Rect::from_min_max(pos2(inner_left, bottom_y - 40.0), pos2(inner_right, bottom_y));
            skin::region(ui, area, |ui| {
                ui.vertical_centered(|ui| {
                    let crafter_name = world.job_display_name(c.owner, crafter);
                    let btn_label = format!("前往{crafter_name}工坊制作");
                    let btn = skin_button_variant(
                        ui,
                        tex,
                        assets,
                        &btn_label,
                        vec2(inner_w.min(228.0), 38.0),
                        SkinButtonStyle::Gold,
                    )
                    .on_hover_text(format!("打开{crafter_name}工坊并定位「{recipe_name}」配方"));
                    if btn.clicked() {
                        state.show_citizens_panel = false;
                        state.open_workshop(crafter, Some(recipe_id));
                        actions.opened_menu = true;
                        close = true;
                    }
                });
            });
        }
        return close;
    }

    let stamp_scale = ((avail_h - 68.0) / 230.0).clamp(0.48, 1.0).min((inner_w / 268.0).clamp(0.82, 1.0));
    let target_size = vec2(188.0, 68.0) * stamp_scale;
    let target = Rect::from_center_size(
        pos2(paper.center().x, bottom_y - target_size.y * 0.5),
        target_size,
    );
    let reserve_h = 226.0 * stamp_scale;
    let body_bottom = (bottom_y - reserve_h - 4.0).max(content_top + 32.0);
    let body_rect = Rect::from_min_max(pos2(inner_left, content_top), pos2(inner_right, body_bottom));

    if let Some(error) = &state.promotion_error {
        let ready_note = format!("上次委任失败：{error}");
        draw_warrant_body(ui, world, c, job, body_rect, false, Some((&ready_note, ERR_INK, true)));
    } else if let Some(t_name) = tool_name {
        let ready_note = if option.tools == 0 && option.in_transit > 0 {
            format!("已有 {} 件「{t_name}」在途。盖章后居民会等到信物可取再去领取。", option.in_transit)
        } else {
            format!("「{t_name}」可领取 {} 件，点击印章或批准框确认。", option.tools)
        };
        draw_warrant_body(ui, world, c, job, body_rect, false, Some((&ready_note, OK_INK, false)));
    } else {
        draw_warrant_body(ui, world, c, job, body_rect, false, Some(("无需信物，点击印章或批准框即可确认。", OK_INK, false)));
    }

    let approve_tip = format!("点击批准将 {} 转职为「{}」", c.name, name);
    if elapsed >= 0.13 {
        skin::picture(ui, tex, assets, &format!("{IMAGES}/approved_stamp.png"), target);
        let approved_text = label("approved");
        let font_sz = fitted_font_size(ui, &approved_text, control_font, target.width() - 16.0, 26.0 * stamp_scale, 10.5);
        ui.painter()
            .with_clip_rect(target.intersect(ui.clip_rect()))
            .text(target.center(), Align2::CENTER_CENTER, &approved_text, control_font(font_sz), Color32::from_rgb(175, 150, 100));
    } else {
        let ink = Color32::from_black_alpha(108);
        let box_rect = target.shrink2(vec2(3.0, 6.0) * stamp_scale);
        let target_painter = ui.painter().with_clip_rect(target.intersect(ui.clip_rect()));
        target_painter.rect_stroke(box_rect, 0.0, Stroke::new((4.5 * stamp_scale).max(2.5), ink), StrokeKind::Inside);
        let approve_text = label("approve");
        let font_sz = fitted_font_size(ui, &approve_text, control_font, box_rect.width() - 16.0, 24.0 * stamp_scale, 10.5);
        target_painter.text(target.center(), Align2::CENTER_CENTER, &approve_text, control_font(font_sz), ink);
    }

    let hit = stamper(ui, tex, assets, target, paper.shrink2(vec2(6.0, 6.0)), stamp_scale, elapsed);
    let click_rect = hit.union(target).intersect(paper);
    if anim.is_none() {
        if job == JobId::Carpenter && crate::ui_tutorial::step(world) == sh_sim::tutorial::IntroTutorial::Carpenter {
            crate::ui_tutorial::highlight(ui, hit, "点击印章批准转职", "居民会去领取木匠锯。", 0.0);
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
