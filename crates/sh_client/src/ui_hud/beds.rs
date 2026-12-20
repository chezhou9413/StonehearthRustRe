use std::collections::HashSet;

use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{Citizen, CitizenRace, GameWorld, PlacedFurniture, PlayerCommand};

use super::skin;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, game_window, hover_sound, skin_tab};

//更改用途只发送一次命令，等房主确认后再更新床主。
fn assign(actions: &mut UiActions, bed: u32, resident: Option<u32>) {
    actions.player_commands.push(PlayerCommand::FurnitureControl {
        furniture_id: bed, op: if resident.is_some() { 3 } else { 4 },
        target_id: resident.unwrap_or(0), cell: [0; 3], yaw: 0.0,
    });
    actions.small_click = true;
    actions.clicked_ui = true;
}

//姓名、职业和归属各有固定范围，按床位和居民编号接收点击。
fn row(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, bed: &PlacedFurniture,
    c: &Citizen, other: bool) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 54.0), Sense::hover());
    if !ui.is_rect_visible(rect) { return false; }
    let current = bed.owner_citizen == Some(c.id);
    let response = ui.interact(rect, ui.id().with(("bed_owner", bed.id, c.id)), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    let fill = if current { Color32::from_rgb(69, 91, 66) }
        else if response.hovered() { Color32::from_rgb(87, 79, 67) }
        else { Color32::from_black_alpha(64) };
    ui.painter().rect_filled(rect, 3.0, fill);
    if let Some(portrait) = tex.get_or_render_member_portrait(ui.ctx(), assets, c.race,
        c.outfit_style, c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard")) {
        skin::icon(ui, &portrait, Rect::from_min_size(rect.min + vec2(3.0, 3.0), Vec2::splat(48.0)), Color32::WHITE);
    }
    let text = rect.with_min_x(rect.left() + 58.0).with_max_x(rect.right() - 106.0);
    skin::caption(ui, text.with_max_y(rect.center().y), Align2::LEFT_CENTER, &c.name, 17.0, Color32::WHITE);
    let job = format!("{} Lv.{}", world.job_label(c), c.job_level);
    skin::caption(ui, text.with_min_y(rect.center().y), Align2::LEFT_CENTER, &job, 14.0, Color32::LIGHT_GRAY);
    let (status, color, tip) = if current { ("当前床主", Color32::LIGHT_GREEN, "已分配这张床") }
        else if other { ("已有专床", Color32::GOLD, "改用这张床，原来的专床将恢复为公共床位") }
        else { ("未分配", Color32::WHITE, "指派为这张床的主人") };
    let badge = rect.with_min_x(text.right()).with_max_x(rect.right() - 9.0);
    skin::caption(ui, badge, Align2::RIGHT_CENTER, status, 15.0, color);
    let response = response.on_hover_text(format!("{} · {job}\n{tip}", c.name));
    !current && crate::ui_build_designer::list_clicked(&response)
}

//选中床位时只列本城需要睡眠的居民，优先显示当前床主和没有专床的居民。
fn residents(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    bed: &PlacedFurniture, query: &str) -> Option<u32> {
    let other: HashSet<_> = world.furniture.iter()
        .filter(|f| f.owner == bed.owner && f.is_bed && f.id != bed.id)
        .filter_map(|f| f.owner_citizen).collect();
    let query = query.trim().to_lowercase();
    let mut people: Vec<_> = world.citizens.iter().filter(|c| c.owner == bed.owner && c.race != CitizenRace::Construct)
        .filter(|c| query.is_empty() || c.name.to_lowercase().contains(&query)
            || world.job_label(c).to_lowercase().contains(&query)).collect();
    people.sort_by_key(|c| (Some(c.id) != bed.owner_citizen, other.contains(&c.id), c.id));
    if people.is_empty() {
        ui.weak(if query.is_empty() { "本城暂无可分配的居民" } else { "没有匹配的居民" });
        return None;
    }
    let mut selected = None;
    egui::ScrollArea::vertical().id_salt(("bed_people", bed.id, query)).auto_shrink([false, false])
        .show_rows(ui, 54.0, people.len(), |ui, range| {
            for c in &people[range] {
                if row(ui, tex, assets, world, bed, c, other.contains(&c.id)) { selected = Some(c.id); }
            }
        });
    selected
}

//窗口沿用城镇面板的缩放和拖动规则，初次打开时避开底部选中框。
#[allow(clippy::too_many_arguments)]
pub(super) fn window(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    bed: &PlacedFurniture, frame: Rect, state: &mut UiState, actions: &mut UiActions) {
    let size = vec2(448.0, 498.0);
    let start = pos2(frame.left(), frame.top() - size.y - 8.0);
    let mut open = true;
    let mut submitted = false;
    game_window(ctx, tex, assets, "bed_owner_picker", "分配床位", size, WindowPosition::TitleDrag(start),
        &mut open, |ui, tex| {
            ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
            ui.push_id(bed.id, |ui| {
                if let Some(problem) = world.bed_change_problem(bed.owner, bed) {
                    ui.colored_label(Color32::GOLD, problem);
                    if let Some(c) = world.citizens.iter().find(|c| Some(c.id) == bed.occupant_citizen) {
                        ui.label(format!("{} · {}", c.name, c.status_text(&world.resources)));
                    }
                    return;
                }
                let public = !bed.for_travelers && !bed.priority_care && bed.owner_citizen.is_none();
                let medical = world.resources.sleep_rules().health.special.is_some();
                ui.horizontal(|ui| {
                    let width = ui.available_width();
                    let size = vec2(if medical { (width - 16.0) / 3.0 } else { (width - 8.0) * 0.5 }, 40.0);
                    let shared = skin_tab(ui, tex, assets, "公共床位", size, public);
                    hover_sound(&shared, actions);
                    if shared.on_hover_text("取消个人或旅客专用，允许本城居民使用").clicked() && !public {
                        assign(actions, bed.id, Some(0));
                        submitted = true;
                    }
                    if medical {
                        let care = skin_tab(ui, tex, assets, "优先护理", size, bed.priority_care);
                        hover_sound(&care, actions);
                        if care.on_hover_text("只供受伤、患病或被救援的居民使用，优先于个人床位").clicked() && !bed.priority_care {
                            actions.player_commands.push(PlayerCommand::FurnitureControl {
                                furniture_id: bed.id, op: 10, target_id: 0, cell: [0; 3], yaw: 0.0,
                            });
                            actions.small_click = true;
                            actions.clicked_ui = true;
                            submitted = true;
                        }
                    }
                    let guests = skin_tab(ui, tex, assets, "旅客专用", size, bed.for_travelers);
                    hover_sound(&guests, actions);
                    if guests.on_hover_ui(|ui| {
                        let (day, night) = world.traveler_capacity(bed.owner);
                        ui.label("解除个人归属，保留给来访的旅客");
                        ui.label(format!("当前接待上限 · 白天 {day} 人，夜间 {night} 人"));
                        ui.label(format!("本城累计接待 {} 人", world.traveler_total(bed.owner)));
                    }).clicked() && !bed.for_travelers {
                        assign(actions, bed.id, None);
                        submitted = true;
                    }
                });
                ui.add_sized([ui.available_width(), 32.0], egui::TextEdit::singleline(&mut state.bed_search)
                    .hint_text("按姓名或职业查找，点击居民分配专床"));
                if let Some(id) = residents(ui, tex, assets, world, bed, &state.bed_search) {
                    assign(actions, bed.id, Some(id));
                    submitted = true;
                }
            });
        });
    if !open || submitted {
        state.bed_picker_open_for = None;
        if !open { actions.closed_menu = true; }
    }
}
