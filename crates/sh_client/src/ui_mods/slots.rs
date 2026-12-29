use crate::{ui::UiActions, ui_assets::UiTextures};
use egui::Ui;
use sh_assets::{AssetDatabase, native::Point};
use sh_sim::GameWorld;

//插槽只携带当前视图已公开的上下文，未选定实物时编号为零。
#[derive(Clone, Copy, Default)]
pub(crate) struct Detail<'a> {
    pub slot: &'static str,
    pub kind: &'a str,
    pub recipe: &'a str,
    pub quality: u8,
    pub object: u32,
}

//同一位置按原生钩子排序绘制，窗口变更交给帧末统一处理。
pub(crate) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    actor: u32, subject: &str, detail: Detail<'_>, actions: &mut UiActions) {
    let Some(list) = assets.ui.slots.get(detail.slot) else { return };
    let hooks = assets.resources.native.hooks(Point::Ui);
    let mut changes = Vec::new();
    ui.push_id((detail.slot, detail.object, detail.recipe), |ui| {
        for &i in list {
            super::widgets::render_at(ui, tex, assets, world, world.viewer, actor, subject,
                &hooks[i], actions, &mut changes, detail);
        }
    });
    actions.panel_windows.append(&mut changes);
}
