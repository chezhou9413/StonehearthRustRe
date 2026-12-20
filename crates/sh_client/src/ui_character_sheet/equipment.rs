use egui::{
    Align2, Color32, CursorIcon, FontId, Painter, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use sh_assets::{AssetDatabase, i18n::t, vanilla::weather::exposure::Kind};
use sh_sim::{
    Citizen, CitizenRace, GameWorld, GearSlot, GearSlotItem, OutfitStyle, PlayerCommand,
    ResourceId, storage::ItemQuality,
};

use super::header;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_hud::item;
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text, sh_green_button};

const SLOTS: [GearSlot; GearSlot::COUNT] = GearSlot::ALL;
const CARD_HEIGHT: f32 = 54.0;
const CARD_GAP_X: f32 = 8.0;
const CARD_GAP_Y: f32 = 6.0;
const SECTION_GOLD: Color32 = Color32::from_rgb(252, 224, 134);

//按品质配色区分装备名称与装饰条。
fn quality_color(quality: ItemQuality) -> Color32 {
    match quality {
        ItemQuality::Normal => Color32::WHITE,
        ItemQuality::Fine => Color32::from_rgb(107, 233, 231),
        ItemQuality::Excellent => Color32::from_rgb(206, 113, 210),
        ItemQuality::Masterwork => Color32::from_rgb(221, 176, 99),
    }
}

//整数数值省略小数零，其他数值保留一位小数。
fn fmt_stat(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 { format!("{rounded:.0}") } else { format!("{rounded:.1}") }
}

//按可用像素宽度截断单行长文本并补省略号，防止撑开槽位影响下方选择。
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

//优先读取物品平面图标，缺少平面图时回退到模型缩略图。
fn item_icon(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, id: ResourceId,
) -> Option<egui::TextureHandle> {
    let def = world.resources.get(id);
    def.icon_path
        .as_deref()
        .and_then(|path| tex.get_or_load_icon(ui.ctx(), assets, path))
        .or_else(|| tex.subject_icon(ui.ctx(), assets, &def.qb_path))
}

//生成槽位卡片副行的简明等级与有效加成摘要。
fn slot_summary(slot: GearSlot, it: &GearSlotItem) -> String {
    let mut parts = Vec::with_capacity(4);
    if it.quality != ItemQuality::Normal { parts.push(it.quality.label().to_owned()); }
    parts.push(format!("等级 {}", it.ilevel));
    if slot == GearSlot::MainHand && it.atk > 0.0 { parts.push(format!("攻击 {}", fmt_stat(it.atk))); }
    if slot != GearSlot::MainHand && it.def > 0.0 { parts.push(format!("防+{}", fmt_stat(it.def))); }
    if slot == GearSlot::LeftArm { parts.push("格挡".to_owned()); }
    if it.blocks_offhand { parts.push("双手".to_owned()); }
    if it.bonuses.speed != 0.0 { parts.push(format!("速度 {:+}", it.bonuses.speed)); }
    if it.bonuses.cold_resist > 0 { parts.push(format!("防寒 {}", it.bonuses.cold_resist)); }
    if it.bonuses.heat_resist > 0 { parts.push(format!("防暑 {}", it.bonuses.heat_resist)); }
    parts.join(" · ")
}

//绘制已穿戴装备悬停详情，保留名称、槽位、品质、制作者、等级和有效加成。
fn equipped_tooltip(ui: &mut Ui, world: &GameWorld, slot: GearSlot, it: &GearSlotItem) {
    ui.set_max_width(320.0);
    let q_color = quality_color(it.quality);
    ui.label(RichText::new(&it.name).strong().size(14.5).color(q_color));
    ui.label(RichText::new(format!("{} · 物品等级 {}", slot.label(), it.ilevel))
        .size(12.5).color(Color32::from_rgb(220, 212, 194)));
    ui.label(RichText::new(item::description(it.quality, world.maker_name(it.maker)))
        .size(12.5).color(q_color));

    let mut bonuses = Vec::new();
    let (stat, value) = if slot == GearSlot::MainHand { ("攻击", it.atk) } else { ("防御", it.def) };
    if value > 0.0 {
        bonuses.push(format!("{stat} {}", fmt_stat(value)));
    }
    if it.is_ranged && it.range > 0.0 { bonuses.push(format!("基础射程 {}", fmt_stat(it.range))); }
    if slot == GearSlot::LeftArm { bonuses.push("可格挡".to_owned()); }
    if it.blocks_offhand { bonuses.push("双手装备，占用副手".to_owned()); }
    let b = it.bonuses;
    if it.blocks_helmet { bonuses.push("占用头部".to_owned()); }
    if b.cold_resist > 0 { bonuses.push(format!("防寒等级 {}", b.cold_resist)); }
    if b.heat_resist > 0 { bonuses.push(format!("防暑等级 {}", b.heat_resist)); }
    if b.heatstroke_resist { bonuses.push("预防中暑".to_owned()); }
    if let Some(eq) = &world.resources.get(it.resource).meta.equipment {
        let change = eq.seasonal_values[world.season as usize];
        if change != 0.0 { bonuses.push(format!("当季换装评分 {:+}", change)); }
    }
    if b.speed != 0.0 { bonuses.push(format!("速度 {:+}", b.speed)); }
    if b.courage_add != 0.0 { bonuses.push(format!("勇气 {:+}", b.courage_add)); }
    for (label, factor) in [("同情心", b.compassion), ("意志", b.willpower), ("勇气", b.courage)] {
        if factor != 1.0 { bonuses.push(format!("{label} {:+.0}%", (factor - 1.0) * 100.0)); }
    }
    if let Some(rule) = world.resources.get(it.resource).meta.equipment.as_ref().and_then(|e| e.recovery) {
        let amount = if rule.percentage { format!("{}%", rule.amount * 100.0) } else { format!("{} 点", rule.amount) };
        bonuses.push(format!("每 {} 个游戏分钟恢复 {amount}生命", rule.minutes));
    }
    ui.separator();
    if bonuses.is_empty() {
        ui.weak("无额外战斗属性加成");
    } else {
        for line in bonuses {
            ui.label(RichText::new(format!("• {line}")).size(12.5).color(Color32::from_rgb(186, 236, 178)));
        }
    }
}

//职业发放的装备没有库存品质和署名，展示原配物品的基础数值。
fn issued_summary(gear: &sh_assets::vanilla::jobs::JobEquipment) -> String {
    let mut parts = vec!["职业配发".to_owned()];
    if gear.stats.damage > 0.0 { parts.push(format!("攻击 {}", fmt_stat(gear.stats.damage))); }
    if gear.stats.armor > 0.0 { parts.push(format!("防御 {}", fmt_stat(gear.stats.armor))); }
    if let Some(spell) = gear.stats.healing { parts.push(format!("治疗 {}", fmt_stat(spell.amount))); }
    parts.join(" · ")
}

//只显示当前生效的槽位，物品名和属性行都裁剪到卡片内。
fn draw_slot_card(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, slot: GearSlot, rect: Rect,
) {
    let equipped = c.gear.slot(slot);
    let issued = world.issued_gear(c, slot).filter(|piece| {
        (slot != GearSlot::Torso || c.outfit_style == sh_sim::OutfitStyle::JobDefault)
            && (piece.models.standard.is_some() || piece.display_name.is_some())
    });
    let filled = equipped.is_some() || issued.is_some();
    let quality = equipped.map_or(ItemQuality::Normal, |it| it.quality);
    let resp = ui.interact(rect, ui.id().with(("equip_slot", c.id, slot as u8)), Sense::hover());
    let hovered = resp.hovered();

    let (fill, border, stripe) = if filled {
        let fill = if hovered { Color32::from_rgba_unmultiplied(76, 62, 43, 232) }
            else { Color32::from_rgba_unmultiplied(54, 44, 31, 216) };
        let accent = if quality == ItemQuality::Normal { Color32::from_rgb(174, 148, 102) }
            else { quality_color(quality) };
        (fill, Color32::from_rgba_unmultiplied(120, 98, 68, 210), Some(accent))
    } else {
        let fill = if hovered { Color32::from_rgba_unmultiplied(46, 40, 32, 185) }
            else { Color32::from_rgba_unmultiplied(35, 30, 24, 168) };
        (fill, Color32::from_rgba_unmultiplied(78, 68, 54, 165), None)
    };
    ui.painter().rect_filled(rect, 3.0, fill);
    ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0_f32, border), StrokeKind::Inside);
    if let Some(accent) = stripe {
        ui.painter().rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, accent);
    }

    let icon_r = Rect::from_min_size(pos2(rect.left() + 8.0, rect.top() + 5.0), Vec2::splat(44.0));
    let (icon_bg, icon_border) = if filled {
        (Color32::from_rgba_unmultiplied(28, 23, 17, 224), Color32::from_rgba_unmultiplied(116, 96, 68, 215))
    } else {
        (Color32::from_rgba_unmultiplied(23, 19, 15, 190), Color32::from_rgba_unmultiplied(68, 60, 48, 155))
    };
    ui.painter().rect_filled(icon_r, 3.0, icon_bg);
    ui.painter().rect_stroke(icon_r, 3.0, Stroke::new(1.0_f32, icon_border), StrokeKind::Inside);

    if let Some(it) = equipped {
        if let Some(icon) = item_icon(ui, tex, assets, world, it.resource) {
            paint_icon_contain(ui.painter(), icon_r.shrink(3.0), &icon, Color32::WHITE);
        }
        item::badge(ui, tex, assets, Rect::from_min_size(icon_r.min - vec2(2.0, 2.0), Vec2::splat(18.0)), it.quality);
    } else if let Some(piece) = issued && let Some(icon) = piece.icon.as_deref()
        .and_then(|path| tex.get_or_load_icon(ui.ctx(), assets, path))
        .or_else(|| tex.subject_icon(ui.ctx(), assets, piece.models.standard.as_deref()?)) {
        paint_icon_contain(ui.painter(), icon_r.shrink(3.0), &icon, Color32::WHITE);
    } else {
        ui.painter().text(icon_r.center(), Align2::CENTER_CENTER, slot.label(), control_font(12.0), Color32::from_rgb(120, 110, 94));
    }

    let text_left = icon_r.right() + 9.0;
    let text_right = rect.right() - 8.0;
    let text_w = (text_right - text_left).max(0.0);
    let text_clip = Rect::from_min_max(pos2(text_left, rect.top() + 2.0), pos2(text_right, rect.bottom() - 2.0));
    let painter = ui.painter().with_clip_rect(text_clip.intersect(ui.clip_rect()));

    if filled {
        let (name, summary) = if let Some(it) = equipped {
            (it.name.as_str(), slot_summary(slot, it))
        } else {
            let piece = issued.unwrap();
            (piece.display_name.as_deref().unwrap_or_else(|| world.job_display_name(c.owner, c.job)), issued_summary(piece))
        };
        let tag_font = control_font(11.0);
        let tag_w = painter.layout_no_wrap(slot.label().to_owned(), tag_font.clone(), Color32::WHITE).size().x + 10.0;
        let tag_r = Rect::from_min_size(pos2(text_left, rect.top() + 8.0), vec2(tag_w, 17.0));
        painter.rect_filled(tag_r, 2.5, Color32::from_rgba_unmultiplied(34, 27, 19, 215));
        painter.text(tag_r.center(), Align2::CENTER_CENTER, slot.label(), tag_font, Color32::from_rgb(226, 202, 148));

        let name_x = tag_r.right() + 6.0;
        let name_font = control_font(14.0);
        let name_fit = fit_text(&painter, name, &name_font, (text_right - name_x).max(0.0));
        paint_outlined_text(&painter, pos2(name_x, rect.top() + 16.5), Align2::LEFT_CENTER, &name_fit, name_font, quality_color(quality), 1.0);

        let sub_font = control_font(12.0);
        let sub_fit = fit_text(&painter, &summary, &sub_font, text_w);
        painter.text(pos2(text_left, rect.top() + 39.0), Align2::LEFT_CENTER, sub_fit, sub_font, Color32::from_rgb(206, 198, 180));
        if let Some(it) = equipped {
            resp.on_hover_ui(|ui| equipped_tooltip(ui, world, slot, it));
        } else {
            resp.on_hover_text(format!("{name}\n{summary}\n职业自带，不占用仓库库存"));
        }
    } else {
        painter.text(pos2(text_left, rect.top() + 18.0), Align2::LEFT_CENTER, slot.label(), control_font(13.5), Color32::from_rgb(174, 164, 146));
        let locked = slot == GearSlot::LeftArm && c.gear.offhand_locked();
        let label = if locked { "双手装备占用" }
            else if slot == GearSlot::Helmet && c.gear.helmet_locked() { "连帽服占用" }
            else { "未穿戴" };
        painter.text(pos2(text_left, rect.top() + 38.0), Align2::LEFT_CENTER, label, control_font(12.0), Color32::from_rgb(161, 150, 127));
        if locked && let Some(primary) = c.gear.slot(GearSlot::MainHand) {
            resp.on_hover_text(format!("{}需要双手使用，暂时无法装备副手", primary.name));
        }
    }
}

//绘制居民正在前往领取的升级装备条，点击可将镜头定位到目标位置。
fn draw_pending_upgrade(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, total_w: f32, actions: &mut UiActions,
) {
    let Some((id, pos)) = world.pending_upgrade(c) else { return; };
    let item_name = world.resources.get(id).display_name.as_str();
    ui.add_space(6.0);
    let (bar_r, _) = ui.allocate_exact_size(vec2(total_w, 38.0), Sense::hover());
    let resp = ui.interact(bar_r, ui.id().with(("pending_upgrade", c.id, id)), Sense::click())
        .on_hover_cursor(CursorIcon::PointingHand);
    let hovered = resp.hovered();

    let fill = if hovered { Color32::from_rgba_unmultiplied(84, 68, 40, 235) }
        else { Color32::from_rgba_unmultiplied(60, 49, 30, 215) };
    ui.painter().rect_filled(bar_r, 3.0, fill);
    ui.painter().rect_stroke(bar_r, 3.0, Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(184, 148, 76, 220)), StrokeKind::Inside);
    ui.painter().rect_filled(Rect::from_min_size(bar_r.min, vec2(3.0, bar_r.height())), 0.0, Color32::GOLD);

    let icon_r = Rect::from_min_size(pos2(bar_r.left() + 8.0, bar_r.top() + 5.0), Vec2::splat(28.0));
    ui.painter().rect_filled(icon_r, 2.5, Color32::from_rgba_unmultiplied(28, 23, 17, 220));
    if let Some(icon) = item_icon(ui, tex, assets, world, id) {
        paint_icon_contain(ui.painter(), icon_r.shrink(2.0), &icon, Color32::WHITE);
    }

    let badge_w = 66.0;
    let badge_r = Rect::from_min_size(pos2(bar_r.right() - badge_w - 8.0, bar_r.top() + 8.0), vec2(badge_w, 22.0));
    ui.painter().rect_filled(badge_r, 3.0, if hovered { Color32::from_rgb(112, 90, 46) } else { Color32::from_rgb(82, 66, 36) });
    ui.painter().text(badge_r.center(), Align2::CENTER_CENTER, "点击定位", control_font(11.5),
        if hovered { Color32::from_rgb(255, 238, 160) } else { SECTION_GOLD });

    let text_left = icon_r.right() + 8.0;
    let text_right = badge_r.left() - 8.0;
    let text_clip = Rect::from_min_max(pos2(text_left, bar_r.top() + 2.0), pos2(text_right, bar_r.bottom() - 2.0));
    let painter = ui.painter().with_clip_rect(text_clip.intersect(ui.clip_rect()));
    let prefix_font = control_font(13.0);
    let prefix = "正在领取";
    let prefix_w = painter.layout_no_wrap(prefix.to_owned(), prefix_font.clone(), SECTION_GOLD).size().x;
    paint_outlined_text(&painter, pos2(text_left, bar_r.center().y), Align2::LEFT_CENTER, prefix, prefix_font, SECTION_GOLD, 1.0);

    let name_x = text_left + prefix_w + 8.0;
    let name_font = control_font(13.5);
    let name_fit = fit_text(&painter, item_name, &name_font, (text_right - name_x).max(0.0));
    paint_outlined_text(&painter, pos2(name_x, bar_r.center().y), Align2::LEFT_CENTER, &name_fit, name_font, Color32::WHITE, 1.0);

    if resp.on_hover_text(format!("正在领取{item_name}\n点击定位到装备位置")).clicked() {
        actions.focus_pos = Some(pos);
        actions.clicked_ui = true;
        actions.small_click = true;
    }
}

//绘制装备、当前温度影响和待领取提示。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, ui_state: &mut UiState, actions: &mut UiActions,
) {
    let ctx = ui.ctx().clone();
    let total_w = ui.available_width();
    let col_w = ((total_w - CARD_GAP_X) * 0.5).floor();
    let grid_h = CARD_HEIGHT * 3.0 + CARD_GAP_Y * 2.0;
    let (grid_r, _) = ui.allocate_exact_size(vec2(total_w, grid_h), Sense::hover());

    for (idx, slot) in SLOTS.into_iter().enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let card_r = Rect::from_min_size(
            pos2(grid_r.left() + col * (col_w + CARD_GAP_X), grid_r.top() + row * (CARD_HEIGHT + CARD_GAP_Y)),
            vec2(col_w, CARD_HEIGHT),
        );
        draw_slot_card(ui, tex, assets, world, c, slot, card_r);
    }

    draw_pending_upgrade(ui, tex, assets, world, c, total_w, actions);
    if let Some(job) = world.job_definition(c.owner, c.job) && job.equipment_roles.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new("装备偏好").strong().color(SECTION_GOLD));
            for (index, role) in job.equipment_roles.iter().enumerate() {
                if ui.selectable_label(c.gear.preference as usize == index, &role.label).clicked() {
                    actions.player_commands.push(PlayerCommand::SetEquipmentRole { citizen_id: c.id, role: index as u8 });
                    actions.small_click = true;
                }
            }
        });
    }
    let (cold, heat) = world.climate_protection(c);
    let shielded = world.heatstroke_protected(c);
    if c.weather_effects().next().is_some() || cold > 0 || heat > 0 || shielded || c.cold_wound_stacks() > 0 {
        let mut text = format!("防寒 {cold}  ·  防暑 {heat}");
        if shielded { text.push_str("  ·  预防中暑"); }
        if c.cold_wound_stacks() > 0 { text.push_str(&format!("  ·  冻伤 {} 层", c.cold_wound_stacks())); }
        for (index, effect) in c.weather_effects().enumerate() {
            let rank = effect.rank;
            let label = match effect.kind {
                Kind::Heatstroke => "中暑",
                Kind::Soaked => "淋湿",
                Kind::Hail => "冰雹",
                Kind::Whiteout => "雪盲",
                Kind::Water => "浸水",
                Kind::Air if rank < 0 => "受寒",
                Kind::Air => "受热",
            };
            text.push_str(&format!("  ·  {label}"));
            if rank != 0 { text.push_str(&format!(" {} 级", rank.unsigned_abs())); }
            if index == 0 && c.exposure_stacks() > 1 { text.push_str(&format!("（{} 层）", c.exposure_stacks())); }
        }
        ui.label(RichText::new(text).size(13.0).color(SECTION_GOLD));
    }

    ui.add_space(12.0);
    ui.label(RichText::new(t("ui.sheet.race")).size(14.0).strong().color(SECTION_GOLD));
    ui.horizontal_wrapped(|ui| {
        for (i, r) in CitizenRace::ALL.iter().enumerate() {
            if ui.selectable_label(c.race == *r, r.label()).clicked() {
                actions.player_commands.push(PlayerCommand::SetCitizenRace { citizen_id: c.id, race_idx: i as u8 });
                actions.small_click = true;
            }
        }
    });
    ui.add_space(10.0);
    ui.label(RichText::new(t("ui.sheet.outfit")).size(14.0).strong().color(SECTION_GOLD));
    ui.horizontal_wrapped(|ui| {
        for (i, o) in OutfitStyle::ALL.iter().enumerate() {
            if matches!(o, OutfitStyle::Winter | OutfitStyle::Northern) && c.outfit_style != *o {
                continue;
            }
            if ui.selectable_label(c.outfit_style == *o, o.label()).clicked() {
                actions.player_commands.push(PlayerCommand::SetCitizenOutfit { citizen_id: c.id, outfit_idx: i as u8 });
                actions.small_click = true;
            }
        }
    });
    ui.add_space(18.0);
    let pr = ui.allocate_exact_size(Vec2::new(190.0, 38.0), Sense::hover()).0;
    if sh_green_button(ui, &ctx, tex, assets, pr, &t("ui.sheet.promote_btn"), 14.0, 0.84).clicked() {
        header::promote(ui_state, actions, c);
    }
}
