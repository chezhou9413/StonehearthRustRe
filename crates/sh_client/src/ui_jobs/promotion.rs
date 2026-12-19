use egui::{Align, Align2, Color32, Context, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::promotion_pickup::{PromotionOption, PromotionStage};
use sh_sim::{Citizen, GameWorld, JobId};

mod details;
mod layout;

use details::details;
use layout::{Node, layout};
use super::warrant;
use crate::audio::SfxKind;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, fitted_modal_at, skin_button_variant, window_content};
use crate::ui_hud::skin;

const IMAGES: &str = "stonehearth/ui/game/promotion_tree/images";
const FOCUS_DATA_KEY: &str = "stonehearth_promotion_tree_focus";

const NODE_SIZE: f32 = 68.0;
const LABEL_H: f32 = 20.0;

//自目标职业回溯至工人，标记已满足和未满足的前置路线颜色。
fn build_route(world: &GameWorld, c: &Citizen, target: JobId, met_color: Color32) -> Vec<Option<Color32>> {
    let mut route = vec![None; world.workshops.len()];
    let mut job = target;
    let mut learned = false;
    while job != JobId::Worker && route[job.index()].is_none() {
        let Some(rule) = world.promotion_requirement(c, job) else { break };
        let met = learned || rule.met();
        learned |= rule.returning;
        route[job.index()] = Some(if met { met_color } else { Color32::LIGHT_RED });
        job = rule.parent;
    }
    route
}

//判断目标职业的前置职业等级是否已达标。
fn parent_requirement_met(world: &GameWorld, c: &Citizen, job: JobId) -> bool {
    job == JobId::Worker || world.promotion_requirement(c, job).is_some_and(|rule| rule.met())
}

//等候时按本城最新的实物去向给出下一步提示。
pub(super) fn waiting_note(option: &PromotionOption) -> &'static str {
    if option.tools > 0 {
        "委任已保留。已有现货，居民可以行动且通往货位的道路畅通后会自行领取。"
    } else if option.in_transit > 0 {
        "委任已保留。信物正在运送，送达后居民会自行领取。"
    } else {
        "委任已保留。暂时没有可领取的信物，补货后居民会自行领取。"
    }
}

//生成简短状态标签与配色，用于顶部状态条和节点提示。
fn job_status_tag(world: &GameWorld, c: &Citizen, job: JobId, option: &PromotionOption) -> (&'static str, Color32) {
    if let Some(stage) = c.promotion_stage(job) {
        let label = match stage {
            PromotionStage::Waiting => "已委任，等候领取",
            PromotionStage::Collecting => "领取信物中",
            PromotionStage::Changing => "转职仪式中",
        };
        return (label, Color32::from_rgb(122, 220, 248));
    }
    if job == c.job {
        return ("当前职业", Color32::LIGHT_GREEN);
    }
    if option.reason.is_none() {
        if option.tools == 0 && option.in_transit > 0 {
            return ("信物在途，可委任", Color32::LIGHT_GREEN);
        }
        return ("可转职", Color32::LIGHT_GREEN);
    }
    let has_tool_def = world.job_definition(c.owner, job).and_then(|d| d.talisman_resource).is_some();
    if job != JobId::Worker && has_tool_def && !option.has_tool() && c.allows_job(job) && !c.is_incapacitated() {
        if parent_requirement_met(world, c, job) {
            return ("缺少信物", Color32::from_rgb(248, 194, 82));
        }
        return ("缺前置与信物", Color32::LIGHT_RED);
    }
    ("未满足条件", Color32::LIGHT_RED)
}

//按职业树顺序列出可见分支，屏幕外的模组职业也能直接定位。
fn job_picker(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, tree: &layout::TreeLayout, selected: JobId) -> Option<JobId> {
    let button = skin_button_variant(ui, tex, assets, "全部职业", ui.available_size(), SkinButtonStyle::Blue);
    let id = button.id.with(("job_picker", c.id));
    if button.clicked() {
        ui.memory_mut(|m| m.toggle_popup(id));
    }
    let mut picked = None;
    egui::popup_below_widget(ui, id, &button, egui::PopupCloseBehavior::CloseOnClickOutside, |ui| {
        ui.set_width(244.0);
        ui.spacing_mut().interact_size.y = 26.0;
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
        egui::ScrollArea::vertical().max_height(316.0).show_rows(ui, 26.0, tree.nodes.len(), |ui, rows| {
            for (node, _) in &tree.nodes[rows] {
                let name = world.job_display_name(c.owner, node.job);
                let row = match node.parent {
                    Some(parent) => format!("{name}　（{}分支）", world.job_display_name(c.owner, parent)),
                    None => name.to_owned(),
                };
                let label = egui::RichText::new(&row).size(15.0);
                if ui.selectable_label(node.job == selected, label).on_hover_text(row).clicked() {
                    picked = Some(node.job);
                    ui.memory_mut(|m| m.close_popup());
                }
            }
        });
    });
    picked
}

//悬停时只预览前置路线，点击才更改委任状。
fn draw_tree(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, plot: Rect, world: &GameWorld,
    c: &Citizen, options: &[PromotionOption], state: &mut UiState) -> JobId {
    skin::well(ui, tex, assets, plot);
    let inner = plot.shrink2(vec2(10.0, 9.0));
    let bar_rect = Rect::from_min_size(inner.min, vec2(inner.width(), 30.0));
    let view_rect = Rect::from_min_max(pos2(inner.left(), bar_rect.bottom() + 4.0), inner.max);

    let stamping = state.promotion_stamp_anim.is_some_and(|(id, _, _)| id == c.id);
    let tree = layout(world, c, view_rect.size());
    //切换居民后若旧选中职业不在当前居民职业树中，回退到其当前职业避免错位。
    if !stamping && !tree.nodes.iter().any(|(n, _)| n.job == state.promotion_selected_job) {
        state.promotion_selected_job = c.job;
    }
    let teach_carpenter = !stamping && crate::ui_tutorial::step(world) == sh_sim::tutorial::IntroTutorial::Carpenter;

    //点击定位按钮将选中职业滚回视野中心。
    ui.painter().rect_filled(bar_rect, 3.0, Color32::from_rgba_unmultiplied(28, 24, 19, 212));
    ui.painter().rect_stroke(bar_rect, 3.0, Stroke::new(1.0_f32, Color32::from_rgb(92, 79, 58)), StrokeKind::Inside);
    let locate_w = 88.0;
    let locate_rect = Rect::from_min_size(pos2(bar_rect.right() - locate_w - 4.0, bar_rect.top() + 3.0), vec2(locate_w, 24.0));
    let picker_rect = locate_rect.translate(vec2(-locate_w - 4.0, 0.0));
    let mut locate_selected = false;
    skin::region(ui, picker_rect, |ui| {
        if stamping { ui.disable(); }
        if let Some(job) = job_picker(ui, tex, assets, world, c, &tree, state.promotion_selected_job) {
            state.promotion_selected_job = job;
            state.promotion_error = None;
            locate_selected = true;
        }
    });
    skin::region(ui, locate_rect, |ui| {
        let tip = if tree.scrollable {
            "将职业树滚动并居中定位到当前选中的职业节点"
        } else {
            "定位当前选中的职业节点"
        };
        if skin_button_variant(ui, tex, assets, "定位选中", vec2(locate_w, 24.0), SkinButtonStyle::Metal)
            .on_hover_text(tip)
            .clicked()
        {
            locate_selected = true;
        }
    });

    let focus_id = Id::new(FOCUS_DATA_KEY);
    let first_open = ui.ctx().data(|d| d.get_temp::<Option<u32>>(focus_id)).flatten() != Some(c.id);
    if first_open {
        locate_selected = true;
        ui.ctx().data_mut(|d| d.insert_temp(focus_id, Some(c.id)));
    }

    let selected_job = state.promotion_stamp_anim.filter(|(id, _, _)| *id == c.id)
        .map_or(state.promotion_selected_job, |(_, j, _)| j);
    let current_name = world.job_title(c);
    let selected_name = world.job_display_name(c.owner, selected_job);
    let (sel_tag, sel_color) = job_status_tag(world, c, selected_job, &options[selected_job.index()]);
    let summary = format!("当前：{current_name}  |  已选：{selected_name}（{sel_tag}）");
    let summary_rect = Rect::from_min_max(pos2(bar_rect.left() + 8.0, bar_rect.top()), pos2(picker_rect.left() - 6.0, bar_rect.bottom()));
    if skin::fitted_caption(ui, summary_rect, Align2::LEFT_CENTER, &summary, 14.0, 11.0, sel_color) {
        ui.interact(summary_rect, ui.id().with(("tree_summary", c.id)), Sense::hover()).on_hover_text(&summary);
    }

    let mut inspected_job = selected_job;
    let abbrev = t("stonehearth.ui.game.citizen_character_sheet.level_abbreviation");
    let label_w = (tree.step_x - 8.0).clamp(76.0, 118.0);
    let half_node = NODE_SIZE * 0.5;

    skin::region(ui, view_rect, |ui| {
        egui::ScrollArea::both()
            .id_salt(("promotion_tree_scroll", c.id))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let (canvas, _) = ui.allocate_exact_size(tree.canvas_size, Sense::hover());
                let placed: Vec<(&Node, Pos2)> = tree.nodes.iter().map(|(n, off)| (n, canvas.min + *off)).collect();

                let focus_job = if first_open && teach_carpenter { JobId::Carpenter } else { selected_job };
                if locate_selected
                    && let Some((_, sel_center)) = placed.iter().find(|(n, _)| n.job == focus_job)
                {
                    let focus = Rect::from_center_size(*sel_center, vec2(NODE_SIZE + 96.0, NODE_SIZE + LABEL_H + 64.0));
                    ui.scroll_to_rect(focus, Some(Align::Center));
                }

                let mut centers = vec![None; options.len()];
                for (node, center) in &placed { centers[node.job.index()] = Some(*center); }
                let mut hovered_job = None;
                let mut interactions = Vec::with_capacity(placed.len());
                let visible = ui.clip_rect().expand2(vec2(label_w, NODE_SIZE + LABEL_H));
                let onscreen = |center: &Pos2| visible.contains(*center);
                for (node, center) in placed.iter().filter(|(_, center)| onscreen(center)) {
                    let icon_rect = Rect::from_center_size(*center, Vec2::splat(NODE_SIZE));
                    let label_rect = Rect::from_center_size(
                        pos2(center.x, icon_rect.bottom() + LABEL_H * 0.5 + 2.0),
                        vec2(label_w, LABEL_H),
                    );
                    let hit_rect = icon_rect.union(label_rect);
                    let response = ui
                        .interact(hit_rect, ui.id().with(("job", node.job)), Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() && !stamping {
                        state.promotion_selected_job = node.job;
                        state.promotion_error = None;
                    }
                    if !stamping && response.hovered() {
                        hovered_job = Some(node.job);
                    }
                    interactions.push((icon_rect, label_rect, response));
                }

                let selected_job = state
                    .promotion_stamp_anim
                    .filter(|(id, _, _)| *id == c.id)
                    .map_or(state.promotion_selected_job, |(_, j, _)| j);
                inspected_job = if stamping { selected_job } else { hovered_job.unwrap_or(selected_job) };
                let is_preview = !stamping && hovered_job.is_some_and(|hj| hj != selected_job);
                let preview_color = Color32::from_rgb(102, 220, 240);
                let selected_route = build_route(
                    world,
                    c,
                    selected_job,
                    if is_preview { Color32::from_rgb(198, 162, 54) } else { Color32::GOLD },
                );
                let preview_route = if is_preview {
                    build_route(world, c, inspected_job, preview_color)
                } else {
                    vec![None; world.workshops.len()]
                };

                //折线从子节点名称标签下方连到父节点图标上方，水平段落在层间净空正中，避免穿字压图标。
                for pass in 0..3 {
                    for (child, b) in &placed {
                        let Some(parent) = child.parent else { continue };
                        let sel_col = selected_route[child.job.index()];
                        let prev_col = preview_route[child.job.index()];
                        let stroke = match pass {
                            0 if sel_col.is_none() && prev_col.is_none() => Stroke::new(2.5_f32, Color32::from_gray(145)),
                            1 if sel_col.is_some() && prev_col.is_none() => {
                                Stroke::new(if is_preview { 3.5_f32 } else { 4.5_f32 }, sel_col.unwrap())
                            }
                            2 if prev_col.is_some() => Stroke::new(4.5_f32, prev_col.unwrap()),
                            _ => continue,
                        };
                        let Some(a) = centers[parent.index()] else { continue };
                        if !visible.intersects(Rect::from_two_pos(a, *b)) { continue; }
                        let a_top = pos2(a.x, a.y - half_node);
                        let b_bottom = pos2(b.x, b.y + half_node + LABEL_H + 2.0);
                        let mid = (a_top.y + b_bottom.y) * 0.5;
                        let path = vec![a_top, pos2(a.x, mid), pos2(b.x, mid), b_bottom];
                        ui.painter().add(egui::Shape::line(path, stroke));
                    }
                }

                for ((node, center), (icon_rect, label_rect, response)) in placed.into_iter().filter(|(_, center)| onscreen(center)).zip(interactions) {
                    let job = node.job;
                    let Some(def) = world.job_definition(c.owner, job) else { continue };
                    let option = &options[job.index()];
                    let in_progress = c.pending_promotion() == Some(job);
                    let available = job == c.job || in_progress || option.reason.is_none();
                    let button = if available { "jobButton" } else { "jobButtonUnavailable" };
                    skin::picture(ui, tex, assets, &format!("{IMAGES}/{button}.png"), icon_rect);
                    if let Some(image) = def.icon_path.as_deref().and_then(|path| {
                        tex.load_icon_variant(ui.ctx(), assets, path, if available { 0 } else { 100 })
                    }) {
                        skin::icon(ui, &image, icon_rect.shrink(3.0), if available { Color32::WHITE } else { Color32::from_white_alpha(128) });
                    }
                    if job == c.job {
                        let dot = icon_rect.left_top() + vec2(9.0, 9.0);
                        ui.painter().circle_filled(dot, 5.0, Color32::LIGHT_GREEN);
                        ui.painter().circle_stroke(dot, 5.0, Stroke::new(1.2_f32, Color32::BLACK));
                    } else if job != JobId::Worker {
                        let ready_dot = icon_rect.right_top() + vec2(-9.0, 9.0);
                        if in_progress {
                            ui.painter().circle_filled(ready_dot, 4.5, Color32::from_rgb(122, 220, 248));
                            ui.painter().circle_stroke(ready_dot, 4.5, Stroke::new(1.2_f32, Color32::BLACK));
                        } else if option.reason.is_none() {
                            ui.painter().circle_filled(ready_dot, 4.5, Color32::from_rgb(92, 224, 112));
                            ui.painter().circle_stroke(ready_dot, 4.5, Stroke::new(1.2_f32, Color32::BLACK));
                        } else if def.talisman_resource.is_some()
                            && !option.has_tool()
                            && parent_requirement_met(world, c, job)
                            && c.allows_job(job) && !c.is_incapacitated()
                        {
                            ui.painter().circle_filled(ready_dot, 4.5, Color32::from_rgb(245, 186, 66));
                            ui.painter().circle_stroke(ready_dot, 4.5, Stroke::new(1.2_f32, Color32::BLACK));
                        }
                    }
                    if job == selected_job {
                        skin::picture(
                            ui,
                            tex,
                            assets,
                            &format!("{IMAGES}/jobButtonCursor.png"),
                            Rect::from_center_size(center, vec2(NODE_SIZE + 10.0, NODE_SIZE + 8.0)),
                        );
                    }
                    if job == inspected_job && is_preview {
                        ui.painter().rect_stroke(icon_rect.expand(3.0), 4.0, Stroke::new(2.0_f32, preview_color), StrokeKind::Outside);
                    }
                    let level = c.highest_level_for(job);
                    if level > 0 && job != JobId::Worker {
                        let tint = if job == c.job { Color32::from_rgb(255, 192, 0) } else { Color32::from_gray(208) };
                        let badge_rect = Rect::from_min_max(
                            pos2(icon_rect.right() - 40.0, icon_rect.bottom() - 17.0),
                            pos2(icon_rect.right() - 2.0, icon_rect.bottom() - 2.0),
                        );
                        ui.painter().rect_filled(badge_rect, 2.0, Color32::from_rgba_unmultiplied(18, 16, 13, 215));
                        skin::fitted_caption(ui, badge_rect.shrink2(vec2(2.0, 0.0)), Align2::CENTER_CENTER, &format!("{abbrev}{level}"), 12.0, 9.5, tint);
                    }

                    //节点下方紧凑名称条：受同级间距限制，超长中文名自动缩字省略并靠悬停看全称。
                    let (pill_bg, pill_border, pill_fg) = if job == selected_job {
                        (Color32::from_rgba_unmultiplied(46, 36, 18, 232), Color32::GOLD, Color32::from_rgb(255, 220, 108))
                    } else if job == inspected_job && is_preview {
                        (Color32::from_rgba_unmultiplied(20, 38, 44, 230), preview_color, Color32::from_rgb(174, 240, 255))
                    } else if available {
                        (Color32::from_rgba_unmultiplied(24, 21, 17, 205), Color32::from_rgb(92, 80, 60), Color32::from_rgb(238, 230, 212))
                    } else {
                        (Color32::from_rgba_unmultiplied(24, 21, 17, 185), Color32::from_rgb(72, 64, 52), Color32::from_gray(176))
                    };
                    ui.painter().rect_filled(label_rect, 3.0, pill_bg);
                    ui.painter().rect_stroke(label_rect, 3.0, Stroke::new(1.0_f32, pill_border), StrokeKind::Inside);
                    skin::fitted_caption(ui, label_rect.shrink2(vec2(4.0, 1.0)), Align2::CENTER_CENTER, &def.display_name, 13.5, 10.5, pill_fg);

                    let (tag_text, tag_color) = job_status_tag(world, c, job, option);
                    let tool_name = def.talisman_resource.map(|id| world.resources.get(id).display_name.as_str());
                    response.on_hover_ui(|ui| {
                        ui.set_max_width(280.0);
                        ui.strong(&def.display_name);
                        ui.colored_label(tag_color, tag_text);
                        if job != c.job && !in_progress && let Some(reason) = &option.reason {
                            ui.colored_label(Color32::LIGHT_RED, reason);
                        }
                        if job != c.job && !in_progress && let Some(t_name) = tool_name {
                            let tip = if option.has_tool() {
                                format!("「{t_name}」可领取 {} 件，在途 {} 件", option.tools, option.in_transit)
                            } else {
                                format!("暂无可供委任的「{t_name}」")
                            };
                            ui.colored_label(if option.has_tool() { Color32::LIGHT_GREEN } else { Color32::from_rgb(248, 194, 82) }, tip);
                        }
                        if level > 0 && job != JobId::Worker {
                            let title = assets.vanilla.constants.job_text.title(def, level);
                            ui.weak(format!("历史最高等级 {level} · {title}"));
                        }
                        if job != selected_job && !stamping {
                            ui.weak("点击节点切换委任状");
                        }
                    });
                    if teach_carpenter && job == JobId::Carpenter && state.promotion_selected_job != job {
                        crate::ui_tutorial::highlight(ui, icon_rect, "点击木匠职业图标", "", -250.0);
                    }
                }
            });
    });
    inspected_job
}

//按屏幕尺寸自适应窗口画布，统一排布职业树、委任状、说明栏及教程提示。
pub fn draw_promotion_tree_modal(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, actions: &mut UiActions) {
    let Some(id) = state.promotion_citizen_id else { return };
    let Some(c) = world.citizens.iter().find(|c| c.id == id) else {
        state.promotion_citizen_id = None;
        state.promotion_stamp_anim = None;
        ctx.data_mut(|d| d.insert_temp(Id::new(FOCUS_DATA_KEY), None::<u32>));
        return;
    };
    let mut close = false;
    let title = format!("{} {}", t("stonehearth.ui.game.promotion_tree.title"), c.name);
    let screen = ctx.screen_rect();
    let size = if screen.is_positive() {
        vec2((screen.width() - 16.0).clamp(860.0, 1368.0), (screen.height() - 16.0).clamp(620.0, 782.0))
    } else {
        vec2(1368.0, 782.0)
    };
    let default_pos = pos2(
        ((screen.width() - size.x) * 0.5).max(8.0),
        ((screen.height() - size.y) * 0.5).clamp(8.0, 40.0),
    );
    let pos = WindowPosition::TitleDrag(default_pos);
    let dismissed = fitted_modal_at(ctx, "stonehearth_promotion_tree", size, pos, |ui, frame| {
        close = window_content(ui, tex, assets, &title, size, true, |_, _| {});
        let inner = Rect::from_min_max(frame.min + vec2(19.0, 82.0), frame.max - vec2(19.0, 22.0));
        let row_gap = 12.0;
        let details_h = (inner.height() * 0.30).clamp(186.0, 214.0);
        let top_h = (inner.height() - details_h - row_gap).max(260.0);
        let col_gap = if inner.width() >= 1100.0 { 22.0 } else { 14.0 };
        let paper_w = (inner.width() * 0.29).clamp(286.0, 320.0);
        let plot_w = (inner.width() - paper_w - col_gap).max(320.0);

        let plot = Rect::from_min_size(inner.min, vec2(plot_w, top_h));
        let paper = Rect::from_min_size(pos2(plot.right() + col_gap, inner.top()), vec2(paper_w, top_h));
        let details_rect = Rect::from_min_size(pos2(inner.left(), plot.bottom() + row_gap), vec2(inner.width(), details_h));

        let options = world.promotion_options(c);
        let inspected = draw_tree(ui, tex, assets, plot, world, c, &options, state);
        let job = state.promotion_stamp_anim.filter(|a| a.0 == c.id).map_or(state.promotion_selected_job, |a| a.1);
        let option = &options[job.index()];
        close |= warrant::draw(ui, tex, assets, paper, world, c, option, state, actions);
        details(ui, tex, assets, details_rect, world, c, inspected, &options[inspected.index()], inspected != job);
    });
    if close || dismissed {
        state.promotion_citizen_id = None;
        state.promotion_stamp_anim = None;
        ctx.data_mut(|d| d.insert_temp(Id::new(FOCUS_DATA_KEY), None::<u32>));
        actions.extra_sfx.push(SfxKind::BulletinPageDown);
    }
}
