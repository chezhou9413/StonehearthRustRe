use sh_assets::i18n as lang;
use egui::{Align2, Color32, Context, Rect, TextEdit, pos2, vec2};
use sh_assets::{AssetDatabase, vanilla::MaterialMask};
use sh_sim::{GameWorld, PlayerCommand};

use crate::ui::{SelectedTarget, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, control_font, fitted_modal, skin_button_variant, window_content};
use crate::ui_hud::skin;

//名字草稿只跟随当前窗口，关闭、切换目标或动物离场后丢弃。
pub(crate) struct PetWindow {
    id: u32,
    draft: String,
    release: bool,
}

impl PetWindow {
    //打开时记录选中的动物编号，确认前再检查主人和归属。
    pub(crate) fn new(id: u32, name: &str, release: bool) -> Self {
        Self { id, draft: name.to_owned(), release }
    }
}

//档案允许本城玩家改名。放生必须单独确认，退出和关闭不会提交命令。
pub(crate) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    selected: Option<SelectedTarget>, state: &mut UiState, actions: &mut UiActions)
{
    let Some(mut window) = state.pet_window.take() else { return };
    let id = window.id;
    if selected != Some(SelectedTarget::WildCritter(id)) { return; }
    let Some(animal) = world.wild_critters.iter().find(|w| w.id == id) else { return };
    let (Some(owner), Some(pet), Some(name), Some(profile)) =
        (world.pet_owner(animal), animal.pet, animal.pet_name(), animal.pet_profile(&world.resources)) else { return };
    let own = owner.owner == world.viewer;
    if window.release && !own { return; }
    let species = sh_sim::survival::TalkSubject::Animal(animal.kind).label(&world.resources);
    let (title, size) = if window.release { (lang::tr("ui.character_sheet.let_pet_go"), vec2(502.0, 282.0)) }
        else { (lang::tr("ui.character_sheet.pet_file"), vec2(502.0, 346.0)) };
    let (mut cancel, mut accept, mut locate) = (false, false, false);
    let closed = fitted_modal(ctx, "pet_profile", size, |ui, _| {
        let close = window_content(ui, tex, assets, title, size, true, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let row = |y, h| Rect::from_min_size(body.min + vec2(4.0, y), vec2(body.width() - 8.0, h));
            let caption = |ui: &egui::Ui, y, text: &str, color| {
                skin::fitted_caption(ui, row(y, 29.0), Align2::CENTER_CENTER, text, 17.0, 12.0, color);
            };
            if window.release {
                caption(ui, 3.0, &lang::trf("ui.character_sheet.make_sure_re_free_i", &[format_args!("{name}")]), Color32::WHITE);
                caption(ui, 36.0, &lang::trf("ui.character_sheet.will_longer_follow_i_won", &[format_args!("{}", owner.name)]), Color32::WHITE);
                let warning = if pet.is_companion() { lang::tr("ui.character_sheet.master_will_lose_his_friends") }
                    else { lang::tr("ui.character_sheet.t_undo_after_re_released") };
                caption(ui, 69.0, warning, Color32::GOLD);
            } else {
                let field = ui.put(row(0.0, 39.0), TextEdit::singleline(&mut window.draft)
                    .id(ui.id().with(("pet_name", id))).interactive(own).char_limit(40)
                    .font(control_font(22.0)).text_color(Color32::GOLD).desired_width(row(0.0, 39.0).width()));
                accept = own && field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                let local = world.citizens.iter().any(|c| c.id == owner.id);
                let owner_line = if local { lang::trf("ui.character_sheet.master_click_locate", &[format_args!("{}", owner.name)]) }
                    else { lang::trf("ui.character_sheet.master_outposted", &[format_args!("{}", owner.name)]) };
                caption(ui, 46.0, &owner_line, Color32::LIGHT_BLUE);
                if local {
                    locate = ui.interact(row(46.0, 29.0), ui.id().with("locate_owner"), egui::Sense::click())
                        .on_hover_cursor(egui::CursorIcon::PointingHand).clicked();
                }
                let diet = match profile.mask {
                    MaterialMask::MEAT => lang::tr("ui.character_sheet.meat"),
                    MaterialMask::VEGETARIAN => lang::tr("ui.character_sheet.vegetables"),
                    _ => lang::tr("ui.character_sheet.miscellaneous_foods"),
                };
                caption(ui, 80.0, &lang::trf("ui.character_sheet.life_cap", &[format_args!("{species}"), format_args!("{diet}"), format_args!("{:.0}", profile.health)]), Color32::WHITE);
                let (food, color) = if animal.pet_malnourished(&world.resources) {
                    (lang::tr("ui.character_sheet.malnutrition_slower_movement"), Color32::LIGHT_RED)
                } else if animal.pet_hungry(&world.resources) { (lang::tr("ui.character_sheet.hungry"), Color32::GOLD) }
                else { (lang::tr("ui.character_sheet.full"), Color32::LIGHT_GREEN) };
                caption(ui, 111.0, &format!("{}   ·   {food}", pet.status(profile)), color);
                if own && window.draft.trim().is_empty() {
                    caption(ui, 142.0, lang::tr("ui.character_sheet.t_leave_name_empty"), Color32::LIGHT_RED);
                }
            }
            let button = |dx| Rect::from_min_size(pos2(body.center().x + dx, body.bottom() - 44.0), vec2(146.0, 44.0));
            skin::region(ui, button(if own { -153.0 } else { -73.0 }), |ui| {
                cancel = skin_button_variant(ui, tex, assets, if own { lang::tr("ui.character_sheet.cancel") } else { lang::tr("ui.character_sheet.close") },
                    button(0.0).size(), SkinButtonStyle::Metal).clicked();
            });
            if own {
                let (label, style) = if window.release { (lang::tr("ui.character_sheet.confirm_release"), SkinButtonStyle::Warn) }
                    else { (lang::tr("ui.character_sheet.ok"), SkinButtonStyle::Green) };
                skin::region(ui, button(7.0), |ui| {
                    accept |= skin_button_variant(ui, tex, assets, label, button(0.0).size(), style).clicked();
                });
            }
        });
        cancel |= close;
    });
    if cancel || closed {
        actions.closed_menu = true;
    } else if locate {
        actions.focus_pos = Some(owner.pos);
        actions.select_target = Some(SelectedTarget::Citizen(owner.id));
        actions.small_click = true;
    } else if accept && own && (window.release || !window.draft.trim().is_empty()) {
        if window.release {
            actions.player_commands.push(PlayerCommand::ReleasePet { animal_id: id });
        } else if window.draft.trim() != name {
            actions.player_commands.push(PlayerCommand::RenamePet { animal_id: id, name: window.draft.trim().to_owned() });
        }
        actions.clicked_ui = true;
        actions.submenu_select = true;
    } else {
        state.pet_window = Some(window);
    }
}
