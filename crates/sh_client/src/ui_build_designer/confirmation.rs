use super::*;
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button_variant, window_content};

mod supply;

//确认时沿用点击按钮时的对象，避免选中目标变化导致保存或删除错房屋。
pub(crate) enum BuildConfirmation {
    New,
    Clear,
    CancelEdit,
    Save { site: Option<u32>, name: String },
    Remove(u32),
    DeleteTemplate(String),
    Supply(Box<crate::ui_workshop::plan::Preview>),
}

//新建或从另一张蓝图返回时选中房间工具。
pub(super) fn enter_room_tool(assets: &AssetDatabase, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    state.custom_build.drawers.clear();
    state.custom_build.open_drawer(BuildDrawer::Materials);
    let tab = state.custom_build.preferred_tab(materials::tabs(state, ToolMode::BuildCustomRoom));
    state.custom_build.select_material_tab(assets, tab);
    actions.clear_selection = true;
    *tool = ToolMode::BuildCustomRoom;
    actions.sfx.push(crate::audio::SfxKind::BuildButton);
}

//系统栏和建筑详情使用同一个确认框，取消时保持所有图纸和文件不变。
pub(crate) fn confirm_action(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, owner: u8, state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    use BuildConfirmation::*;
    let Some(mut request) = state.build_confirmation.take() else { return };
    let ceremony = matches!(&request, Remove(id) if world.ceremony_in_building(*id));
    let site_name = |id| world.buildings.iter().find(|s| s.id == id && s.owner == owner
        && s.phase != ConstructionPhase::Demolishing).map(|s| s.name.as_str());
    let (title, question, accept, destructive) = match &request {
        Supply(_) => {
            if let Supply(preview) = request { supply::draw(ctx, world, owner, state, tool, actions, preview); }
            return;
        }
        New => {
            let message = if state.active_draft.is_empty() { "要开始新的建筑设计吗？" }
                else { "新建会清空当前草图。要继续吗？" };
            ("新建建筑", message.to_owned(), "新建", false)
        }
        Clear => ("清空草图", format!("确定清空「{}」的设计吗？", state.active_draft.template_name), "清空", true),
        CancelEdit => ("放弃改图", "放弃本次未应用的修改并返回原图吗？已保存的模板会保留。".into(), "放弃修改", true),
        Save { .. } => ("保存建筑模板", String::new(), "保存", false),
        Remove(id) => {
            let Some(name) = site_name(*id) else { return };
            let message = if ceremony { format!("「{name}」内的纪念碑正在升级，请等晋升庆典结束后再移除建筑。") }
                else { format!("确定移除「{name}」吗？此操作无法撤销。") };
            ("移除建筑", message, "移除", true)
        }
        DeleteTemplate(id) => {
            let Some(bp) = state.saved_templates.iter().find(|bp| bp.id == *id) else { return };
            let question = format!("确定永久删除「{}」吗？\n文件为 {id}.json", bp.display_name);
            ("删除自定义模板", question, "删除", true)
        }
    };
    let mut confirmed = false;
    let mut cancelled = false;
    let naming = matches!(request, Save { .. });
    let size = egui::vec2(486.0, if naming { 272.0 } else { 240.0 });
    let dismissed = fitted_modal(ctx, "building_confirmation", size, |ui, _| {
        window_content(ui, tex, assets, title, size, false, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let mut enabled = !ceremony;
            if let Save { name, .. } = &mut request {
                ui.label("模板名称");
                let response = ui.add_sized(egui::vec2(body.width(), 32.0),
                    egui::TextEdit::singleline(name).id_salt("save_template_name")
                        .font(crate::ui_game_skin::blueprint_font(17.0)).char_limit(28));
                let name = name.trim();
                enabled = !name.is_empty() && name.chars().count() <= 28;
                if !enabled {
                    ui.colored_label(Color32::GOLD, "请输入 1 到 28 个字符的名称");
                } else if state.saved_templates.iter().any(|bp| bp.display_name == name) {
                    ui.colored_label(Color32::GOLD, "已有同名模板，保存后会保留两份。");
                } else {
                    ui.label("只为模板命名，地图上的建筑和草图保留原名。");
                }
                confirmed = enabled && response.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            } else {
                skin::region(ui, Rect::from_min_size(body.min, egui::vec2(body.width(), 64.0)), |ui| {
                    ui.vertical_centered(|ui| { ui.label(&question).on_hover_text(&question); });
                });
            }
            let y = body.bottom() - 48.0;
            let button = |x| Rect::from_min_size(egui::pos2(body.center().x + x, y), egui::vec2(145.0, 48.0));
            skin::region(ui, button(-151.0), |ui| {
                cancelled = skin_button_variant(ui, tex, assets, "取消", button(0.0).size(), SkinButtonStyle::Metal).clicked();
            });
            skin::region(ui, button(6.0), |ui| {
                let style = if destructive { SkinButtonStyle::Warn } else { SkinButtonStyle::Green };
                confirmed |= ui.add_enabled_ui(enabled, |ui| {
                    skin_button_variant(ui, tex, assets, accept, button(0.0).size(), style)
                }).inner.clicked();
            });
        });
    });
    if cancelled || dismissed { actions.closed_menu = true; return; }
    if !confirmed { state.build_confirmation = Some(request); return; }
    //每项操作由实际处理结果播放对应音效，避免再叠加通用点击声。
    match request {
        New => {
            state.active_draft.clear(true);
            enter_room_tool(assets, state, tool, actions);
        }
        Clear => {
            state.active_draft.clear(false);
            actions.sfx.push(crate::audio::SfxKind::BuildErase);
        }
        CancelEdit => actions.site_edit = Some(crate::ui_build::SiteEditAction::Cancel),
        Save { site, name } => actions.save_building_template = Some((site, name.trim().to_owned())),
        Remove(id) => actions.remove_building = Some(id),
        DeleteTemplate(id) => actions.delete_custom_template = Some(id),
        Supply(_) => unreachable!("工地备料由独立确认面板处理"),
    }
}
