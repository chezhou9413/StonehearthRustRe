use sh_assets::i18n as lang;
use egui::{Align2, Color32, Rect, RichText, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::promotion_pickup::{PromotionOption, PromotionStage};
use sh_sim::{Citizen, GameWorld, JobId};

use crate::ui_assets::UiTextures;
use crate::ui_hud::skin;
use crate::ui_jobs::perks;

//底部说明与转职条件随窗口宽度自适应分栏，各自独立滚动且专长行保持单行横向滚动。
pub(super) fn details(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, area: Rect, world: &GameWorld,
    c: &Citizen, job: JobId, option: &PromotionOption) {
    let Some(def) = world.job_definition(c.owner, job) else { return };
    let gap = 16.0;
    let col_w = ((area.width() - gap) * 0.5).max(160.0);
    let left = Rect::from_min_size(area.min, vec2(col_w, area.height()));
    let right = Rect::from_min_size(pos2(left.right() + gap, area.top()), vec2(col_w, area.height()));

    let perks_h = 88.0_f32.min(left.height() * 0.48);
    let desc_rect = Rect::from_min_max(left.min, pos2(left.right(), (left.bottom() - perks_h - 4.0).max(left.top() + 64.0)));
    let perks_rect = Rect::from_min_max(pos2(left.left(), desc_rect.bottom() + 4.0), left.max);

    skin::region(ui, desc_rect, |ui| {
        let title = if job == c.job { lang::trf("ui.jobs.current_occupation", &[format_args!("{}", def.display_name)]) }
            else { lang::trf("ui.jobs.selected", &[format_args!("{}", def.display_name)]) };
        let title_color = Color32::from_rgb(255, 192, 0);
        let (title_r, title_resp) = ui.allocate_exact_size(vec2(desc_rect.width(), 26.0), Sense::hover());
        skin::fitted_caption(ui, title_r, Align2::LEFT_CENTER, &title, 21.0, 14.0, title_color);
        title_resp.on_hover_text(&title);
        egui::ScrollArea::vertical()
            .id_salt(("job_info", c.id, job))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                ui.set_max_width((desc_rect.width() - 16.0).max(100.0));
                ui.add(egui::Label::new(RichText::new(&def.description).size(15.0)).wrap());
            });
    });

    skin::region(ui, perks_rect, |ui| {
        egui::ScrollArea::horizontal()
            .id_salt(("job_perks", c.id, job))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                perks::ability_icons_row(ui, tex, assets, world, c, job);
            });
    });

    skin::region(ui, right, |ui| {
        let req_title = t("stonehearth.ui.game.promotion_tree.requires");
        let (title_r, _) = ui.allocate_exact_size(vec2(right.width(), 26.0), Sense::hover());
        skin::fitted_caption(ui, title_r, Align2::LEFT_CENTER, &req_title, 21.0, 14.0, Color32::from_rgb(255, 192, 0));
        egui::ScrollArea::vertical()
            .id_salt(("job_requires", c.id, job))
            .auto_shrink([false, false])
            .show(ui, |ui| {
                let text_w = (right.width() - 18.0).max(100.0);
                ui.set_max_width(text_w);
                let stage = c.promotion_stage(job);
                let info_color = Color32::from_rgb(122, 220, 248);
                if c.job == job {
                    ui.add(egui::Label::new(RichText::new(lang::tr("ui.jobs.currently_profession")).size(15.0).color(Color32::LIGHT_GREEN)).wrap());
                } else if let Some(stage) = stage {
                    let note = match stage {
                        PromotionStage::Waiting => super::waiting_note(option),
                        PromotionStage::Collecting => lang::tr("ui.jobs.going_collect_transfer_re_appointment"),
                        PromotionStage::Changing => lang::tr("ui.jobs.transfer_ceremony_under_way_will"),
                    };
                    ui.add(egui::Label::new(RichText::new(note).size(15.0).color(info_color)).wrap());
                } else if option.reason.is_none() {
                    let hint = lang::tr("ui.jobs.please_click_seal_right_appointment");
                    ui.add(egui::Label::new(RichText::new(hint).size(15.0).color(Color32::LIGHT_GREEN)).wrap());
                } else if let Some(reason) = &option.reason {
                    ui.add(egui::Label::new(RichText::new(reason).size(15.0).color(Color32::LIGHT_RED)).wrap());
                }
                ui.add_space(4.0);
                if let Some(id) = def.talisman_resource {
                    let tool = world.resources.get(id);
                    let icon_sz = if right.width() < 460.0 { 52.0 } else { 64.0 };
                    ui.horizontal(|ui| {
                        if let Some(image) = tool.icon_path.as_deref().and_then(|p| tex.get_or_load_icon(ui.ctx(), assets, p)) {
                            crate::ui_shell_kit::ui_icon_contain(ui, &image, Vec2::splat(icon_sz));
                        }
                        ui.vertical(|ui| {
                            ui.set_max_width((text_w - icon_sz - 12.0).max(90.0));
                            let (tint, tool_line) = if c.job == job {
                                (Color32::LIGHT_GREEN, lang::trf("ui.jobs.current_occupation_held", &[format_args!("{}", tool.display_name)]))
                            } else if let Some(stage) = stage {
                                let state = match stage {
                                    PromotionStage::Waiting if option.waiting_level => lang::tr("ui.jobs.waiting_level_title"),
                                    PromotionStage::Waiting => lang::tr("ui.jobs.waiting_receipt"),
                                    PromotionStage::Collecting => lang::tr("ui.jobs.going_collect"),
                                    PromotionStage::Changing => lang::tr("ui.jobs.received_transfer_ceremony_under_way"),
                                };
                                (info_color, format!("{}（{state}）", tool.display_name))
                            } else if option.in_transit > 0 {
                                (Color32::LIGHT_GREEN, lang::trf("ui.jobs.receivable_way", &[format_args!("{}", tool.display_name),
                                    format_args!("{}", option.tools),
                                    format_args!("{}", option.in_transit)]))
                            } else if option.tools > 0 {
                                (Color32::LIGHT_GREEN, lang::trf("ui.jobs.receivable", &[format_args!("{}", tool.display_name), format_args!("{}", option.tools)]))
                            } else {
                                (Color32::from_rgb(248, 194, 82), lang::trf("ui.jobs.available_commissioning", &[format_args!("{}", tool.display_name)]))
                            };
                            ui.add(egui::Label::new(RichText::new(tool_line).color(tint).size(16.0)).wrap());
                            if !def.requirements.is_empty() {
                                ui.add(egui::Label::new(RichText::new(&def.requirements).size(14.5)).wrap());
                            }
                        });
                    });
                } else if !def.requirements.is_empty() {
                    ui.add(egui::Label::new(RichText::new(&def.requirements).size(14.5)).wrap());
                }
                if let Some(rule) = world.promotion_requirement(c, job) && rule.parent != JobId::Worker
                    && let Some(parent_def) = world.job_definition(c.owner, rule.parent) {
                    ui.add_space(8.0);
                    let (level, reached) = (rule.required, rule.reached);
                    let text = t("stonehearth.ui.game.promotion_tree.parent_level")
                        .replace("[str(parent_level)]", &level.to_string()).replace("[str(parent_name)]", &parent_def.display_name);
                    let tint = if rule.met() { Color32::LIGHT_GREEN } else { Color32::LIGHT_RED };
                    let note = if rule.returning {
                        lang::tr("ui.jobs.satisfactory_had_worked_profession").to_string()
                    } else if rule.met() {
                        lang::trf("ui.jobs.satisfactory_achieved_levels", &[format_args!("{reached}")])
                    } else {
                        lang::trf("ui.jobs.met_current_levels", &[format_args!("{reached}"), format_args!("{level}")])
                    };
                    ui.add(egui::Label::new(RichText::new(format!("{text}　{note}")).color(tint).size(15.0)).wrap());
                }
            });
    });
}
