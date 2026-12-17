use super::{RecipeView, RequirementLink};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, hover_sound, skin_button_variant};
use crate::ui_hud::skin;
use egui::{Align2, Color32, Rect, RichText, Ui, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CraftOrder, ResolvedRecipe, storage::ItemQuality};
use std::collections::BTreeMap;

//只提交已选成品和品质，落点确认时再由房主分配可领的实物。
pub(super) fn placement(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, rect: Rect,
    view: &RecipeView<'_>, recipe: &ResolvedRecipe, actions: &mut UiActions,
) -> Option<RequirementLink> {
    let id = recipe.building_product(&view.world.resources)?;
    let item = view.world.resources.get(id);
    if item.meta.open_loot || item.meta.furniture.as_ref()?.hide_placement_ui { return None; }
    let counts = view.placement[id.0 as usize];
    if counts == [0; 4] {
        let stock = view.sources.output(view.world, recipe);
        let text = if stock.available > 0 {
            format!("本城有 {} 件，暂时无法领取。可检查工位、送货和预约情况。", stock.available)
        } else if stock.incoming > 0 {
            format!("正在制作 {} 件，交付后可在这里选择品质并放置", stock.incoming)
        } else { return None };
        skin::fitted_caption(ui, rect, Align2::LEFT_CENTER, &text, 15.0, 12.0, Color32::LIGHT_GRAY);
        return None;
    }
    if let Some(limit) = view.world.placement_limit(view.owner, id) {
        skin::fitted_caption(ui, rect, Align2::LEFT_CENTER, limit.message(), 15.0, 12.0, Color32::GOLD);
        return None;
    }
    let title = if item.meta.summon_stone { "放置召唤石" } else if item.meta.golem.is_some() {
        "部署魔像"
    } else { "放置成品" };
    skin::caption(ui, rect, Align2::LEFT_CENTER, title, 17.0, Color32::WHITE);
    let mut link = None;
    let mut x = rect.left() + 110.0;
    for (i, count) in counts.into_iter().enumerate() {
        if count == 0 { continue; }
        let quality = ItemQuality::from_u8(i as u8 + 1);
        let size = vec2(134.0, rect.height());
        let slot = Rect::from_min_size(egui::pos2(x, rect.top()), size);
        skin::region(ui, slot, |ui| {
            ui.push_id(("place_product", id, quality), |ui| {
                let label = format!("{} ×{count}", quality.label());
                let button = skin_button_variant(ui, tex, assets, &label, size, SkinButtonStyle::Green);
                hover_sound(&button, actions);
                if button.clicked() { link = Some(RequirementLink::Product(id, quality)); }
                button.on_hover_ui(|ui| {
                    ui.strong(format!("{} · {}品质", item.display_name, quality.label()));
                    ui.label("单击选择地图位置，确认后预约一件。");
                    if item.meta.summon_stone { ui.label("地术师会领取召唤石，前往落点施法。"); }
                });
            });
        });
        x += 142.0;
    }
    link
}

//只显示还在台面上的实物。相同成品按品质、署名和是否过期分组，已经装包的不再列出。
pub(super) fn on_bench(ui: &mut Ui, view: &RecipeView<'_>, order: &CraftOrder, ink: Color32) {
    let world = view.world;
    let mut lots = BTreeMap::new();
    for item in world.workshops[view.job.index()].family(order.id).flat_map(|o| &o.products) {
        let key = (item.resource_id(), item.quality, item.maker, item.food.expired(world.tick_count));
        *lots.entry(key).or_insert(0u32) += u32::from(item.stacks_left);
    }
    if lots.is_empty() { return; }
    ui.label(RichText::new("台面成品").size(16.0).strong().color(ink));
    for ((id, quality, maker, expired), count) in lots {
        let name = &world.resources.get(id).display_name;
        let detail = if expired {
            "已过期，等待清理".to_owned()
        } else {
            crate::ui_hud::item::description(quality, world.maker_name(maker))
        };
        ui.label(RichText::new(format!("{name} ×{count} · {detail}")).size(15.0).color(ink));
    }
}
