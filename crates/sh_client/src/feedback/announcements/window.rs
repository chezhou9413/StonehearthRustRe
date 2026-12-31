use super::{Announcements, Article, Mode};
use crate::{
    ui::UiActions,
    ui_assets::UiTextures,
    ui_game_skin::{SkinButtonStyle, checkbox, fitted_modal, skin_button, skin_button_variant, window_content},
};
use egui::{Align, Color32, Context, Label, Layout, RichText, ScrollArea, Ui, vec2};
use sh_assets::{AssetDatabase, i18n::tr};

//标题、日期和正文一起滚动，长公告和连续无空格的文字都能完整阅读。
fn article(ui: &mut Ui, item: &Article) {
    let (label, color) = match item.mode {
        Mode::Startup { .. } => ("ui.announcements.update", Color32::from_rgb(255, 226, 113)),
        Mode::Popup { .. } => ("ui.announcements.live", Color32::from_rgb(152, 220, 250)),
    };
    ui.add(Label::new(RichText::new(&item.title).size(28.).strong().color(Color32::WHITE)).wrap().selectable(true));
    ui.label(RichText::new(format!("{}   ·   {}", tr(label), item.date)).size(16.).color(color));
    ui.add_space(6.);
    ui.separator();
    ui.add_space(6.);
    ui.add(Label::new(RichText::new(&item.body).size(19.).color(Color32::from_rgb(245, 242, 228))).wrap().selectable(true));
}

impl Announcements {
    //缓存提示和空列表均在正文区显示，联网开关与关闭按钮始终可用。
    fn article_area(&self, ui: &mut Ui) {
        let status = if self.save_failed {
            Some("ui.announcements.write_error")
        } else if self.history.offline {
            Some("ui.announcements.offline")
        } else if self.unavailable_until.is_some() {
            Some("ui.announcements.unavailable")
        } else if self.cursor.is_none() {
            Some("ui.announcements.loading")
        } else { None };
        if let Some(key) = status {
            ui.label(RichText::new(tr(key)).size(16.).color(Color32::from_rgb(255, 220, 144)));
            ui.add_space(8.);
        }
        if let Some(item) = self.items().find(|a| Some(a.id) == self.selected) {
            article(ui, item);
        } else if status.is_none() {
            ui.vertical_centered(|ui| {
                ui.add_space(98.);
                ui.label(RichText::new(tr("ui.announcements.empty")).size(23.).color(Color32::WHITE));
            });
        }
    }

    //切换文章时记录刚读过的编号，仍在等待的消息不会跟着被确认。
    fn pages(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, actions: &mut UiActions) {
        let count = self.items().count();
        let Some(index) = self.items().position(|item| Some(item.id) == self.selected) else { return };
        if count <= 1 { return; }
        let mut next = index;
        if ui.add_enabled_ui(index > 0, |ui| {
            skin_button(ui, tex, assets, tr("ui.announcements.previous"), vec2(110., 42.), false)
        }).inner.clicked() {
            next -= 1;
        }
        ui.label(RichText::new(format!("{} / {count}", index + 1)).size(16.).color(Color32::WHITE));
        if ui.add_enabled_ui(index + 1 < count, |ui| {
            skin_button(ui, tex, assets, tr("ui.announcements.next"), vec2(110., 42.), false)
        }).inner.clicked() {
            next += 1;
        }
        if next != index {
            self.acknowledge();
            let id = self.items().nth(next).map(|item| item.id);
            self.selected = id;
            self.automatic = false;
            actions.small_click = true;
        }
    }

    //开屏、在线提醒和手动查阅共用游戏的标准窗口与缩放规则。
    pub fn draw(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, actions: &mut UiActions) {
        let size = vec2(820., 574.);
        let mut close = false;
        let dismissed = fitted_modal(ctx, "game_announcements", size, |ui, _| {
            let closed = window_content(ui, tex, assets, tr("ui.announcements.title"), size, true, |ui, tex| {
                ui.spacing_mut().item_spacing = vec2(12., 9.);
                let height = ui.available_height() - 70.;
                ScrollArea::vertical().id_salt(("announcement", self.selected)).auto_shrink([false, false])
                    .max_height(height).show(ui, |ui| {
                        ui.add_space(7.);
                        ui.horizontal_top(|ui| {
                            ui.add_space(10.);
                            ui.vertical(|ui| {
                                ui.set_max_width((ui.available_width() - 14.).max(1.));
                                self.article_area(ui);
                            });
                        });
                    });
                ui.separator();
                ui.horizontal_centered(|ui| {
                    let mut online = !self.history.offline;
                    if checkbox(ui, tex, assets, tr("ui.announcements.online"), &mut online)
                        .on_hover_text(tr("ui.announcements.privacy")).changed() {
                        self.set_online(online);
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        close = skin_button_variant(ui, tex, assets, tr("ui.announcements.confirm"),
                            vec2(158., 48.), SkinButtonStyle::Gold).clicked();
                        let width = ui.available_width();
                        ui.allocate_ui_with_layout(vec2(width, 48.), Layout::left_to_right(Align::Center), |ui| {
                            self.pages(ui, tex, assets, actions);
                        });
                    });
                });
            });
            close |= closed;
        });
        if close || dismissed {
            self.acknowledge();
            self.open = false;
            actions.closed_menu = true;
        }
    }
}
