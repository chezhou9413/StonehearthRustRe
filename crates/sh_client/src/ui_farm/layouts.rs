use super::*;

//用田型允许的作物图标和名称展示种植范围，地下田沿用单独的土壤限制。
pub(crate) fn layout_picker(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, actions: &mut UiActions) {
    let layouts = &world.crops.layouts;
    if state.farm_layout as usize >= layouts.len() { state.farm_layout = 0; }
    let cave = world.crops.underfarm.as_ref();
    state.farm_underground &= cave.is_some();
    egui::Area::new(Id::new("farm_layout_picker")).anchor(Align2::LEFT_TOP, vec2(14.0, 92.0)).show(ctx, |ui| {
        egui::Frame::popup(ui.style()).show(ui, |ui| {
            ui.set_max_width(390.0);
            let mut tile = |ui: &mut egui::Ui, index: u8, underground: bool, name: &str, allowed: &[bool]| {
                let crops = world.crops.items.iter().filter(|c| allowed[c.id.0 as usize]);
                let icon = tex.crop_icon(ctx, assets, crops.clone().find(|c| c.icon_path.is_some()).map(|c| c.id));
                let image = egui::Image::new((icon.id(), Vec2::splat(32.0)));
                let selected = state.farm_layout == index && state.farm_underground == underground;
                let button = egui::Button::image_and_text(image, name).selected(selected);
                if ui.add_sized(vec2(119.0, 46.0), button).on_hover_ui(|ui| {
                    ui.set_max_width(280.0);
                    ui.label(crops.map(|c| c.display_name.as_str()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator")));
                }).clicked() {
                    state.farm_layout = index;
                    state.farm_underground = underground;
                    actions.clicked_ui = true;
                }
            };
            ui.horizontal_wrapped(|ui| {
                for (i, layout) in layouts.iter().enumerate() {
                    tile(ui, i as u8, false, lang::label(&layout.name), &layout.allowed);
                }
                if let Some(cave) = cave {
                    tile(ui, 0, true, lang::tr("sim.world.underground_agricultural_land"), &cave.allowed);
                }
            });
            if state.farm_underground && let Some(cave) = cave {
                ui.label(lang::trf("ui.farm.most_underground_blocks", &[format_args!("{}", cave.max_side)]));
            } else {
                let layout = &layouts[state.farm_layout as usize];
                ui.horizontal(|ui| {
                    ui.label(lang::trf("ui.farm.longer_blocks", &[format_args!("{}", layout.size.min), format_args!("{}", layout.size.max)]));
                    if ui.checkbox(&mut state.farm_rotated, lang::tr("ui.farm.rotate")).changed() { actions.clicked_ui = true; }
                });
            }
        });
    });
}

//普通田按作物用途筛选，切换地块或解锁新品种时恢复全部列表。
pub(super) fn crop_group(ui: &mut egui::Ui, world: &GameWorld, reset: bool) -> Option<usize> {
    if !world.crops.layouts.is_empty() { return None; }
    let key = Id::new("farm_crop_group");
    let mut group = if reset { None } else { ui.data(|d| d.get_temp::<usize>(key)) };
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut group, None, lang::tr("ui.farm.all_crops"));
        for (i, row) in world.resources.farming.crop_groups.iter().enumerate() {
            ui.selectable_value(&mut group, Some(i), lang::label(&row.name));
        }
    });
    ui.data_mut(|d| if let Some(i) = group { d.insert_temp(key, i); } else { d.remove::<usize>(key); });
    group
}
