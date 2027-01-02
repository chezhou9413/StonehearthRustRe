use super::*;

//随身物品和工坊货物分组展示，装备选择器仍可使用下方整行。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, c: &Citizen) {
    if c.carrying_voxels > 0 && let Some(id) = c.carrying {
        ui.label(lang::trf("ui.character_sheet.handheld_rest_blocks", &[format_args!("{}", world.resources.get(id).display_name),
            format_args!("{}", c.carrying_voxels)]));
    }
    ui.label(lang::trf("ui.character_sheet.pack_weight", &[format_args!("{}", c.carry_weight(world)), format_args!("{}", c.carry_capacity(world))]));
    for (label, items) in [(lang::tr("ui.character_sheet.workshops_delivered"), &c.craft_pack), (lang::tr("ui.character_sheet.personal_backpack"), &c.backpack)] {
        if items.is_empty() { continue; }
        ui.label(RichText::new(lang::trf("ui.character_sheet.item", &[format_args!("{label}"), format_args!("{}", items.len())])).size(14.5).strong().color(SECTION_GOLD));
        for it in items {
            let def = world.resources.get(it.resource_id());
            let label = if it.build_voxels > 0 {
                lang::trf("ui.character_sheet.rest_blocks", &[format_args!("{}", def.display_name), format_args!("{}", it.build_voxels)])
            } else {
                let text = crate::ui_hud::item::description(it.quality, world.maker_name(it.maker));
                format!("{} ×{} · {text}", def.display_name, it.stacks_left)
            };
            ui.horizontal(|ui| {
                let icon = tex.resource_icon(ui.ctx(), assets, it.resource_id());
                crate::ui_shell_kit::ui_icon_contain(ui, &icon, Vec2::splat(24.0));
                ui.add(egui::Label::new(RichText::new(&label).size(13.0)).truncate()).on_hover_text(label);
            });
        }
    }
    if c.backpack.is_empty() && c.craft_pack.is_empty() && c.carrying_voxels == 0 {
        ui.weak(lang::tr("ui.character_sheet.backpack_empty"));
    }
}
