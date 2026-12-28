use sh_assets::i18n as lang;
use super::*;
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button_variant, window_content};

mod supply;
mod import;

//确认时沿用点击按钮时的对象，避免选中目标变化导致保存或删除错房屋。
pub(crate) enum BuildConfirmation {
    New,
    Clear,
    ClearItems { a: [i32; 2], b: [i32; 2], floor_y: i32, targets: Vec<u32> },
    CancelEdit,
    Remodel { id: u32, revision: u64, removed: u32, added: u32, fixtures: u32 },
    Save { site: Option<u32>, name: String },
    Remove(u32),
    DeleteTemplate(String),
    Import(Box<crate::build_editor::import::TemplateImport>),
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
    let site_name = |id| world.building(id).filter(|s| s.owner == owner
        && s.phase != ConstructionPhase::Demolishing).map(|s| s.name.as_str());
    let (title, question, accept, destructive) = match &request {
        Import(_) => {
            if let Import(picker) = request { import::draw(ctx, tex, assets, state, actions, picker); }
            return;
        }
        Supply(_) => {
            if let Supply(preview) = request { supply::draw(ctx, world, owner, state, tool, actions, preview); }
            return;
        }
        New => {
            let message = if state.active_draft.is_empty() { lang::tr("ui.build_designer.want_start_new_architecture") }
                else { lang::tr("ui.build_designer.new_will_empty_current_sketch") };
            (lang::tr("ui.build_designer.new_construction"), message.to_owned(), lang::tr("ui.build_designer.new"), false)
        }
        Clear => (lang::tr("ui.build_designer.empty_sketches"), lang::trf("ui.build_designer.confirm_emptiness_design", &[format_args!("{}", state.active_draft.template_name)]), lang::tr("ui.build_designer.clear"), true),
        ClearItems { targets, .. } => (lang::tr("ui.menu.clear_items"),
            lang::trf("ui.commands.confirm_clear_items", &[format_args!("{}", targets.len())]),
            lang::tr("ui.commands.mark_for_clear"), true),
        CancelEdit => (lang::tr("ui.build_designer.drop_figure"), lang::tr("ui.build_designer.discard_unapplied_change_return_original").into(), lang::tr("ui.build_designer.discard_changes"), true),
        Remodel { id, revision, removed, added, fixtures } => {
            if !state.revising_site(*id) || *revision != state.active_draft.revision {
                state.active_draft.feedback = Some(lang::tr("sim.blueprint_site.remodel_stale").into());
                return;
            }
            let question = lang::trf("ui.build_designer.remodel_confirm", &[format_args!("{removed}"),
                format_args!("{added}"), format_args!("{fixtures}")]);
            (lang::tr("ui.build_designer.remodel"), question, lang::tr("ui.build_designer.start_remodel"), *removed > 0)
        }
        Save { .. } => (lang::tr("ui.build_designer.save_building_templates"), String::new(), lang::tr("ui.build_designer.save"), false),
        Remove(id) => {
            let Some(name) = site_name(*id) else { return };
            let message = if ceremony { lang::trf("ui.build_designer.monument_inside_being_upgraded_will", &[format_args!("{name}")]) }
                else { lang::trf("ui.build_designer.confirm_remove_could_close_temporary", &[format_args!("{name}")]) };
            (lang::tr("ui.build_designer.remove_building"), message, lang::tr("ui.build_designer.remove"), true)
        }
        DeleteTemplate(id) => {
            let Some(bp) = state.saved_templates.iter().find(|bp| bp.id == *id) else { return };
            let question = lang::trf("ui.build_designer.determine_permanent_deletion_i_m", &[format_args!("{}", bp.display_name), format_args!("{id}")]);
            (lang::tr("ui.build_designer.remove_custom_templates"), question, lang::tr("ui.build_designer.delete"), true)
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
                ui.label(lang::tr("ui.build_designer.template_name"));
                let response = ui.add_sized(egui::vec2(body.width(), 32.0),
                    egui::TextEdit::singleline(name).id_salt("save_template_name")
                        .font(crate::ui_game_skin::blueprint_font(17.0)).char_limit(28));
                let name = name.trim();
                enabled = !name.is_empty() && name.chars().count() <= 28;
                if !enabled {
                    ui.colored_label(Color32::GOLD, lang::tr("ui.build_designer.please_enter_name_characters"));
                } else if state.saved_templates.iter().any(|bp| bp.display_name == name) {
                    ui.colored_label(Color32::GOLD, lang::tr("ui.build_designer.template_same_name_already_exists"));
                } else {
                    ui.label(lang::tr("ui.build_designer.only_name_template_keep_original"));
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
                cancelled = skin_button_variant(ui, tex, assets, lang::tr("ui.build_designer.cancel"), button(0.0).size(), SkinButtonStyle::Metal).clicked();
            });
            skin::region(ui, button(6.0), |ui| {
                let style = if destructive { SkinButtonStyle::Warn } else { SkinButtonStyle::Green };
                confirmed |= ui.add_enabled_ui(enabled, |ui| {
                    skin_button_variant(ui, tex, assets, accept, button(0.0).size(), style)
                }).inner.clicked();
            });
        });
    });
    if cancelled || dismissed && !confirmed { actions.closed_menu = true; return; }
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
        ClearItems { a, b, floor_y, targets } =>
            actions.player_commands.push(sh_sim::PlayerCommand::ClearItemsRect { a, b, floor_y, targets }),
        CancelEdit => actions.site_edit = Some(crate::ui_build::SiteEditAction::Cancel),
        Remodel { .. } => {
            actions.commit_build_draft = true;
        }
        Save { site, name } => actions.save_building_template = Some((site, name.trim().to_owned())),
        Remove(id) => actions.remove_building = Some(id),
        DeleteTemplate(id) => actions.delete_custom_template = Some(id),
        Import(_) | Supply(_) => unreachable!(),
    }
}
