use sh_assets::i18n as lang;
use egui::{
    Align2, Color32, CursorIcon, Rect, RichText, Sense, Stroke, StrokeKind, Ui,
    Vec2, pos2, vec2,
};
use sh_assets::{AssetDatabase, i18n::t, vanilla::weather::exposure::Kind};
use sh_sim::{
    Citizen, GameWorld, GearSlot, GearSlotItem, OutfitStyle, PlayerCommand,
    ResourceId, storage::ItemQuality,
};

use super::{fit_text, header};
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use crate::ui_hud::item::{self, quality_color};
use crate::ui_shell_kit::{paint_icon_contain, paint_outlined_text, sh_green_button};

mod backpack;
mod picker;

const SLOTS: [GearSlot; GearSlot::COUNT] = GearSlot::ALL;
const CARD_HEIGHT: f32 = 54.0;
const CARD_GAP_X: f32 = 8.0;
const CARD_GAP_Y: f32 = 6.0;
const SECTION_GOLD: Color32 = Color32::from_rgb(252, 224, 134);

//整数数值省略小数零，其他数值保留一位小数。
fn fmt_stat(value: f32) -> String {
    let rounded = (value * 10.0).round() / 10.0;
    if (rounded - rounded.round()).abs() < 0.05 { format!("{rounded:.0}") } else { format!("{rounded:.1}") }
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
    parts.push(lang::trf("ui.character_sheet.level", &[format_args!("{}", it.ilevel)]));
    if slot == GearSlot::MainHand && it.atk > 0.0 { parts.push(lang::trf("ui.character_sheet.attack", &[format_args!("{}", fmt_stat(it.atk))])); }
    if slot != GearSlot::MainHand && it.def > 0.0 { parts.push(lang::trf("ui.character_sheet.prevention", &[format_args!("{}", fmt_stat(it.def))])); }
    if slot == GearSlot::LeftArm { parts.push(lang::tr("ui.character_sheet.block").to_owned()); }
    if it.blocks_offhand { parts.push(lang::tr("ui.character_sheet.hands").to_owned()); }
    if it.bonuses.speed != 0.0 { parts.push(lang::trf("ui.character_sheet.speed", &[format_args!("{:+}", it.bonuses.speed)])); }
    if it.bonuses.cold_resist > 0 { parts.push(lang::trf("ui.character_sheet.s_cold_2", &[format_args!("{}", it.bonuses.cold_resist)])); }
    if it.bonuses.heat_resist > 0 { parts.push(lang::trf("ui.character_sheet.summer_2", &[format_args!("{}", it.bonuses.heat_resist)])); }
    parts.join(" · ")
}

//绘制已穿戴装备悬停详情，保留名称、槽位、品质、制作者、等级和有效加成。
fn equipped_tooltip(ui: &mut Ui, world: &GameWorld, slot: GearSlot, it: &GearSlotItem) {
    ui.set_max_width(320.0);
    let q_color = quality_color(it.quality);
    ui.label(RichText::new(&it.name).strong().size(14.5).color(q_color));
    ui.label(RichText::new(lang::trf("ui.character_sheet.level_item", &[format_args!("{}", slot.label()), format_args!("{}", it.ilevel)]))
        .size(12.5).color(Color32::from_rgb(220, 212, 194)));
    ui.label(RichText::new(item::description(it.quality, world.maker_name(it.maker)))
        .size(12.5).color(q_color));

    if let Some(gear) = &world.resources.get(it.resource).meta.equipment { item::weapon_effects(ui, gear); }
    let mut bonuses = Vec::new();
    let (stat, value) = if slot == GearSlot::MainHand { (lang::tr("ui.character_sheet.attack_2"), it.atk) } else { (lang::tr("ui.character_sheet.defense_2"), it.def) };
    if value > 0.0 {
        bonuses.push(format!("{stat} {}", fmt_stat(value)));
    }
    if it.is_ranged && it.range > 0.0 { bonuses.push(lang::trf("ui.character_sheet.base_range", &[format_args!("{}", fmt_stat(it.range))])); }
    if slot == GearSlot::LeftArm { bonuses.push(lang::tr("ui.character_sheet.blockable").to_owned()); }
    if it.blocks_offhand { bonuses.push(lang::tr("ui.character_sheet.hands_gear_take_deputy").to_owned()); }
    let b = it.bonuses;
    if it.blocks_helmet { bonuses.push(lang::tr("ui.character_sheet.head_occupancy").to_owned()); }
    if b.cold_resist > 0 { bonuses.push(lang::trf("ui.character_sheet.cold_protection_level", &[format_args!("{}", b.cold_resist)])); }
    if b.heat_resist > 0 { bonuses.push(lang::trf("ui.character_sheet.summer_prevention_level", &[format_args!("{}", b.heat_resist)])); }
    if b.heatstroke_resist { bonuses.push(lang::tr("ui.character_sheet.prevention_heat_loss_2").to_owned()); }
    if let Some(eq) = &world.resources.get(it.resource).meta.equipment {
        let change = eq.seasonal_values[world.season as usize];
        if change != 0.0 { bonuses.push(lang::trf("ui.character_sheet.we_ll_change_score_season", &[format_args!("{:+}", change)])); }
    }
    if b.speed != 0.0 { bonuses.push(lang::trf("ui.character_sheet.speed", &[format_args!("{:+}", b.speed)])); }
    if b.courage_add != 0.0 { bonuses.push(lang::trf("ui.character_sheet.courage_2", &[format_args!("{:+}", b.courage_add)])); }
    for (label, factor) in [(lang::tr("ui.character_sheet.compassion"), b.compassion), (lang::tr("ui.character_sheet.spirit"), b.willpower), (lang::tr("ui.character_sheet.courage"), b.courage)] {
        if factor != 1.0 { bonuses.push(format!("{label} {:+.0}%", (factor - 1.0) * 100.0)); }
    }
    if let Some(rule) = world.resources.get(it.resource).meta.equipment.as_ref().and_then(|e| e.recovery) {
        let amount = if rule.percentage { format!("{}%", rule.amount * 100.0) } else { lang::trf("ui.character_sheet.points", &[format_args!("{}", rule.amount)]) };
        bonuses.push(lang::trf("ui.character_sheet.every_game_minute_resumed_life", &[format_args!("{}", rule.minutes), format_args!("{amount}")]));
    }
    ui.separator();
    if bonuses.is_empty() {
        ui.weak(lang::tr("ui.character_sheet.extra_combat_properties_added"));
    } else {
        for line in bonuses {
            ui.label(RichText::new(format!("• {line}")).size(12.5).color(Color32::from_rgb(186, 236, 178)));
        }
    }
}

//职业发放的装备没有库存品质和署名，展示原配物品的基础数值。
fn issued_summary(gear: &sh_assets::vanilla::jobs::JobEquipment, attached: bool) -> String {
    let origin = if attached { "ui.character_sheet.armor_set" } else { "ui.character_sheet.professional_distribution" };
    let mut parts = vec![lang::tr(origin).to_owned()];
    if gear.stats.damage > 0.0 { parts.push(lang::trf("ui.character_sheet.attack", &[format_args!("{}", fmt_stat(gear.stats.damage))])); }
    if gear.stats.armor > 0.0 { parts.push(lang::trf("ui.character_sheet.defense", &[format_args!("{}", fmt_stat(gear.stats.armor))])); }
    if let Some(spell) = gear.stats.healing { parts.push(lang::trf("ui.character_sheet.treatment", &[format_args!("{}", fmt_stat(spell.amount))])); }
    parts.join(" · ")
}

//主行显示实际穿戴物，尚未取到的指定装备只占用副行。
fn draw_slot_card(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    c: &Citizen, slot: GearSlot, rect: Rect, active: bool, editable: bool, actions: &mut UiActions,
) -> bool {
    let equipped = c.gear.slot(slot);
    let pinned = c.gear.selected[slot as usize];
    let waiting = pinned.filter(|&id| equipped.is_none_or(|item| item.resource != id))
        .map(|id| picker::waiting(world, c, id));
    let issued = world.issued_gear(c, slot).filter(|piece| {
        (slot != GearSlot::Torso || c.outfit_style == sh_sim::OutfitStyle::JobDefault)
            && (!piece.models.standard.is_empty() || piece.display_name.is_some())
    });
    let filled = equipped.is_some() || issued.is_some();
    let attached = slot == GearSlot::Helmet && issued.is_some()
        && c.attachments(world, GearSlot::Torso).is_some_and(|kit| kit.helmet.is_some());
    let quality = equipped.map_or(ItemQuality::Normal, |it| it.quality);
    let sense = if editable { Sense::click() } else { Sense::hover() };
    let mut resp = ui.interact(rect, ui.id().with(("equip_slot", c.id, slot as u8)), sense);
    if editable { resp = resp.on_hover_cursor(CursorIcon::PointingHand); }
    let clicked = resp.clicked();
    let hovered = resp.hovered() || active;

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
    let stroke = if active { Stroke::new(2.0_f32, SECTION_GOLD) } else { Stroke::new(1.0_f32, border) };
    ui.painter().rect_stroke(rect, 3.0, stroke, StrokeKind::Inside);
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
        .or_else(|| tex.subject_icon(ui.ctx(), assets, piece.models.standard.first()?)) {
        paint_icon_contain(ui.painter(), icon_r.shrink(3.0), &icon, Color32::WHITE);
    } else {
        ui.painter().text(icon_r.center(), Align2::CENTER_CENTER, slot.label(), control_font(12.0), Color32::from_rgb(120, 110, 94));
    }

    let text_left = icon_r.right() + 9.0;
    let mut text_right = rect.right() - 8.0;
    if pinned.is_some() {
        let label = lang::tr("ui.character_sheet.gear_pinned");
        let mark = ui.painter().text(pos2(text_right, rect.top() + 16.5), Align2::RIGHT_CENTER, label, control_font(11.5), SECTION_GOLD);
        text_right = mark.left() - 5.0;
    }
    let text_w = (text_right - text_left).max(0.0);
    let text_clip = Rect::from_min_max(pos2(text_left, rect.top() + 2.0), pos2(text_right, rect.bottom() - 2.0));
    let painter = ui.painter().with_clip_rect(text_clip.intersect(ui.clip_rect()));

    if filled {
        let (name, summary) = if let Some(it) = equipped {
            (it.name.as_str(), slot_summary(slot, it))
        } else {
            let piece = issued.unwrap();
            let name = if attached { c.gear.slot(GearSlot::Torso).unwrap().name.as_str() }
                else { piece.display_name.as_deref().unwrap_or_else(|| world.job_display_name(c.owner, c.job)) };
            (name, issued_summary(piece, attached))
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
        let sub_fit = fit_text(&painter, waiting.as_deref().unwrap_or(&summary), &sub_font, text_w);
        let color = if waiting.is_some() { SECTION_GOLD } else { Color32::from_rgb(206, 198, 180) };
        painter.text(pos2(text_left, rect.top() + 39.0), Align2::LEFT_CENTER, sub_fit, sub_font, color);
        if let Some(it) = equipped {
            resp.on_hover_ui(|ui| {
                equipped_tooltip(ui, world, slot, it);
                if c.owner == world.viewer {
                    use crate::ui_mods::slots::{self, Detail};
                    slots::draw(ui, tex, assets, world, c.id, &it.uri, Detail {
                        slot: "slot:equipment", kind: "citizen", quality: it.quality as u8,
                        object: it.component_id.map_or(0, |id| id.get()), ..Default::default()
                    }, actions);
                }
            });
        } else if attached {
            resp.on_hover_text(format!("{name}\n{summary}"));
        } else {
            resp.on_hover_text(lang::trf("ui.character_sheet.profession_belts_warehouse_stores", &[format_args!("{name}"), format_args!("{summary}")]));
        }
    } else {
        painter.text(pos2(text_left, rect.top() + 18.0), Align2::LEFT_CENTER, slot.label(), control_font(13.5), Color32::from_rgb(174, 164, 146));
        let locked = slot == GearSlot::LeftArm && c.gear.offhand_locked();
        let label = if locked { lang::tr("ui.character_sheet.occupancy_hands_equipment") }
            else if slot == GearSlot::Helmet && c.gear.helmet_locked() { lang::tr("ui.character_sheet.occupation_hoodie") }
            else { lang::tr("ui.character_sheet.undressed") };
        let color = if waiting.is_some() { SECTION_GOLD } else { Color32::from_rgb(161, 150, 127) };
        let sub = fit_text(&painter, waiting.as_deref().unwrap_or(label), &control_font(12.0), text_w);
        painter.text(pos2(text_left, rect.top() + 38.0), Align2::LEFT_CENTER, sub, control_font(12.0), color);
        if locked && let Some(primary) = c.gear.slot(GearSlot::MainHand) {
            resp.on_hover_text(lang::trf("ui.character_sheet.we_need_use_both_hands", &[format_args!("{}", primary.name)]));
        }
    }
    clicked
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
    ui.painter().text(badge_r.center(), Align2::CENTER_CENTER, lang::tr("ui.character_sheet.click_locate"), control_font(11.5),
        if hovered { Color32::from_rgb(255, 238, 160) } else { SECTION_GOLD });

    let text_left = icon_r.right() + 8.0;
    let text_right = badge_r.left() - 8.0;
    let text_clip = Rect::from_min_max(pos2(text_left, bar_r.top() + 2.0), pos2(text_right, bar_r.bottom() - 2.0));
    let painter = ui.painter().with_clip_rect(text_clip.intersect(ui.clip_rect()));
    let prefix_font = control_font(13.0);
    let prefix = lang::tr("ui.character_sheet.retrieving");
    let prefix_w = painter.layout_no_wrap(prefix.to_owned(), prefix_font.clone(), SECTION_GOLD).size().x;
    paint_outlined_text(&painter, pos2(text_left, bar_r.center().y), Align2::LEFT_CENTER, prefix, prefix_font, SECTION_GOLD, 1.0);

    let name_x = text_left + prefix_w + 8.0;
    let name_font = control_font(13.5);
    let name_fit = fit_text(&painter, item_name, &name_font, (text_right - name_x).max(0.0));
    paint_outlined_text(&painter, pos2(name_x, bar_r.center().y), Align2::LEFT_CENTER, &name_fit, name_font, Color32::WHITE, 1.0);

    if resp.on_hover_text(lang::trf("ui.character_sheet.retrieving_click_position_device", &[format_args!("{item_name}")])).clicked() {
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
    let editable = c.owner == world.viewer && c.race != sh_sim::CitizenRace::Construct;
    let picker_id = ui.id().with(("gear_picker", c.id, c.job));
    let mut selected = ui.data(|d| d.get_temp::<GearSlot>(picker_id)).filter(|_| editable);
    if editable {
        ui.label(RichText::new(lang::tr("ui.character_sheet.gear_hint")).size(13.0).color(SECTION_GOLD));
    }
    let pack_width = (total_w * 0.28).floor();
    let col_w = ((total_w - pack_width - 12.0 - CARD_GAP_X) * 0.5).floor();
    let slots = SLOTS.into_iter().filter(|slot| world.uses_gear_slot(c, *slot));
    let rows = slots.clone().count().div_ceil(2) as f32;
    let grid_h = (CARD_HEIGHT * rows + CARD_GAP_Y * (rows - 1.0)).max(144.0);
    let (grid_r, _) = ui.allocate_exact_size(vec2(total_w, grid_h), Sense::hover());
    let pack = grid_r.with_min_x(grid_r.right() - pack_width);
    crate::ui_shell_kit::sh_clipped_child(ui, pack, |ui| {
        egui::ScrollArea::vertical().id_salt(("backpack", c.id)).show(ui, |ui| backpack::draw(ui, tex, assets, world, c));
    });

    for (idx, slot) in slots.enumerate() {
        let col = (idx % 2) as f32;
        let row = (idx / 2) as f32;
        let card_r = Rect::from_min_size(
            pos2(grid_r.left() + col * (col_w + CARD_GAP_X), grid_r.top() + row * (CARD_HEIGHT + CARD_GAP_Y)),
            vec2(col_w, CARD_HEIGHT),
        );
        if draw_slot_card(ui, tex, assets, world, c, slot, card_r, selected == Some(slot), editable, actions) {
            selected = (selected != Some(slot)).then_some(slot);
            ui.data_mut(|d| match selected {
                Some(next) => d.insert_temp(picker_id, next),
                None => d.remove::<GearSlot>(picker_id),
            });
            actions.small_click = true;
            actions.clicked_ui = true;
        }
    }

    if editable && c.attachments(world, GearSlot::Pavise).is_some_and(|a| a.pavise.is_some()) {
        let deploy = !c.gear.deployed;
        let available = !deploy || matches!(c.task, sh_sim::CitizenTask::Fight { target: Some(_), .. });
        let label = lang::tr(if deploy { "ace_deploy" } else { "ace_retract" });
        if ui.add_enabled(available, egui::Button::new(label)).on_hover_text(lang::tr("ace_deploy_hint")).clicked() {
            actions.player_commands.push(PlayerCommand::DeployPavise { citizen_id: c.id, deploy });
            actions.clicked_ui = true;
            actions.small_click = true;
        }
    }
    if let Some(slot) = selected { picker::draw(ui, tex, assets, world, c, slot, actions); }
    draw_pending_upgrade(ui, tex, assets, world, c, total_w, actions);
    if let Some(job) = world.job_definition(c.owner, c.job) && job.equipment_roles.len() > 1 {
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(lang::tr("ui.character_sheet.equipment_preference")).strong().color(SECTION_GOLD));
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
        let mut text = lang::trf("ui.character_sheet.s_cold_summer", &[format_args!("{cold}"), format_args!("{heat}")]);
        if shielded { text.push_str(lang::tr("ui.character_sheet.prevention_heat_loss")); }
        if c.cold_wound_stacks() > 0 { text.push_str(&lang::trf("ui.character_sheet.frozen_wounds_levels", &[format_args!("{}", c.cold_wound_stacks())])); }
        for (index, effect) in c.weather_effects().enumerate() {
            let rank = effect.rank;
            let label = match effect.kind {
                Kind::Heatstroke => lang::tr("ui.character_sheet.summer"),
                Kind::Soaked => lang::tr("ui.character_sheet.wet"),
                Kind::Hail => lang::tr("ui.character_sheet.hail"),
                Kind::Whiteout => lang::tr("ui.character_sheet.snow_blind"),
                Kind::Water => lang::tr("ui.character_sheet.inundation"),
                Kind::Air if rank < 0 => lang::tr("ui.character_sheet.chilled"),
                Kind::Air => lang::tr("ui.character_sheet.heat"),
            };
            text.push_str(&format!("  ·  {label}"));
            if rank != 0 { text.push_str(&lang::trf("ui.character_sheet.levels_2", &[format_args!("{}", rank.unsigned_abs())])); }
            if index == 0 && c.exposure_stacks() > 1 { text.push_str(&lang::trf("ui.character_sheet.levels", &[format_args!("{}", c.exposure_stacks())])); }
        }
        ui.label(RichText::new(text).size(13.0).color(SECTION_GOLD));
    }

    ui.add_space(12.0);
    ui.label(RichText::new(lang::tr("ui.character_sheet.distribution_work")).size(14.5).strong().color(SECTION_GOLD));
    crate::ui_jobs::personal_orders(ui, tex, assets, world, c, actions);
    if let Some(id) = c.working_for && let Some(p) = world.players.iter().find(|p| p.player_id == id) {
        ui.label(lang::trf("ui.character_sheet.i_m_towns_work", &[format_args!("{}", p.display_name), format_args!("{}", p.town_name)]));
    }

    ui.add_space(10.0);
    ui.label(RichText::new(t("ui.sheet.race")).size(14.0).strong().color(SECTION_GOLD));
    ui.horizontal_wrapped(|ui| {
        for r in assets.vanilla.races.choices() {
            if ui.selectable_label(c.race == r, r.label(&assets.vanilla)).clicked() {
                actions.player_commands.push(PlayerCommand::SetCitizenRace { citizen_id: c.id, race_idx: r.index() });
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
