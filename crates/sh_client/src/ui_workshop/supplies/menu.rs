use sh_assets::i18n as lang;
use super::{RecipeView, Supplier, WorkshopTarget, level_summary, yield_summary};
use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use egui::{Color32, CursorIcon, Frame, Margin, RichText, ScrollArea, Sense, Stroke, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{ResolvedIngredient, ResourceId};

impl RecipeView<'_> {
    //绘制右键候选菜单，按物品、工坊、等级、净产量和工作台状态区分各制作方式。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn supplier_menu(
        &self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, ing: &ResolvedIngredient,
        choices: &[ResourceId], suppliers: &[Supplier<'_>], n: u32, missing: u32, extra: u32,
    ) -> Option<WorkshopTarget> {
        //卡片整行接收点击，窄窗口下为弹窗边框和滚动条留出空间。
        ui.style_mut().interaction.selectable_labels = false;
        let screen = ui.ctx().screen_rect();
        let width = (screen.width() - 32.0).clamp(0.0, 480.0);
        ui.set_min_width(width.min(340.0));
        ui.set_max_width(width);
        ui.label(RichText::new(lang::trf("ui.workshop.select_how_make_total_plant", &[format_args!("{}", ing.label), format_args!("{}", suppliers.len())]))
            .size(15.0).strong().color(Color32::from_rgb(255, 210, 90)));
        let summary = if n == 0 {
            lang::tr("ui.workshop.current_target_completed_selects_only").to_owned()
        } else if extra > 0 {
            lang::trf("ui.workshop.expected_items_click_prefill_confirm", &[format_args!("{extra}")])
        } else if missing > 0 {
            lang::trf("ui.workshop.yet_available_expected_completion_finished", &[format_args!("{missing}")])
        } else {
            lang::trf("ui.workshop.s_enough_batch_click_only", &[format_args!("{n}")])
        };
        ui.label(RichText::new(summary).size(12.0).color(Color32::from_gray(190)));
        ui.separator();
        if suppliers.is_empty() {
            ui.label(RichText::new(lang::tr("ui.workshop.we_don_t_have_any")).size(13.0).color(Color32::from_gray(170)));
            return None;
        }
        let height = (screen.height() - ui.min_rect().height() - 36.0).clamp(0.0, 360.0);
        let chosen = ScrollArea::vertical().id_salt(("supplier_menu", self.owner, ing.label.as_str(), choices))
            .max_height(height).show(ui, |ui| {
                let mut chosen = None;
                for (idx, cand) in suppliers.iter().enumerate() {
                    if self.supplier_card(ui, tex, assets, choices, idx, cand, extra) {
                        chosen = Some(self.supplier_target(cand, extra));
                    }
                    ui.add_space(4.0);
                }
                chosen
            }).inner;
        if chosen.is_some() { ui.close_menu(); }
        chosen
    }

    //绘制单条候选卡片，点击后返回选中状态。
    #[allow(clippy::too_many_arguments)]
    fn supplier_card(
        &self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
        choices: &[ResourceId], idx: usize, cand: &Supplier<'_>, extra: u32,
    ) -> bool {
        let card_id = ui.id().with(("supplier_opt", cand.recipe.job, &cand.recipe.id, cand.item));
        let hovered = ui.ctx().data(|d| d.get_temp::<bool>(card_id).unwrap_or(false));
        let fill = if hovered { Color32::from_rgb(76, 68, 54) }
            else if idx == 0 { Color32::from_rgb(56, 51, 40) }
            else { Color32::from_rgb(44, 40, 33) };
        let border = if hovered { Color32::from_rgb(220, 184, 96) }
            else if idx == 0 { Color32::from_rgb(155, 130, 74) }
            else { Color32::from_rgb(84, 75, 58) };
        let inner = Frame::NONE.fill(fill).stroke(Stroke::new(1.0_f32, border)).inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
            ui.set_min_width(ui.available_width().min(320.0));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let icon_path = self.world.resources.get(cand.item).icon_path.as_deref()
                        .or_else(|| (!cand.recipe.icon_path.is_empty()).then_some(cand.recipe.icon_path.as_str()));
                    let (icon_rect, _) = ui.allocate_exact_size(Vec2::splat(30.0), Sense::hover());
                    if let Some(texture) = icon_path.and_then(|p| tex.get_or_load_icon(ui.ctx(), assets, p)) {
                        skin::icon(ui, &texture, icon_rect, Color32::WHITE);
                    }
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new(cand.item_name).size(14.0).strong().color(Color32::WHITE));
                            if idx == 0 { ui.label(RichText::new(lang::tr("ui.workshop.preferred")).size(12.0).color(Color32::from_rgb(255, 210, 90))); }
                            if cand.byproduct { ui.label(RichText::new(lang::tr("ui.workshop.byproducts")).size(12.0).color(Color32::from_rgb(170, 200, 235))); }
                            if cand.parent_cycle { ui.label(RichText::new(lang::tr("ui.workshop.reciprocal_materials")).size(12.0).color(Color32::from_rgb(245, 175, 85))); }
                            if choices.len() > 1 {
                                let qty = self.stock[cand.item.0 as usize];
                                ui.label(RichText::new(lang::trf("ui.workshop.inventory", &[format_args!("{qty}")])).size(12.0).color(Color32::from_gray(180)));
                            }
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            let job = self.world.job_display_name(self.owner, cand.recipe.job);
                            ui.label(RichText::new(lang::trf("ui.workshop.workshops", &[format_args!("{job}"), format_args!("{}", cand.recipe.name)]))
                                .size(13.0).color(Color32::from_rgb(228, 222, 208)));
                            let level_color = if cand.staff_ready() { Color32::from_rgb(145, 228, 125) } else { Color32::LIGHT_RED };
                            ui.label(RichText::new(level_summary(cand, job)).size(12.0).color(level_color));
                        });
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new(yield_summary(cand)).size(12.0).color(Color32::from_rgb(205, 212, 220)));
                            if extra > 0 {
                                let qty = extra.div_ceil(cand.net);
                                let text = if qty > 99 { lang::trf("ui.workshop.need_completed_approved_pre_filled", &[format_args!("{qty}")]) } else { lang::trf("ui.workshop.need_completed_batch", &[format_args!("{qty}")]) };
                                ui.label(RichText::new(text).size(12.0).color(Color32::from_rgb(255, 214, 110)));
                            } else {
                                ui.label(RichText::new(lang::tr("ui.workshop.view_formulas_only")).size(12.0).color(Color32::from_gray(165)));
                            }
                        });
                        let bench_color = if cand.bench_ready { Color32::from_rgb(165, 205, 160) } else { Color32::LIGHT_RED };
                        ui.label(RichText::new(&cand.bench_text).size(12.0).color(bench_color));
                    });
                });
            });
        let row_resp = ui.interact(inner.response.rect, card_id, Sense::click()).on_hover_cursor(CursorIcon::PointingHand);
        ui.ctx().data_mut(|d| d.insert_temp(card_id, row_resp.hovered()));
        crate::ui_build_designer::list_clicked(&row_resp)
    }
}
