use sh_assets::i18n as lang;
use super::*;

//待二次确认的存档槽操作类型。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmSlot {
    Overwrite,
    Delete,
    Load,
}

//在底部操作区绘制单行确认提示与等宽按钮，仅确认读档时返回 true。
#[allow(clippy::too_many_arguments)]
pub(super) fn confirm(
    ui: &mut Ui,
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    area: Rect,
    operation: ConfirmSlot,
    meta: &SaveSlotMeta,
    state: &mut UiState,
    actions: &mut UiActions,
) -> bool {
    let (confirm_label, prompt) = match operation {
        ConfirmSlot::Overwrite => (lang::tr("ui.save.confirm_overwrite"), lang::trf("ui.save.overwrite_original_save_will_lost", &[format_args!("{}", meta.slot_id)])),
        ConfirmSlot::Delete => (lang::tr("ui.save.confirm_deletion"), lang::trf("ui.save.delete_cannot_undone", &[format_args!("{}", meta.slot_id)])),
        ConfirmSlot::Load => (lang::tr("ui.save.confirm_load"), lang::trf("ui.save.loading_will_discard_unsaved_progress", &[format_args!("{}", meta.slot_id)])),
    };

    let button_w = 112.0;
    let gap = 10.0;
    let cancel_r = Rect::from_min_size(
        Pos2::new(area.right() - button_w, area.top()),
        Vec2::new(button_w, area.height()),
    );
    let confirm_r = Rect::from_min_size(
        Pos2::new(cancel_r.left() - gap - button_w, area.top()),
        Vec2::new(button_w, area.height()),
    );
    let text_r = Rect::from_min_max(
        area.min,
        Pos2::new((confirm_r.left() - gap).max(area.left()), area.bottom()),
    );

    sh_clipped_child(ui, text_r, |ui| {
        ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
            ui.add(
                egui::Label::new(
                    RichText::new(prompt.as_str())
                        .size(13.5)
                        .color(Color32::from_rgb(255, 198, 108)),
                )
                .truncate(),
            )
            .on_hover_text(prompt);
        });
    });

    let confirm_clicked = sh_flat_button(ui, ctx, tex, assets, confirm_r, confirm_label, 13.5, 0.85, true).clicked();
    let cancel_clicked = sh_flat_button(ui, ctx, tex, assets, cancel_r, lang::tr("ui.save.cancel"), 13.5, 0.85, true).clicked();

    if confirm_clicked {
        state.save_confirmation = None;
        match operation {
            ConfirmSlot::Overwrite => {
                actions.save_overwrite_slot = Some(meta.slot_id.clone());
                actions.clicked_ui = true;
                false
            }
            ConfirmSlot::Delete => {
                actions.delete_save_slot = Some(meta.slot_id.clone());
                actions.small_click = true;
                false
            }
            ConfirmSlot::Load => {
                actions.load_save_slot = Some(meta.slot_id.clone());
                state.show_save_panel = false;
                actions.clicked_ui = true;
                true
            }
        }
    } else if cancel_clicked {
        state.save_confirmation = None;
        actions.small_click = true;
        false
    } else {
        false
    }
}
