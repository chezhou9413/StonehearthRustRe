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
        return "不足 1 小时".to_owned();
    }
    let hours = rem_ticks.div_ceil(ticks_per_hour);
    let days = hours / 24;
    let rem_h = hours % 24;
    if days == 0 {
        format!("约 {hours} 小时")
    } else if rem_h == 0 {
        format!("约 {days} 天")
    } else {
        format!("约 {days} 天 {rem_h} 小时")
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
    ui.label(RichText::new(format!("品质 {}", grade.label())).color(color));

    if let Some(author) = world.maker_name(maker) {
        let line = match author {
            ItemAuthor::Crafter(name) => format!("制作者 {name}"),
            ItemAuthor::Town(name) => format!("产地 {name}"),
        };
        ui.label(line);
    }

    if voxels > 0 {
        if stock.total > 1 {
            ui.label(format!(
                "余料 每件可砌 {voxels} 格（共 {} 格）",
                u32::from(voxels) * stock.total
            ));
        } else {
            ui.label(format!("余料 可砌 {voxels} 格"));
        }
        if stock.box_fragment {
            ui.weak("可用 0 件（余料不可整件领取）");
            if stock.occupied > 0 {
                ui.colored_label(COLOR_BUSY, format!("占用 {} 件", stock.occupied));
            }
        } else {
            let unreserved = stock.total.saturating_sub(stock.occupied);
            ui.weak(format!("可用 0 件可整件领取（未预约余料 {unreserved} 件）"));
            if stock.occupied > 0 {
                ui.colored_label(COLOR_BUSY, format!("占用 {} 件", stock.occupied));
            } else {
                ui.weak("占用 0 件");
            }
        }
    } else {
        let free_text = format!("可领取 {} 件", stock.free);
        if stock.free > 0 {
            ui.colored_label(COLOR_READY, free_text);
        } else {
            ui.weak(free_text);
        }
        let occupied_text = format!("占用 {} 件", stock.occupied);
        if stock.occupied > 0 {
            ui.colored_label(COLOR_BUSY, occupied_text);
        } else {
            ui.weak(occupied_text);
        }
        if stock.unusable_food > 0 {
            ui.weak(format!("不可整件领取 {} 件（已开封或过期）", stock.unusable_food));
        }
    }

    if def.meta.food.is_some() && stock.food.portions_full > 0 {
        let portions = if stock.total == 1 {
            if stock.food.opened > 0 {
                format!("剩余份数 {}/{} 份（已开封）", stock.food.portions_left, stock.food.portions_full)
            } else {
                format!("剩余份数 {}/{} 份", stock.food.portions_left, stock.food.portions_full)
            }
        } else if stock.food.opened > 0 {
            format!(
                "剩余份数 共 {}/{} 份（含 {} 件已开封）",
                stock.food.portions_left, stock.food.portions_full, stock.food.opened
            )
        } else {
            format!("剩余份数 共 {}/{} 份", stock.food.portions_left, stock.food.portions_full)
        };
        ui.label(portions);
    }

    let decay = def.meta.decay.as_deref();
    let prefix = if decay.is_some_and(|d| d.rotten.is_none()) { "分解倒计时" } else { "保质期" };
    if let (Some(min_at), Some(max_at)) = (stock.food.min_expires_at, stock.food.max_expires_at) {
        let min_text = format_remaining_hours(min_at.saturating_sub(world.tick_count));
        let max_text = format_remaining_hours(max_at.saturating_sub(world.tick_count));
        if min_text == max_text {
            ui.label(format!("{prefix} 剩余 {min_text}"));
        } else {
            ui.label(format!("{prefix} 最早 {min_text}，最晚 {max_text}"));
        }
        if stock.food.decaying > 0 {
            let desc = decay.and_then(|d| d.description.as_deref());
            let warn = match (stock.total == 1, desc) {
                (true, Some(d)) => format!("变质状态 临近变质（{d}）"),
                (true, None) => "变质状态 临近变质".to_owned(),
                (false, Some(d)) => format!("变质状态 {} 件临近变质（{d}）", stock.food.decaying),
                (false, None) => format!("变质状态 {} 件临近变质", stock.food.decaying),
            };
            ui.colored_label(COLOR_BUSY, warn);
        }
        if stock.food.expired > 0 {
            ui.colored_label(Color32::LIGHT_RED, format!("已过期 {} 件（不可整件领取）", stock.food.expired));
        }
    } else if stock.food.expired > 0 {
        ui.colored_label(Color32::LIGHT_RED, format!("{prefix} 已过期（共 {} 件）", stock.food.expired));
    } else if def.meta.food.is_some() {
        ui.weak(if decay.is_none() { "保质期 不会腐坏" } else { "保质期 无腐败计时" });
    }

    if usable && stock.source.is_some() {
        if let Some(t) = world.resources.tonics().find(kind) {
            ui.label(crate::ui_hud::tonics::description(world.resources.tonics(), t));
            let hint = if def.meta.furniture.is_some() { "点击放置，按住 Shift 点击使用一瓶" } else { "点击使用一瓶" };
            ui.colored_label(Color32::GOLD, hint);
        } else if world.resources.encounters.scrolls.contains_key(&kind) {
            ui.colored_label(Color32::GOLD, "点击研读一张卷轴");
        } else {
            ui.colored_label(Color32::GOLD, if seed { "点击使用种子" } else { "点击放置" });
        }
    } else if usable && stock.free == 0 {
        ui.weak("当前无可用件数，暂不可领取");
    } else if !own {
        ui.weak("其他城镇库存（只读）");
    }
}
