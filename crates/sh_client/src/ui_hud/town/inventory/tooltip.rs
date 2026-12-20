use sh_assets::i18n as lang;
use super::super::GOLD;
use super::locate::LocateTarget;
use sh_sim::town::InventoryLine;
use egui::{Color32, Response, RichText};
use sh_sim::storage::ItemQuality;

const MAX_VISIBLE_SOURCES: usize = 6;
const COLOR_READY: Color32 = Color32::from_rgb(161, 226, 115);
const COLOR_BUSY: Color32 = Color32::from_rgb(245, 198, 110);

//按品质配色区分名称与标签。
fn quality_color(quality: ItemQuality) -> Color32 {
    match quality {
        ItemQuality::Normal => Color32::WHITE,
        ItemQuality::Fine => Color32::from_rgb(107, 233, 231),
        ItemQuality::Excellent => Color32::from_rgb(206, 113, 210),
        ItemQuality::Masterwork => Color32::from_rgb(221, 176, 99),
    }
}


//根据本城可定位货源数量生成简明操作提示。
fn locate_hint(gesture: &str, count: usize) -> String {
    if count > 1 {
        lang::trf("ui.hud.location_rotation_city_s_cargo", &[format_args!("{gesture}"), format_args!("{count}")])
    } else {
        lang::trf("ui.hud.we_ve_located_city_s", &[format_args!("{gesture}")])
    }
}

//展示单格物品的品质、不重复统计分项、本城可领实物位置及独立操作手势。
#[allow(clippy::too_many_arguments)]
pub(super) fn show(
    response: Response,
    name: &str,
    quality: ItemQuality,
    placeable: bool,
    seed: bool,
    scroll: bool,
    tonic: Option<String>,
    can_place: bool,
    stock: &InventoryLine,
    hours_left: Option<u64>,
    targets: &[LocateTarget],
    current_idx: Option<usize>,
) {
    let available = stock.available;
    let reserve_available = available - stock.physical_available;
    let total = stock.count;
    let busy = total.saturating_sub(available + stock.deployed + stock.opened_or_expired);
    let reserved = busy.saturating_sub(stock.in_transit);
    let active_target = current_idx.and_then(|idx| targets.get(idx));
    let active_entity = active_target.map(|t| t.entity);

    response.on_hover_ui(|ui| {
        ui.horizontal(|ui| {
            ui.label(RichText::new(name).strong().color(quality_color(quality)));
            ui.label(RichText::new(lang::trf("ui.hud.quality_total_items", &[format_args!("{}", quality.label()), format_args!("{total}")])).color(quality_color(quality)));
        });

        let ready_text = if reserve_available > 0 {
            lang::trf("ui.hud.s_available_city_immediately_kind", &[format_args!("{available}"),
                    format_args!("{}", stock.physical_available),
                    format_args!("{}", reserve_available)])
        } else {
            lang::trf("ui.hud.s_available_city_immediately_items", &[format_args!("{available}")])
        };
        if available > 0 {
            ui.colored_label(COLOR_READY, ready_text);
        } else {
            ui.weak(ready_text);
        }

        if placeable || stock.deployed > 0 {
            ui.label(lang::trf("ui.hud.s_set_items", &[format_args!("{}", stock.deployed)]));
        }

        let busy_text = lang::trf("ui.hud.occupied_items_moving_items", &[format_args!("{}", reserved), format_args!("{}", stock.in_transit)]);
        if busy > 0 {
            ui.colored_label(COLOR_BUSY, busy_text);
        } else {
            ui.weak(busy_text);
        }

        if stock.opened_or_expired > 0 {
            ui.weak(lang::trf("ui.hud.closed_expired_collectable_package", &[format_args!("{}", stock.opened_or_expired)]));
        }
        if stock.food_portions > 0 {
            let mut food = lang::trf("ui.hud.food_availability_grandpa", &[format_args!("{}", stock.food_portions)]);
            if stock.camp_portions > 0 {
                food.push_str(&lang::trf("ui.hud.which_camps_grandpa", &[format_args!("{}", stock.camp_portions)]));
            }
            ui.colored_label(COLOR_READY, food);
            if let Some(h) = hours_left {
                let color = if h <= 24 { COLOR_BUSY } else { ui.visuals().text_color() };
                ui.colored_label(color, lang::trf("ui.hud.first_batch_will_expire_within", &[format_args!("{h}")]));
            }
        }

        ui.separator();
        if !targets.is_empty() {
            ui.label(RichText::new(lang::tr("ui.hud.physical_location_city")).strong());
            for source in targets.iter().take(MAX_VISIBLE_SOURCES) {
                let active = Some(source.entity) == active_entity;
                let marker = if active { "▶" } else { "•" };
                let expiry = if source.soonest { lang::tr("ui.hud.first_expiry") } else { "" };
                let line = format!("{marker} {} ×{}{expiry}", source.label, source.units);
                if active {
                    ui.colored_label(GOLD, line);
                } else {
                    ui.label(line);
                }
            }
            if targets.len() > MAX_VISIBLE_SOURCES {
                ui.weak(lang::trf("ui.hud.s_more_source_goods_available", &[format_args!("{}", targets.len() - MAX_VISIBLE_SOURCES)]));
            }
            if let (Some(idx), Some(target)) = (current_idx, active_target) {
                if targets.len() > 1 {
                    ui.weak(lang::trf("ui.hud.current_positioning_2", &[format_args!("{}", target.label),
                        format_args!("{}", idx + 1),
                        format_args!("{}", targets.len())]));
                } else {
                    ui.weak(lang::trf("ui.hud.current_positioning", &[format_args!("{}", target.label)]));
                }
            }
        } else if reserve_available > 0 {
            ui.weak(lang::tr("ui.hud.physical_source_none_bookbook_only"));
        } else {
            ui.weak(lang::tr("ui.hud.physical_sources_immediate_ground_warehouse"));
        }

        ui.separator();
        let can_locate = !targets.is_empty();
        if let Some(hint) = tonic {
            ui.label(hint);
            ui.colored_label(GOLD, lang::tr("ui.hud.hold_shift_left_use_quality"));
        }
        if scroll {
            ui.colored_label(GOLD, lang::tr("ui.hud.left_key_study_scroll"));
            if can_locate { ui.weak(locate_hint(lang::tr("ui.hud.right_2"), targets.len())); }
        } else if seed {
            ui.label(sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description"));
            ui.colored_label(GOLD, lang::tr("ui.hud.left_unlock_crops_seeds"));
            if can_locate {
                ui.weak(locate_hint(lang::tr("ui.hud.right_2"), targets.len()));
            }
        } else if can_place {
            ui.colored_label(GOLD, lang::tr("ui.hud.left_finished_product_places_quality"));
            if can_locate {
                ui.weak(locate_hint(lang::tr("ui.hud.right_2"), targets.len()));
            } else if reserve_available > 0 {
                ui.weak(lang::tr("ui.hud.only_books_kept_physical_source"));
            }
        } else if can_locate {
            ui.colored_label(GOLD, locate_hint(lang::tr("ui.hud.left_right"), targets.len()));
        } else {
            ui.weak(lang::tr("ui.hud.we_t_locate_city_now"));
        }
    });
}
