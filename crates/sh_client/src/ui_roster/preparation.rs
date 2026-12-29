use egui::{Align2, Color32, Context, Rect, RichText, Sense, Ui, Vec2, vec2};
use sh_assets::{AssetDatabase, defs::EmbarkEditor, i18n as lang};
use sh_sim::{EmbarkConfig, RosterMember, embark::Supplies};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button_variant, window_content};
use crate::ui_hud::skin;
use crate::ui_shell_kit::{sh_green_button, paint_icon_contain};

mod member;
mod presets;
pub(crate) mod supplies;

const INK: Color32 = Color32::from_rgb(52, 38, 24);
const SELECTED: Color32 = Color32::from_rgb(232, 197, 121);

//编辑期间保留名册和物资原值，关闭书页即放弃本次草稿。
pub(crate) enum Editor {
    Member { index: usize, draft: RosterMember, search: String, preset: presets::Selection },
    Supplies { draft: Supplies, search: String },
}

//入口跟随开局模组定义，沿用故事书绿底木框按钮。
pub(super) fn button(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, label: &'static str) -> bool {
    assets.resources.embark_editor.is_some()
        && sh_green_button(ui, &ui.ctx().clone(), tex, assets, rect, lang::tr(label), 21.0, 1.0).clicked()
}

//左页展示预览或物品目录，右页编辑特性或装箱清单。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, state: &mut UiState,
    embark: &mut EmbarkConfig, settings: &mut crate::settings::GameSettings, actions: &mut UiActions) {
    let (Some(editor), Some(rules)) = (&mut state.preparation, assets.resources.embark_editor) else { return };
    let title = match editor {
        Editor::Member { .. } => lang::tr("prepare_carefully.person"),
        Editor::Supplies { .. } => lang::tr("prepare_carefully.goods"),
    };
    let size = vec2(1110.0, 732.0);
    let mut close = false;
    let mut apply = false;
    let dismissed = fitted_modal(ctx, "embark_editor", size, |ui, rect| {
        close = window_content(ui, tex, assets, title, rect.size(), true, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let pages = body.with_max_y(body.bottom() - 62.0);
            let left = skin::book_page(ui, tex, assets, pages.with_max_x(pages.center().x), true);
            let right = skin::book_page(ui, tex, assets, pages.with_min_x(pages.center().x), false);
            let (valid, hint) = match editor {
                Editor::Member { draft, search, .. } => {
                    member::appearance(ui, tex, assets, left, draft);
                    member::traits(ui, tex, assets, right, draft, search, rules);
                    let valid = !draft.name.trim().is_empty() && draft.name.chars().count() <= 40
                        && !draft.name.chars().any(char::is_control) && draft.valid_choices(&assets.vanilla, rules);
                    (valid, lang::tr(if valid { "prepare_carefully.lock" } else { "prepare_carefully.invalid" }).to_owned())
                }
                Editor::Supplies { draft, search } => {
                    supplies::catalog(ui, tex, assets, left, draft, search, rules);
                    supplies::packed(ui, tex, assets, right, draft, embark, rules);
                    let valid = draft.valid(&assets.resources);
                    let hint = if valid { lang::tr("prepare_carefully.included").to_owned() }
                        else { lang::trf("prepare_carefully.limit", &[format_args!("{}", rules.max_items), format_args!("{}", rules.max_gold)]) };
                    (valid, hint)
                }
            };
            let footer = body.with_min_y(pages.bottom() + 12.0);
            let mut caption = footer.with_max_x(footer.right() - 242.0);
            if let Editor::Member { index, draft, preset, .. } = editor {
                let area = caption.with_min_x(caption.right() - 424.0);
                caption = caption.with_max_x(area.left() - 10.0);
                preset.draw(ui, tex, assets, area, &embark.roster, *index, draft, settings, actions);
            }
            skin::fitted_caption(ui, caption, Align2::LEFT_CENTER, &hint,
                16.0, 13.0, if valid { Color32::WHITE } else { Color32::LIGHT_RED });
            skin::region(ui, footer.with_min_x(footer.right() - 224.0), |ui| {
                ui.add_enabled_ui(valid, |ui| {
                    apply = skin_button_variant(ui, tex, assets, lang::tr("prepare_carefully.apply"),
                        vec2(224.0, 48.0), SkinButtonStyle::Green).clicked();
                });
            });
        });
    });
    if apply {
        match state.preparation.take().unwrap() {
            Editor::Member { index, mut draft, preset, .. } => {
                preset.apply(&mut embark.roster);
                draft.name = draft.name.trim().to_owned();
                draft.locked = true;
                draft.prepared = true;
                embark.roster[index] = draft;
            }
            Editor::Supplies { draft, .. } => embark.supplies = Some(draft),
        }
        actions.small_click = true;
    } else if close || dismissed {
        state.preparation = None;
        actions.closed_menu = true;
    }
}

//羊皮纸上的小标题与原版名册采用同色墨字。
fn heading(ui: &mut Ui, text: impl Into<String>) {
    ui.label(RichText::new(text.into()).strong().size(21.0).color(INK));
    ui.add_space(4.0);
}

//条目姓名只占一行，过长时可悬停查看。
fn row_label(ui: &Ui, rect: Rect, label: &str) {
    let clip = rect.intersect(ui.clip_rect());
    let paint = ui.painter().with_clip_rect(clip);
    let mut job = egui::text::LayoutJob::simple_singleline(label.to_owned(), crate::ui_game_skin::control_font(16.0), INK);
    job.wrap.max_rows = 1;
    job.wrap.max_width = rect.width();
    job.wrap.break_anywhere = true;
    let text = paint.layout_job(job);
    paint.galley(rect.left_center() - vec2(0.0, text.size().y * 0.5), text, INK);
}
