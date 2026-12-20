use super::*;

//设备状态直接读取房主同步的家具和营业信息。
pub(super) fn status(world: &GameWorld, f: &sh_sim::PlacedFurniture) -> Option<String> {
    if !f.built { return None; }
    Some(match world.resources.encounters.alterations.device(&f.uri)?.1 {
        Device::Weather { models, .. } => format!("萨满充能 · {}/{}", f.charge, models.len()),
        Device::Market { .. } if f.stall_cooldown_hours > 0.0 => format!("已打烊 · {:.1} 小时后补货", f.stall_cooldown_hours),
        Device::Market { .. } => {
            if let Some(t) = world.traders.iter().find(|t| t.stall == Some(f.id)) {
                format!("{} · {}", t.shop_name, if world.stall_ready(f.id) { "营业中" } else { "正在开摊" })
            } else { "可呼叫商人".into() }
        }
        Device::Barrier { .. } => if f.charge == 0 { "屏障开启 · 阻挡敌人" } else { "屏障关闭" }.into(),
        Device::Recycler => format!("等待拆解 · {}", world.resources.get(f.recycling?).display_name),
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
    egui::Window::new("粉碎机 · 选择成品").id(key.with("panel")).open(&mut open).resizable(false).show(ctx, |ui| {
        let items = world.recycling_stock(owner);
        if items.is_empty() {
            ui.label("公共库存中没有可拆解的成品。");
            return;
        }
        ui.label("选择一件成品交给工人，回收材料会落在机器旁。");
        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
            for (item, n) in items {
                let parts = world.recycling_parts(owner, item).iter()
                    .map(|&(id, count)| format!("{} ×{count}", world.resources.get(id).display_name))
                    .collect::<Vec<_>>().join("、");
                let name = &world.resources.get(item).display_name;
                if ui.button(format!("{name}（库存 {n}） → {parts}")).clicked() {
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
