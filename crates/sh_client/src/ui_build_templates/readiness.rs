use sh_sim::storage::ItemQuality;

//右侧状态徽章宽度
const BADGE_WIDTH: f32 = 65.0;
//标题名称与状态徽章之间的间距
const BADGE_GAP: f32 = 4.0;
//绘制徽章前为名称保留的最小宽度
const MIN_NAME_WIDTH: f32 = 78.0;
//结构和配件均能备齐时使用亮绿色。
const READY_GREEN: egui::Color32 = egui::Color32::from_rgb(132, 224, 140);
//悬浮框最多展示的配件条目数
const MAX_DETAIL_LINES: usize = 5;

//单条配件品质档位的库存与缺口信息
struct Entry<'a> {
    name: &'a str,
    tier: usize,
    need: u32,
    have: u32,
    missing: u32,
    unknown: bool,
}

//卡片只放一个备料标记。标题仍留出最小宽度，两类物资都缺时显示总件数。
pub(super) fn badge(ui: &egui::Ui, band: egui::Rect, materials: u32, fixtures: u32) -> egui::Rect {
    if band.width() < MIN_NAME_WIDTH + BADGE_GAP + BADGE_WIDTH {
        return band;
    }
    let badge_rect = band.with_min_x(band.right() - BADGE_WIDTH);
    let name_rect = band.with_max_x(badge_rect.left() - BADGE_GAP);
    let text = match (materials, fixtures) {
        (0, 0) => "已备齐".to_owned(),
        (n, 0) => format!("缺料 {n}"),
        (0, n) => format!("缺配件 {n}"),
        (m, f) => format!("共缺 {} 件", u64::from(m) + u64::from(f)),
    };
    let color = if materials == 0 && fixtures == 0 { READY_GREEN } else { super::PAPER_GOLD };
    crate::ui_hud::skin::fitted_caption(
        ui,
        badge_rect,
        egui::Align2::CENTER_CENTER,
        &text,
        12.5,
        10.0,
        color,
    );
    name_rect
}

//在悬浮框中按缺口优先展示配件准备情况
pub(super) fn details(
    ui: &mut egui::Ui,
    req: &super::requirements::Requirements,
    supply: &sh_sim::FixtureSupply,
) {
    let mut entries = Vec::new();
    for line in &req.lines {
        let avail = line.available(supply);
        let unknown = line.item.is_none();
        for (tier, &need) in line.needs.iter().enumerate() {
            if need == 0 {
                continue;
            }
            let have = avail[tier];
            entries.push(Entry {
                name: line.name.as_str(),
                tier,
                need,
                have,
                missing: need.saturating_sub(have),
                unknown,
            });
        }
    }
    entries.sort_by_key(|e| std::cmp::Reverse((e.missing, e.unknown)));
    ui.separator();
    ui.strong("门窗与家具");
    for entry in entries.iter().take(MAX_DETAIL_LINES) {
        let quality = if entry.tier == 0 {
            "任意品质"
        } else {
            ItemQuality::from_u8(entry.tier as u8).label()
        };
        let status = if entry.unknown { " · 未识别" } else { "" };
        let label = format!("{}（{quality}{status}）  需 {} 件 · 可领 {} 件", entry.name, entry.need, entry.have);
        if entry.missing > 0 {
            ui.colored_label(
                super::PAPER_GOLD,
                format!("{label} · 缺 {} 件", entry.missing),
            );
        } else {
            ui.label(label);
        }
    }

    if entries.len() > MAX_DETAIL_LINES {
        let hidden = entries.len() - MAX_DETAIL_LINES;
        ui.weak(format!("还有 {hidden} 项，选中模板可展开造价单。"));
    }
    ui.weak("按单份模板估算，未计入在途与订单。");
}
