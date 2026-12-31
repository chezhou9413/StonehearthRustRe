use sh_assets::i18n as lang;
use egui::{Align, Color32, Context, Id, Ui};
use sh_assets::AssetDatabase;
use sh_sim::{CropId, GameWorld, PlayerCommand, installation::StockSelection, town::SeedStock};

use super::choice::{ChoiceRow, draw_choice_row};
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;

const FOCUS: &str = "farm_seed_focus";

//离开选种窗口时清除定位请求，避免影响下一块田。
pub(super) fn clear_focus(ctx: &Context) {
    ctx.data_mut(|d| d.remove::<CropId>(Id::new(FOCUS)));
}

//等本城的已知作物真正更新，再将解锁的作物滚入视野。
pub(super) fn newly_known(ctx: &Context, world: &GameWorld, owner: u8) -> Option<CropId> {
    let crop = ctx.data(|d| d.get_temp::<CropId>(Id::new(FOCUS)))?;
    world.crop_known(owner, &world.crops.get(crop).key).then_some(crop)
}

//短时复用可用种子清单，已经获得的作物立即移出列表。
pub(super) fn stock(ctx: &Context, world: &GameWorld, owner: u8) -> Vec<SeedStock> {
    let id = Id::new(("available_seeds", world.world_seed, world.resources.definition_stamp, owner));
    let now = ctx.input(|i| i.time);
    if let Some((at, tick, mut seeds)) = ctx.data(|d| d.get_temp::<(f64, u64, Vec<SeedStock>)>(id))
        && tick <= world.tick_count && (0.0..0.5).contains(&(now - at)) {
        seeds.retain(|s| !world.crop_known(owner, &world.crops.get(s.crop).key));
        return seeds;
    }
    let seeds = world.available_crop_seeds(owner);
    ctx.data_mut(|d| d.insert_temp(id, (now, world.tick_count, seeds.clone())));
    seeds
}

//种子按品质分行，只提交解锁指令，不替玩家更换田地作物。
pub(super) fn draw(
    ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    seeds: &[SeedStock], reveal: bool, scrolled: bool, classic: bool, actions: &mut UiActions,
) {
    if seeds.is_empty() { return; }
    ui.colored_label(Color32::from_rgb(254, 219, 23), lang::tr("ui.farm.available_feeds_click_consume_pack"));
    for (index, seed) in seeds.iter().enumerate() {
        let item = world.resources.get(seed.kind);
        let crop = world.crops.get(seed.crop);
        let name = lang::trf("ui.farm.unlock", &[format_args!("{}", crop.display_name)]);
        let loose = item.meta.unlock_crop.is_none();
        let desc = if loose {
            lang::trf("ui.farm.loose_seed_cost", &[format_args!("{}", item.display_name), format_args!("{}", seed.count), format_args!("{}", seed.required)])
        } else {
            lang::trf("ui.farm.quality_available_package", &[format_args!("{}", item.display_name),
                format_args!("{}", seed.quality.label()), format_args!("{}", seed.count)])
        };
        let enough = seed.count >= seed.required;
        let row = ChoiceRow {
            id: Id::new(("seed", seed.kind, seed.quality)), scrolled, classic,
            name: &name, desc: &desc, lock_reason: (!enough).then(|| lang::tr("ui.farm.need_more_seeds")), detail: "", seasons_preferred: None,
            enabled: enough, selected: false, scroll_align: (reveal && index == 0).then_some(Align::Min),
        };
        let ctx = ui.ctx().clone();
        if draw_choice_row(ui, || Some(tex.resource_icon(&ctx, assets, seed.kind)), row, |ui| {
            ui.set_max_width(300.0);
            ui.strong(&name);
            if loose { ui.label(&desc); }
            else { ui.label(lang::trf("ui.farm.use_package_quality_all_fields", &[format_args!("{}", seed.quality.label()), format_args!("{}", item.display_name)])); }
            ui.label(lang::trf("ui.farm.need_farmer_choose_unlock_sow", &[format_args!("{}", crop.level_requirement)]));
            ui.weak(lang::tr("ui.farm.retain_current_planting_arrangements"));
        }) {
            ui.data_mut(|d| d.insert_temp(Id::new(FOCUS), seed.crop));
            actions.player_commands.push(PlayerCommand::UseCropSeed {
                item_key: item.key.clone(), source: StockSelection::Quality(seed.quality),
            });
            actions.clicked_ui = true;
        }
    }
    ui.separator();
}
