use sh_assets::i18n as lang;
use super::*;

//按品质配色区分物品名和品质标签。
fn quality_color(quality: ItemQuality) -> Color32 {
    match quality {
        ItemQuality::Normal => Color32::WHITE,
        ItemQuality::Fine => Color32::from_rgb(107, 233, 231),
        ItemQuality::Excellent => Color32::from_rgb(206, 113, 210),
        ItemQuality::Masterwork => Color32::from_rgb(221, 176, 99),
    }
}


//将剩余步数换算为游戏内小时或天数。
fn format_remaining_hours(rem_ticks: u64) -> String {
    let ticks_per_hour = (SIM_SECONDS_PER_HOUR / FIXED_TICK_DT + 0.5) as u64;
    if rem_ticks < ticks_per_hour {
        return lang::tr("ui.hud.less_than_hour").to_owned();
    }
    let hours = rem_ticks.div_ceil(ticks_per_hour);
    let days = hours / 24;
    let rem_h = hours % 24;
    if days == 0 {
        lang::trf("ui.hud.approximately_hours", &[format_args!("{hours}")])
    } else if rem_h == 0 {
        lang::trf("ui.hud.approximately_days", &[format_args!("{days}")])
    } else {
        lang::trf("ui.hud.approximately_days_hours", &[format_args!("{days}"), format_args!("{rem_h}")])
    }
}

//绘制物品卡悬停详情，仅展示当前实际可获取的数量、品质、制作者、余料和食物信息。
pub(super) fn show_tooltip(
    ui: &mut Ui,
    world: &GameWorld,
    key: StockKey,
    stock: &Stock,
    own: bool,
    seed: bool,
    usable: bool,
) {
    let (kind, grade, maker, voxels) = key;
    let def = world.resources.get(kind);
    let color = quality_color(grade);
    ui.horizontal(|ui| {
        ui.label(RichText::new(&def.display_name).strong().color(color));
        ui.label(RichText::new(format!("×{}", stock.total)).color(color));
    });
    ui.label(RichText::new(lang::trf("ui.hud.quality_2", &[format_args!("{}", grade.label())])).color(color));

    if let Some(author) = world.maker_name(maker) {
        let line = match author {
            ItemAuthor::Crafter(name) => lang::trf("ui.hud.producer", &[format_args!("{name}")]),
            ItemAuthor::Town(name) => lang::trf("ui.hud.land_origin", &[format_args!("{name}")]),
        };
        ui.label(line);
    }

    if voxels > 0 {
        if stock.total > 1 {
            ui.label(lang::trf("ui.hud.rest_every_piece_total_blocks", &[format_args!("{voxels}"), format_args!("{}", u32::from(voxels) * stock.total)]));
        } else {
            ui.label(lang::trf("ui.hud.s_good_blocks", &[format_args!("{voxels}")]));
        }
        if stock.box_fragment {
            ui.weak(lang::tr("ui.hud.available_items_receivable_package"));
            if stock.occupied > 0 {
                ui.colored_label(COLOR_BUSY, lang::trf("ui.hud.occupation_items", &[format_args!("{}", stock.occupied)]));
            }
        } else {
            let unreserved = stock.total.saturating_sub(stock.occupied);
            ui.weak(lang::trf("ui.hud.pieces_available_collection_whole_unscheduled", &[format_args!("{unreserved}")]));
            if stock.occupied > 0 {
                ui.colored_label(COLOR_BUSY, lang::trf("ui.hud.occupation_items", &[format_args!("{}", stock.occupied)]));
            } else {
                ui.weak(lang::tr("ui.hud.occupation_items_2"));
            }
        }
    } else {
        let free_text = lang::trf("ui.hud.receivable_items", &[format_args!("{}", stock.free)]);
        if stock.free > 0 {
            ui.colored_label(COLOR_READY, free_text);
        } else {
            ui.weak(free_text);
        }
        let occupied_text = lang::trf("ui.hud.occupation_items", &[format_args!("{}", stock.occupied)]);
        if stock.occupied > 0 {
            ui.colored_label(COLOR_BUSY, occupied_text);
        } else {
            ui.weak(occupied_text);
        }
        if stock.unusable_food > 0 {
            ui.weak(lang::trf("ui.hud.available_package_opened_expired", &[format_args!("{}", stock.unusable_food)]));
        }
    }

    if def.meta.food.is_some() && stock.food.portions_full > 0 {
        let portions = if stock.total == 1 {
            if stock.food.opened > 0 {
                lang::trf("ui.hud.number_copies_remaining_opened", &[format_args!("{}", stock.food.portions_left), format_args!("{}", stock.food.portions_full)])
            } else {
                lang::trf("ui.hud.number_copies_remaining_grandpa", &[format_args!("{}", stock.food.portions_left), format_args!("{}", stock.food.portions_full)])
            }
        } else if stock.food.opened > 0 {
            lang::trf("ui.hud.number_remaining_copies_incl_closed", &[format_args!("{}", stock.food.portions_left),
                    format_args!("{}", stock.food.portions_full),
                    format_args!("{}", stock.food.opened)])
        } else {
            lang::trf("ui.hud.number_remaining_copies_grandpa", &[format_args!("{}", stock.food.portions_left), format_args!("{}", stock.food.portions_full)])
        };
        ui.label(portions);
    }

    let decay = def.meta.decay.as_deref();
    let prefix = if decay.is_some_and(|d| d.rotten.is_none()) { lang::tr("ui.hud.breakdown_countdown") } else { lang::tr("ui.hud.validation_period") };
    if let (Some(min_at), Some(max_at)) = (stock.food.min_expires_at, stock.food.max_expires_at) {
        let min_text = format_remaining_hours(min_at.saturating_sub(world.tick_count));
        let max_text = format_remaining_hours(max_at.saturating_sub(world.tick_count));
        if min_text == max_text {
            ui.label(lang::trf("ui.hud.remaining", &[format_args!("{prefix}"), format_args!("{min_text}")]));
        } else {
            ui.label(lang::trf("ui.hud.first_latest", &[format_args!("{prefix}"), format_args!("{min_text}"), format_args!("{max_text}")]));
        }
        if stock.food.decaying > 0 {
            let desc = decay.and_then(|d| d.description.as_deref());
            let warn = match (stock.total == 1, desc) {
                (true, Some(d)) => lang::trf("ui.hud.degenerative_state_approaching_degenerative_2", &[format_args!("{d}")]),
                (true, None) => lang::tr("ui.hud.degenerative_state_approaching_degenerative").to_owned(),
                (false, Some(d)) => lang::trf("ui.hud.degenerate_status_s_getting_worse_2", &[format_args!("{}", stock.food.decaying), format_args!("{d}")]),
                (false, None) => lang::trf("ui.hud.degenerate_status_s_getting_worse", &[format_args!("{}", stock.food.decaying)]),
            };
            ui.colored_label(COLOR_BUSY, warn);
        }
        if stock.food.expired > 0 {
            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.hud.expired_collectable_package", &[format_args!("{}", stock.food.expired)]));
        }
    } else if stock.food.expired > 0 {
        ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.hud.expired_total_items", &[format_args!("{prefix}"), format_args!("{}", stock.food.expired)]));
    } else if def.meta.food.is_some() {
        ui.weak(if decay.is_none() { lang::tr("ui.hud.won_t_corrupt") } else { lang::tr("ui.hud.preserve_term_corruption_time") });
    }

    if usable && stock.source.is_some() {
        if let Some(t) = world.resources.tonics().find(kind) {
            ui.label(crate::ui_hud::tonics::description(world.resources.tonics(), t));
            let hint = if def.meta.furniture.is_some() { lang::tr("ui.hud.click_place_hold_down_shift") } else { lang::tr("ui.hud.click_use_bottle") };
            ui.colored_label(Color32::GOLD, hint);
        } else if world.resources.encounters.scrolls.contains_key(&kind) {
            ui.colored_label(Color32::GOLD, lang::tr("ui.hud.click_look_scroll"));
        } else {
            ui.colored_label(Color32::GOLD, if seed { lang::tr("ui.hud.click_use_torrents") } else { lang::tr("ui.hud.click_place") });
        }
    } else if usable && stock.free == 0 {
        ui.weak(lang::tr("ui.hud.currently_available_items_available"));
    } else if !own {
        ui.weak(lang::tr("ui.hud.other_municipal_stocks_read_only"));
    }
}
