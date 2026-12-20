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
        format!("{gesture}：定位并轮换本城货源（共 {count} 处）")
    } else {
        format!("{gesture}：定位到本城实物货源")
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
            ui.label(RichText::new(format!("· {}品质 · 共 {total} 件", quality.label())).color(quality_color(quality)));
        });

        let ready_text = if reserve_available > 0 {
            format!(
                "本城可立即领取：{available} 件（实物 {} · 账本暂存 {}）",
                stock.physical_available, reserve_available
            )
        } else {
            format!("本城可立即领取：{available} 件")
        };
        if available > 0 {
            ui.colored_label(COLOR_READY, ready_text);
        } else {
            ui.weak(ready_text);
        }

        if placeable || stock.deployed > 0 {
            ui.label(format!("已摆放：{} 件", stock.deployed));
        }

        let busy_text = format!("已占用：{} 件 · 搬运中：{} 件", reserved, stock.in_transit);
        if busy > 0 {
            ui.colored_label(COLOR_BUSY, busy_text);
        } else {
            ui.weak(busy_text);
        }

        if stock.opened_or_expired > 0 {
            ui.weak(format!("已开封或过期：{} 件（不可整件领取）", stock.opened_or_expired));
        }
        if stock.food_portions > 0 {
            let mut food = format!("可供用餐 {} 份", stock.food_portions);
            if stock.camp_portions > 0 {
                food.push_str(&format!("，其中营地 {} 份", stock.camp_portions));
            }
            ui.colored_label(COLOR_READY, food);
            if let Some(h) = hours_left {
                let color = if h <= 24 { COLOR_BUSY } else { ui.visuals().text_color() };
                ui.colored_label(color, format!("最早一批将在 {h} 小时内过期"));
            }
        }

        ui.separator();
        if !targets.is_empty() {
            ui.label(RichText::new("本城实物位置").strong());
            for source in targets.iter().take(MAX_VISIBLE_SOURCES) {
                let active = Some(source.entity) == active_entity;
                let marker = if active { "▶" } else { "•" };
                let expiry = if source.soonest { " · 最早过期" } else { "" };
                let line = format!("{marker} {} ×{}{expiry}", source.label, source.units);
                if active {
                    ui.colored_label(GOLD, line);
                } else {
                    ui.label(line);
                }
            }
            if targets.len() > MAX_VISIBLE_SOURCES {
                ui.weak(format!(
                    "……另有 {} 处可领货源",
                    targets.len() - MAX_VISIBLE_SOURCES
                ));
            }
            if let (Some(idx), Some(target)) = (current_idx, active_target) {
                if targets.len() > 1 {
                    ui.weak(format!("当前定位：{}（{}/{}）", target.label, idx + 1, targets.len()));
                } else {
                    ui.weak(format!("当前定位：{}", target.label));
                }
            }
        } else if reserve_available > 0 {
            ui.weak("实物货源：无（仅账本暂存）");
        } else {
            ui.weak("实物货源：暂无本城可立即领取的地面或仓柜存货");
        }

        ui.separator();
        let can_locate = !targets.is_empty();
        if let Some(hint) = tonic {
            ui.label(hint);
            ui.colored_label(GOLD, "按住 Shift 左键使用这一品质的补剂");
        }
        if scroll {
            ui.colored_label(GOLD, "左键研读一张卷轴");
            if can_locate { ui.weak(locate_hint("右键", targets.len())); }
        } else if seed {
            ui.label(sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description"));
            ui.colored_label(GOLD, "左键：使用种子解锁作物");
            if can_locate {
                ui.weak(locate_hint("右键", targets.len()));
            }
        } else if can_place {
            ui.colored_label(GOLD, "左键：放置这一品质的成品");
            if can_locate {
                ui.weak(locate_hint("右键", targets.len()));
            } else if reserve_available > 0 {
                ui.weak("仅账本暂存，无实体货源可定位");
            }
        } else if can_locate {
            ui.colored_label(GOLD, locate_hint("左键 / 右键", targets.len()));
        } else {
            ui.weak("暂无可定位的本城可领货源");
        }
    });
}
