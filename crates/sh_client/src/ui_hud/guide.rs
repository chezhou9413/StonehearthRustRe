use crate::ui_assets::UiTextures;
use egui::{Context, Id, ScrollArea, Vec2};
use sh_assets::{AssetDatabase, i18n::resolve_text, vanilla::kingdoms::Guide};

//翻到第一篇文章，阅读状态只保存在本地界面。
pub(super) fn open(ctx: &Context, id: u32) {
    ctx.data_mut(|d| d.insert_temp(Id::new(("guide", id)), 0usize));
}

//目录和正文独立滚动，换页时回到文章开头。
pub(super) fn window(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, book: &Guide, id: u32) {
    let key = Id::new(("guide", id));
    let Some(mut index) = ctx.data(|d| d.get_temp::<usize>(key)) else { return };
    let mut visible = true;
    egui::Window::new(resolve_text(&book.title)).id(key.with("window")).open(&mut visible)
        .default_size([630.0, 440.0]).min_width(420.0).show(ctx, |ui| {
            ui.horizontal_top(|ui| {
                ScrollArea::vertical().id_salt("contents").max_width(164.0).auto_shrink([false, false]).show(ui, |ui| {
                    let mut group = "";
                    for (i, page) in book.pages.iter().enumerate() {
                        if group != page.group {
                            group = &page.group;
                            ui.add_space(6.0);
                            ui.strong(resolve_text(group));
                            ui.separator();
                        }
                        ui.selectable_value(&mut index, i, resolve_text(&page.title));
                    }
                });
                ui.separator();
                let page = &book.pages[index];
                ScrollArea::vertical().id_salt(("article", index)).auto_shrink([false, false]).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        let rect = ui.allocate_space(Vec2::splat(86.0)).1;
                        if let Some(t) = tex.get_or_load_icon(ctx, assets, &page.image) {
                            super::skin::icon(ui, &t, rect, egui::Color32::WHITE);
                        }
                        ui.heading(resolve_text(&page.title));
                    });
                    ui.separator();
                    for (heading, text) in &page.paragraphs {
                        if *heading {
                            ui.add_space(10.0);
                            ui.strong(resolve_text(text));
                        } else {
                            ui.label(resolve_text(text));
                        }
                    }
                });
            });
        });
    ctx.data_mut(|d| if visible { d.insert_temp(key, index); } else { d.remove::<usize>(key); });
}
