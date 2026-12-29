use super::skin;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::{CraftOrder, GameWorld, ResolvedRecipe, storage::{ItemAuthor, ItemQuality}};

//展示草药的配方属性和装备的基础数值。
pub(crate) fn item_stats(ui: &mut Ui, def: &sh_assets::defs::ResourceDef) {
    if let Some(labels) = &def.meta.herb_properties { ui.colored_label(Color32::LIGHT_GREEN, labels.as_ref()); }
    let Some(gear) = &def.meta.equipment else { return };
    for (label, value) in [("ui.character_sheet.attack_2", gear.base_damage),
        ("ui.character_sheet.defense_2", gear.base_armor)] {
        if value > 0.0 { ui.colored_label(Color32::LIGHT_GREEN, format!("{} {value}", sh_assets::i18n::tr(label))); }
    }
    if gear.projectile.is_some() && gear.range > 0.0 {
        ui.label(sh_assets::i18n::trf("ui.character_sheet.base_range", &[format_args!("{}", gear.range)]));
    }
    weapon_effects(ui, gear);
}

//装备栏和库存共用主手命中说明，百分比按实际生效幅度显示。
pub(crate) fn weapon_effects(ui: &mut Ui, gear: &sh_assets::vanilla::items::EquipmentSpec) {
    use sh_assets::vanilla::items::HitEffect;
    use sh_assets::i18n::trf;
    if let Some(hit) = gear.on_hit {
        let key = match hit.effect {
            HitEffect::Hamstring => "sim.buffs.hamstring_hit",
            HitEffect::Bleed => "sim.buffs.bleeding_hit",
            HitEffect::Demoralize => "sim.buffs.morale_hit",
        };
        ui.colored_label(Color32::LIGHT_YELLOW, trf(key, &[format_args!("{:.0}", 100.0 * hit.chance),
            format_args!("{}", hit.minutes), format_args!("{:.0}", hit.fraction * 100.0)]));
    }
    if let Some(hit) = &gear.rebuke {
        ui.colored_label(Color32::LIGHT_YELLOW, trf("sim.buffs.rebuke_hit", &[format_args!("{:.0}", 100.0 * hit.chance),
            format_args!("{}", hit.minutes), format_args!("{:.0}", 100.0 * (1.0 - hit.courage)),
            format_args!("{:.0}", 100.0 * (1.0 - hit.healing))]));
    }
}

//装备、库存和选中框共用品质颜色。
pub(crate) fn quality_color(quality: ItemQuality) -> Color32 {
    match quality {
        ItemQuality::Normal => Color32::WHITE,
        ItemQuality::Fine => Color32::from_rgb(107, 233, 231),
        ItemQuality::Excellent => Color32::from_rgb(206, 113, 210),
        ItemQuality::Masterwork => Color32::from_rgb(221, 176, 99),
    }
}

//地面物品、已安装家具和库存共用品质图标。
pub(crate) fn badge(ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect, quality: ItemQuality) {
    let key = match quality {
        ItemQuality::Normal => return,
        ItemQuality::Fine => "fine",
        ItemQuality::Excellent => "excellent",
        ItemQuality::Masterwork => "masterwork",
    };
    skin::picture(ui, tex, assets, &format!("stonehearth/ui/common/images/quality_{key}.png"), rect);
}

//选中框按品质改变名称颜色，同时在名称左侧放置宝石。
pub(super) fn name_color(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, name_box: Rect, quality: ItemQuality, maker: Option<&ItemAuthor>,
) -> Color32 {
    if quality == ItemQuality::Normal { return Color32::WHITE; }
    let color = quality_color(quality);
    let rect = Rect::from_min_size(name_box.min + vec2(-5.0, 5.0), Vec2::splat(28.0));
    badge(ui, tex, assets, rect, quality);
    ui.interact(rect, ui.id().with("quality_gem"), Sense::hover())
        .on_hover_text(description(quality, maker));
    color
}

//按制造者与产地分别使用署名句式。
pub(crate) fn signature(author: &ItemAuthor) -> String {
    let (key, name) = match author {
        ItemAuthor::Crafter(name) => ("crafted_by", name),
        ItemAuthor::Town(name) => ("crafted_in", name),
    };
    t(&format!("stonehearth.ui.game.unit_frame.{key}")).replace("[str(author_name)]", name)
}

//背包、箱柜、品质宝石和装备提示统一显示品质和作者。
pub(crate) fn description(quality: ItemQuality, maker: Option<&ItemAuthor>) -> String {
    let grade = if quality == ItemQuality::Normal { quality.label().to_owned() } else {
        t(&format!("stonehearth.ui.game.unit_frame.quality.quality-{}", quality as u8))
    };
    if let Some(name) = maker { format!("{grade} · {}", signature(name)) } else { grade }
}

//工位工作时用绿条、配方图和百分比替代署名，长配方名可以悬停查看。
pub(super) fn progress(
    ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, rect: Rect,
    order: &CraftOrder, recipe: &ResolvedRecipe,
) {
    let icon = Rect::from_center_size(rect.left_center() + vec2(15.0, 0.0), Vec2::splat(30.0));
    if !recipe.icon_path.is_empty() { skin::picture(ui, tex, assets, &recipe.icon_path, icon); }
    let w = (rect.width() - 78.0).clamp(8.0, 244.0);
    let bar = Rect::from_min_size(rect.left_center() + vec2(32.0, -12.0), vec2(w, 24.0));
    let pct = (order.station_progress(world.tick_count) * 100.0).round().clamp(0.0, 100.0);
    ui.painter().rect_filled(bar, 0.0, Color32::BLACK);
    ui.painter().rect_filled(bar.shrink(2.0), 0.0, Color32::from_gray(112));
    let usable = bar.shrink(3.0);
    let fill = Rect::from_min_size(usable.min, vec2(usable.width() * pct / 100.0, 18.0));
    ui.painter().rect_filled(fill, 0.0, Color32::from_rgb(149, 204, 92));
    ui.painter().with_clip_rect(usable.intersect(ui.clip_rect())).text(
        usable.left_center() + vec2(3.0, 0.0), Align2::LEFT_CENTER, &recipe.name, control_font(13.0), Color32::BLACK,
    );
    skin::caption(ui, Rect::from_min_max(bar.right_top() + vec2(2.0, 0.0), rect.max),
        Align2::LEFT_CENTER, &format!("{pct:.0}%"), 14.0, Color32::WHITE);
    ui.interact(rect, ui.id().with("workshop_progress"), Sense::hover()).on_hover_ui(|ui| {
        ui.strong(&recipe.name);
        let stock = world.workshop_stock(order.owner);
        ui.label(world.order_status(order, recipe, &stock).0);
    });
}
