use sh_assets::i18n as lang;
use super::*;

//设备状态直接读取房主同步的家具和营业信息。
pub(super) fn status(world: &GameWorld, f: &sh_sim::PlacedFurniture) -> Option<String> {
    if !f.built { return None; }
    Some(match world.resources.encounters.alterations.device(&f.uri)?.1 {
        Device::Weather { models, .. } => lang::trf("ui.hud.saffron_s_full_energy", &[format_args!("{}", f.charge), format_args!("{}", models.len())]),
        Device::Market { .. } if f.stall_cooldown_hours > 0.0 => lang::trf("ui.hud.closed_we_ll_make_up", &[format_args!("{:.1}", f.stall_cooldown_hours)]),
        Device::Market { .. } => {
            if let Some(t) = world.traders.iter().find(|t| t.stall == Some(f.id)) {
                format!("{} · {}", lang::resolve_text(&t.shop_name), if world.stall_ready(f.id) { lang::tr("ui.hud.open_business") } else { lang::tr("ui.hud.s_opening_up") })
            } else { lang::tr("ui.hud.i_call_businessman").into() }
        }
        Device::Barrier { .. } => if f.charge == 0 { lang::tr("ui.hud.barrier_s_open_stop_enemy") } else { lang::tr("ui.hud.barrier_closed") }.into(),
        Device::Recycler => lang::trf("ui.hud.waiting_dismantling", &[format_args!("{}", world.resources.get(f.recycling?).display_name)]),
        Device::Concert { .. } => return None,
    })
}

//只在展开面板时访问库存，点击预览行后提交一件成品。
pub(super) fn recycler(ctx: &Context, world: &GameWorld, owner: u8, id: u32, clicked: bool, actions: &mut UiActions) {
    let key = egui::Id::new(("recycle", owner, id));
    let mut open = ctx.data(|d| d.get_temp::<bool>(key).unwrap_or(false)) ^ clicked;
    actions.clicked_ui |= clicked;
    if !open && !clicked { return; }
    let mut chosen = None;
    egui::Window::new(lang::tr("ui.hud.crusher_select_finished_product")).id(key.with("panel")).open(&mut open).resizable(false).show(ctx, |ui| {
        let items = world.recycling_stock(owner);
        if items.is_empty() {
            ui.label(lang::tr("ui.hud.derelict_products_public_inventory"));
            return;
        }
        ui.label(lang::tr("ui.hud.choose_finished_product_hand_over"));
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (item, n) in items {
                let parts = world.recycling_parts(owner, item).iter()
                    .map(|&(id, count)| format!("{} ×{count}", world.resources.get(id).display_name))
                    .collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                let name = &world.resources.get(item).display_name;
                if ui.button(lang::trf("ui.hud.inventory", &[format_args!("{name}"), format_args!("{n}"), format_args!("{parts}")])).clicked() {
                    chosen = Some(item);
                }
            }
        });
    });
    if let Some(item) = chosen {
        actions.player_commands.push(sh_sim::PlayerCommand::Recycle { id, item });
        actions.clicked_ui = true;
        open = false;
    }
    ctx.data_mut(|d| d.insert_temp(key, open));
}
