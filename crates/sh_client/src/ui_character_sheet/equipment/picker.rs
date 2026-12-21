use super::*;
use sh_sim::GearOption;

//卡片始终显示实际穿戴物，未达等级时标明还要等到哪一级。
pub(super) fn waiting(world: &GameWorld, c: &Citizen, kind: ResourceId) -> String {
    let def = world.resources.get(kind);
    let level = def.meta.equipment.as_ref().unwrap().required_job_level;
    if c.job_level < level {
        lang::trf("ui.character_sheet.gear_wait_level", &[format_args!("{level}"), format_args!("{}", def.display_name)])
    } else {
        lang::trf("ui.character_sheet.gear_wait_item", &[format_args!("{}", def.display_name)])
    }
}

//只在展开选择时统计库存，同一模拟步的多帧共用列表。
fn options(ui: &Ui, world: &GameWorld, c: &Citizen, slot: GearSlot) -> Vec<GearOption> {
    let key = ui.id().with("gear_stock");
    let stamp = egui::Id::new((world.world_seed, world.tick_count, world.rev_world_state, c.id, c.job, slot, c.gear.selected));
    if let Some((prev, rows)) = ui.data(|d| d.get_temp::<(egui::Id, Vec<GearOption>)>(key))
        && prev == stamp { return rows; }
    let rows = world.gear_options(c, slot);
    ui.data_mut(|d| d.insert_temp(key, (stamp, rows.clone())));
    rows
}

//品质和属性随款式展示，职业门槛与物品等级分开标注。
fn details(world: &GameWorld, row: &GearOption) -> String {
    let eq = world.resources.get(row.kind).meta.equipment.as_ref().unwrap();
    let mut parts = vec![row.quality.label().to_owned(),
        lang::trf("ui.character_sheet.gear_item_level", &[format_args!("{}", fmt_stat(eq.ilevel))])];
    if eq.base_damage > 0.0 { parts.push(lang::trf("ui.character_sheet.attack", &[format_args!("{}", fmt_stat(eq.base_damage))])); }
    if eq.base_armor > 0.0 { parts.push(lang::trf("ui.character_sheet.defense", &[format_args!("{}", fmt_stat(eq.base_armor))])); }
    if let Some(heal) = &eq.healing { parts.push(lang::trf("ui.character_sheet.treatment", &[format_args!("{}", fmt_stat(heal.amount))])); }
    if eq.blocks_offhand { parts.push(lang::tr("ui.character_sheet.hands").to_owned()); }
    if eq.blocks_helmet { parts.push(lang::tr("ui.character_sheet.head_occupancy").to_owned()); }
    if eq.bonuses.speed != 0.0 { parts.push(lang::trf("ui.character_sheet.speed", &[format_args!("{:+}", eq.bonuses.speed)])); }
    if eq.bonuses.cold_resist > 0 { parts.push(lang::trf("ui.character_sheet.s_cold_2", &[format_args!("{}", eq.bonuses.cold_resist)])); }
    if eq.bonuses.heat_resist > 0 { parts.push(lang::trf("ui.character_sheet.summer_2", &[format_args!("{}", eq.bonuses.heat_resist)])); }
    parts.join(" · ")
}

//每一行可直接点选，冲突项保留在列表中说明需要先换哪个部位。
fn choice(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
          c: &Citizen, slot: GearSlot, row: &GearOption) -> bool {
    let id = row.kind;
    let def = world.resources.get(id);
    let required = def.meta.equipment.as_ref().unwrap().required_job_level;
    let pinned = c.gear.selected[slot as usize] == Some(id);
    let worn = c.gear.slot(slot).is_some_and(|item| item.resource == id);
    let fetching = world.pending_upgrade(c).is_some_and(|(kind, _)| kind == id);
    let status = if let Some(other) = row.conflict {
        lang::trf("ui.character_sheet.gear_conflict", &[format_args!("{}", other.label())])
    } else if fetching { lang::tr("ui.character_sheet.retrieving").to_owned() }
    else if worn { lang::tr("ui.character_sheet.gear_worn").to_owned() }
    else if c.job_level < required {
        lang::trf("ui.character_sheet.gear_requires", &[format_args!("{required}")])
    } else if row.count == 0 { lang::tr("ui.character_sheet.gear_out").to_owned() }
    else { lang::tr("ui.character_sheet.gear_available").to_owned() };
    let enabled = row.conflict.is_none() && !pinned;
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, mut resp) = ui.allocate_exact_size(vec2(ui.available_width(), 47.0), sense);
    if !ui.is_rect_visible(rect) { return false; }
    if enabled { resp = resp.on_hover_cursor(CursorIcon::PointingHand); }
    let bg = if pinned { Color32::from_rgb(83, 66, 34) }
        else if enabled && resp.hovered() { Color32::from_rgb(73, 59, 43) }
        else { Color32::from_rgb(46, 37, 30) };
    ui.painter().rect_filled(rect, 3.0, bg);
    if pinned { ui.painter().rect_stroke(rect, 3.0, Stroke::new(1.0_f32, SECTION_GOLD), StrokeKind::Inside); }
    let icon = Rect::from_min_size(rect.min + vec2(6.0, 4.0), Vec2::splat(39.0));
    if let Some(texture) = item_icon(ui, tex, assets, world, id) {
        paint_icon_contain(ui.painter(), icon, &texture, Color32::WHITE);
    }
    item::badge(ui, tex, assets, Rect::from_min_size(icon.min, Vec2::splat(16.0)), row.quality);
    let painter = ui.painter();
    let color = if row.conflict.is_some() { Color32::from_rgb(238, 152, 128) } else { SECTION_GOLD };
    let right = rect.right() - 10.0;
    let tag = painter.text(pos2(right, rect.top() + 14.0), Align2::RIGHT_CENTER, &status, control_font(13.0), color);
    let stock = lang::trf("ui.character_sheet.gear_count", &[format_args!("{}", row.count)]);
    let count = painter.text(pos2(right, rect.top() + 33.0), Align2::RIGHT_CENTER, stock, control_font(12.0), Color32::LIGHT_GRAY);
    let left = icon.right() + 8.0;
    let name = if pinned { format!("{} · {}", lang::tr("ui.character_sheet.gear_pinned"), def.display_name) } else { def.display_name.clone() };
    let summary = details(world, row);
    for (text, y, edge, size, color) in [
        (&name, 14.0, tag.left(), 14.0, quality_color(row.quality)),
        (&summary, 33.0, count.left(), 12.0, Color32::from_rgb(212, 202, 182)),
    ] {
        let font = control_font(size);
        let line = fit_text(painter, text, &font, edge - left - 10.0);
        painter.text(pos2(left, rect.top() + y), Align2::LEFT_CENTER, line, font, color);
    }
    resp.on_hover_text(format!("{name}\n{summary}\n{status}")).clicked()
}

//按部位切换指定或自动，等待房主确认后再更新穿戴状态。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                   c: &Citizen, slot: GearSlot, actions: &mut UiActions) {
    let current = c.gear.selected[slot as usize];
    let mut selection = current;
    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new(slot.label()).strong().color(SECTION_GOLD));
        ui.selectable_value(&mut selection, None, lang::tr("ui.character_sheet.gear_auto"));
        ui.label(RichText::new(lang::trf("ui.character_sheet.gear_job_level", &[format_args!("{}", c.job_level)])).size(13.0));
    });
    let rows = options(ui, world, c, slot);
    if rows.is_empty() { ui.weak(lang::tr("ui.character_sheet.gear_empty")); }
    for row in &rows {
        if choice(ui, tex, assets, world, c, slot, row) { selection = Some(row.kind); }
    }
    if selection != current {
        actions.player_commands.push(PlayerCommand::SelectGear { citizen_id: c.id, slot, kind: selection });
        actions.small_click = true;
        actions.clicked_ui = true;
    }
    ui.separator();
}
