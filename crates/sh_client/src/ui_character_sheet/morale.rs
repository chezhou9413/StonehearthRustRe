use sh_assets::i18n as lang;
use egui::{Align2, Color32, FontId, Painter, Rect, RichText, Sense, Stroke, StrokeKind, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::t, vanilla::traits_thoughts::VanillaThoughtDef};
use sh_sim::{Citizen, GameWorld, survival::{MoodBand, ThoughtEntry, happiness_pressure}};

use super::{IMAGES, image, text};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text, sh_clipped_child};
mod details;
mod entries;
use details::*;
use entries::thoughts;

const MOODS: [(&str, Color32, MoodBand); 5] = [
    ("forlorn", Color32::from_rgb(28, 83, 125), MoodBand::Depressed),
    ("glum", Color32::from_rgb(111, 155, 189), MoodBand::Gloomy),
    ("content", Color32::WHITE, MoodBand::Content),
    ("merry", Color32::from_rgb(210, 181, 117), MoodBand::Cheerful),
    ("jubilant", Color32::from_rgb(179, 141, 55), MoodBand::Ecstatic),
];

const INK: Color32 = Color32::from_rgb(64, 54, 38);
const POS_COLOR: Color32 = Color32::from_rgb(255, 234, 121);
const NEG_COLOR: Color32 = Color32::from_rgb(130, 186, 255);
const GOLD_ACCENT: Color32 = Color32::from_rgb(232, 196, 92);
const BLUE_ACCENT: Color32 = Color32::from_rgb(108, 164, 236);

//心情想法列表的筛选分类。
#[derive(Clone, Copy, PartialEq, Eq, Hash, Default)]
enum ThoughtFilter {
    #[default]
    All,
    Positive,
    Negative,
}

impl ThoughtFilter {
    //返回当前筛选分类对应的中文标签。
    fn label(self) -> &'static str {
        match self { Self::All => lang::tr("ui.character_sheet.all"), Self::Positive => lang::tr("ui.character_sheet.heads"), Self::Negative => lang::tr("ui.character_sheet.negative") }
    }

    //判断单条想法是否属于当前筛选分类。
    fn matches(self, thought: &ThoughtEntry) -> bool {
        match self {
            Self::All => thought.mood_delta != 0,
            Self::Positive => thought.mood_delta > 0,
            Self::Negative => thought.mood_delta < 0,
        }
    }
}

//当前帧汇总的居民心情构成与主要影响因素。
struct MoraleSummary<'a> {
    mode_base: f32,
    baseline: f32,
    pos_sum: i32,
    neg_sum: i32,
    pos_count: usize,
    neg_count: usize,
    top_pos: Option<&'a ThoughtEntry>,
    top_neg: Option<&'a ThoughtEntry>,
    sorted_all: Vec<&'a ThoughtEntry>,
}

//按可用像素宽度截断长文本并补省略号，防止中文与数值、堆叠或进度条重叠。
fn fit_text(painter: &Painter, text: &str, font: &FontId, max_width: f32) -> String {
    if max_width <= 8.0 { return String::new(); }
    if painter.layout_no_wrap(text.to_owned(), font.clone(), Color32::WHITE).size().x <= max_width {
        return text.to_owned();
    }
    let chars: Vec<char> = text.chars().collect();
    let (mut lo, mut hi) = (0usize, chars.len());
    while lo < hi {
        let mid = (lo + hi).div_ceil(2);
        let mut candidate: String = chars[..mid].iter().collect();
        candidate.push('…');
        if painter.layout_no_wrap(candidate, font.clone(), Color32::WHITE).size().x <= max_width { lo = mid; }
        else { hi = mid - 1; }
    }
    if lo == 0 { "…".to_owned() } else { let mut out: String = chars[..lo].iter().collect(); out.push('…'); out }
}

//按当前模拟数据汇总居民基础值、正负合计与按影响排序的想法列表。
fn build_summary<'a>(world: &GameWorld, c: &'a Citizen) -> MoraleSummary<'a> {
    let mode_base = world.happiness_baseline();
    let baseline = sh_sim::survival::personal_happiness_baseline(c, mode_base);

    let (mut pos_sum, mut neg_sum, mut pos_count, mut neg_count) = (0, 0, 0, 0);
    let mut sorted_all: Vec<&ThoughtEntry> = Vec::new();
    for thought in &c.thoughts {
        if thought.mood_delta > 0 { pos_sum += thought.mood_delta; pos_count += 1; sorted_all.push(thought); }
        else if thought.mood_delta < 0 { neg_sum += thought.mood_delta; neg_count += 1; sorted_all.push(thought); }
    }
    sorted_all.sort_by(|a, b| {
        b.mood_delta.abs().cmp(&a.mood_delta.abs())
            .then_with(|| duration_sort_key(b).cmp(&duration_sort_key(a)))
            .then_with(|| a.key.cmp(&b.key))
    });
    let top_pos = sorted_all.iter().copied().find(|t| t.mood_delta > 0);
    let top_neg = sorted_all.iter().copied().find(|t| t.mood_delta < 0);
    MoraleSummary { mode_base, baseline, pos_sum, neg_sum, pos_count, neg_count, top_pos, top_neg, sorted_all }
}

//每段先留四十五像素，再按个人阈值分配余下宽度。指针在当前段内插值。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, c: &Citizen, r: Rect) {
    image(ui, tex, assets, "thoughts_parchment", r);
    let summary = build_summary(world, c);
    let entries = Rect::from_min_size(r.min + vec2(16.0, 14.0), vec2(r.width() - 32.0, 240.0));
    thoughts(ui, world, c, &summary, entries);

    let [a, b, d, e] = c.mood_thresholds(&world.resources);
    let bounds = [0.0, a, b, d, e, 100.0];
    let active = c.mood_band(&world.resources) as usize;
    let target_band = c.mood_at(c.morale_target, &world.resources) as usize;
    let bar = Rect::from_min_size(pos2(r.center().x - 259.0, r.bottom() - 101.0), vec2(518.0, 80.0));
    let mut x = bar.left() + 9.0;
    let mut position = 0.0;
    for (i, (key, color, band)) in MOODS.iter().enumerate() {
        let span = bounds[i + 1] - bounds[i];
        let width = if i == 4 { bar.right() - 9.0 - x } else { (45.0 + 2.75 * span).floor() };
        let segment = Rect::from_min_size(pos2(x, bar.top() + 10.0), vec2(width, 52.5));
        let name = t(&format!("stonehearth.data.buffs.mood.{key}.{key}_mood_buff.display_name"));
        let desc = t(&format!("stonehearth.data.buffs.mood.{key}.{key}_mood_buff.description"));
        let icon = tex.get_or_load_icon(ui.ctx(), assets, &format!("stonehearth/data/buffs/mood/{key}/{key}.png"));
        ui.painter().rect_filled(segment, 0.0, Color32::BLACK);
        ui.painter().rect_filled(segment.shrink(1.5), 0.0, *color);
        if let Some(icon) = &icon {
            paint_icon_contain(ui.painter(), Rect::from_center_size(segment.center(), Vec2::splat(45.0)), icon, Color32::WHITE);
        }
        ui.painter().rect_filled(Rect::from_min_max(segment.left_center(), segment.max), 0.0, Color32::from_black_alpha(33));
        if i == active {
            position = x - bar.left() - 9.0 + (c.happiness - bounds[i]) * width / span;
            let panel = Rect::from_min_size(pos2(r.left() + 122.0, r.bottom() - 167.0), vec2(478.0, 58.0));
            ui.painter().rect_filled(panel, 0.0, Color32::from_black_alpha(77));
            if let Some(icon) = &icon {
                let face = Rect::from_center_size(panel.left_center() + vec2(12.0, 0.0), Vec2::splat(65.0));
                paint_icon_contain(ui.painter(), face, icon, Color32::WHITE);
            }
            //横幅文字避开左侧表情图标并裁剪，防止长中文重叠或溢出。
            let text_rect = Rect::from_min_max(pos2(panel.left() + 52.0, panel.top() + 4.0), pos2(panel.right() - 12.0, panel.bottom() - 4.0));
            let p = ui.painter().with_clip_rect(text_rect.intersect(ui.clip_rect()));
            let (name_font, desc_font) = (control_font(20.0), control_font(14.0));
            let name_fit = fit_text(&p, &name, &name_font, text_rect.width() - 4.0);
            let desc_fit = fit_text(&p, &desc, &desc_font, text_rect.width() - 4.0);
            paint_outlined_text(&p, pos2(text_rect.center().x, panel.center().y - 11.0), Align2::CENTER_CENTER,
                &name_fit, name_font, Color32::from_rgb(255, 192, 0), 1.0);
            paint_outlined_text(&p, pos2(text_rect.center().x, panel.center().y + 12.0), Align2::CENTER_CENTER,
                &desc_fit, desc_font, Color32::WHITE, 1.0);
            ui.interact(panel, ui.id().with(("mood_banner", c.id)), Sense::hover())
                .on_hover_ui(|ui| summary_tooltip_ui(ui, world, c, &summary, Some((&name, &desc))));
        } else {
            ui.painter().rect_filled(segment, 0.0, Color32::from_rgba_unmultiplied(60, 60, 60, 191));
        }
        let status_tag = match (i == active, i == target_band) {
            (true, true) => lang::tr("ui.character_sheet.current_target_tray"),
            (true, false) => lang::tr("ui.character_sheet.current_slot"),
            (false, true) => lang::tr("ui.character_sheet.target_tranche"),
            (false, false) => "",
        };
        ui.interact(segment, ui.id().with(("mood", c.id, i)), Sense::hover()).on_hover_text(lang::trf("ui.character_sheet.work_speed_happiness_objective", &[format_args!("{name}"),
                format_args!("{status_tag}"),
                format_args!("{:.0}", bounds[i]),
                format_args!("{:.0}", bounds[i + 1]),
                format_args!("{desc}"),
                format_args!("{:.0}", band.work_speed_mult(&world.resources) * 100.0),
                format_args!("{:.0}", band.move_speed_mult(&world.resources) * 100.0),
                format_args!("{:.1}", c.happiness),
                format_args!("{:.1}", c.morale_target)]));
        x += width;
    }
    image(ui, tex, assets, "morale_bar", bar);
    let arrow = ui.ctx().animate_value_with_time(ui.id().with(("morale", c.id)), position.clamp(2.0, 498.0), 0.5);
    image(ui, tex, assets, "morale_bar_arrow", Rect::from_center_size(
        pos2(bar.left() + 9.0 + arrow, bar.bottom() - 14.0), vec2(46.0, 32.0)));
    let pressure = happiness_pressure(c, world.resources.vanilla.as_deref());
    if position <= 2.0 || position >= 498.0 || (c.morale_target - c.happiness).abs() <= 0.1 { return; }
    let (direction, x) = if pressure < 0.0 { ("decrease", r.left() + 17.0) } else { ("increase", r.right() - 86.0) };
    let tick = if pressure.abs() <= 4.0 { 1 } else if pressure.abs() <= 19.0 { 2 } else { 3 };
    let path = format!("{IMAGES}/mood_{direction}_tick_{tick}.png");
    if let Some(marker) = tex.get_or_load_icon(ui.ctx(), assets, &path) {
        let rect = Rect::from_min_size(pos2(x, r.bottom() - 83.0), vec2(69.0, 38.0));
        let alpha = ui.input(|i| 0.5 - 0.5 * (i.time as f32 * std::f32::consts::PI).cos());
        paint_icon_contain(ui.painter(), rect, &marker, Color32::from_white_alpha((alpha * 255.0) as u8));
        let dir_text = if pressure < 0.0 { lang::tr("ui.character_sheet.down") } else { lang::tr("ui.character_sheet.up") };
        ui.interact(rect, ui.id().with(("mood_trend", c.id, direction)), Sense::hover())
            .on_hover_text(lang::trf("ui.character_sheet.i_m_mood_approximately_point", &[format_args!("{dir_text}"),
                format_args!("{:.1}", pressure.abs()),
                format_args!("{:.1}", c.morale_target)]));
    }
}
