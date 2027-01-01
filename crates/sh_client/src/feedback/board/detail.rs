use std::{thread, time::Duration};
use egui::{Align2, Color32, CursorIcon, Rect, RichText, ScrollArea, Sense, TextureHandle, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n::tr};
use crate::{
    feedback::{ICON, Worker, completed, report::{SITE, agent}, window::web_link},
    ui_assets::UiTextures, ui_game_skin::{SkinButtonStyle, control_font, skin_button, skin_button_variant},
    ui_hud::skin, ui_shell_kit::paint_parchment_bg,
};
use super::{Board, Issue, Supplement, label, status_color};

const INK: Color32 = Color32::from_rgb(50, 31, 19);
const RULE: Color32 = Color32::from_rgb(148, 111, 66);

//只保留当前阅读的图片，切换反馈后旧请求不会写入新预览。
#[derive(Default)]
pub(super) struct Photo {
    id: Option<u64>,
    request: Worker<egui::ColorImage>,
    image: Option<TextureHandle>,
    error: String,
}

//只解析服务端生成的小图，大图和视频交给浏览器。
fn preview(id: u64) -> Result<egui::ColorImage, Box<dyn std::error::Error>> {
    let mut res = agent().get(format!("{SITE}/api/thumb/{id}"))
        .config().timeout_global(Some(Duration::from_secs(15))).build().call()?;
    if !res.status().is_success() { return Err(format!("HTTP {}", res.status()).into()); }
    let bytes = res.body_mut().with_config().limit(1024*1024).read_to_vec()?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), image::ImageFormat::Jpeg);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(480);
    limits.max_image_height = Some(300);
    reader.limits(limits);
    let img = reader.decode()?.into_rgb8();
    Ok(egui::ColorImage::from_rgb([img.width() as usize,img.height() as usize], &img))
}

impl Board {
    //卷轴页固定标题和网页入口，长描述及附件在中间滚动。
    pub(super) fn detail(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase,
                         paper: Rect, mine: bool) -> Option<Supplement> {
        let p = ui.painter();
        paint_parchment_bg(p, ui.ctx(), tex, assets, paper);
        p.rect_filled(paper.shrink(2.), 0., Color32::from_rgba_unmultiplied(255, 231, 176, 115));
        let page = paper.shrink2(vec2(24., 18.));
        let Some(issue) = self.data.items.get(self.selected) else {
            if self.request.is_some() {
                skin::region(ui, page, |ui| {
                    ui.centered_and_justified(|ui| { ui.add(egui::Spinner::new().size(30.).color(INK)); });
                });
            } else {
                skin::picture(ui, tex, assets, ICON, Rect::from_center_size(page.center() - vec2(0., 26.), Vec2::splat(52.)));
                let text = if self.notice.is_empty() { tr("ui.feedback.empty") } else { &self.notice };
                skin::region(ui, page.with_min_y(page.center().y + 16.), |ui| {
                    ui.vertical_centered(|ui| {
                        ui.add(egui::Label::new(RichText::new(text).size(17.).color(INK)).wrap().selectable(true));
                    });
                });
            }
            return None;
        };
        let head = page.with_max_y(page.top() + 46.);
        skin::picture(ui, tex, assets, ICON, Rect::from_center_size(head.left_center() + vec2(21., 0.), Vec2::splat(42.)));
        p.text(head.left_center() + vec2(54., 0.), Align2::LEFT_CENTER,
            format!("#{}   {}", issue.id, issue.kind.label()), control_font(23.), INK);
        let badge = Rect::from_center_size(head.right_center() - vec2(61., 0.), vec2(122., 31.));
        p.rect_filled(badge, 2., Color32::from_rgb(57, 44, 34));
        skin::fitted_caption(ui, badge.shrink(3.), Align2::CENTER_CENTER, label(&issue.status), 15., 12., status_color(&issue.status));

        let foot = page.with_min_y(page.bottom() - 36.);
        let requested = issue.status == "needs_info";
        let can_send = mine && requested;
        let stamp = foot.with_max_x(foot.right() - if can_send { 332. } else { 176. });
        skin::fitted_caption(ui, stamp, Align2::LEFT_CENTER, &format!("v{}  ·  {}", issue.version, issue.created), 16., 12., INK);
        for y in [head.bottom() + 10., foot.top() - 12.] {
            p.hline(page.x_range(), y, egui::Stroke::new(1.0_f32, RULE));
        }
        let action = foot.with_min_x(foot.right() - 163.);
        skin::region(ui, action, |ui| {
            let link = skin_button_variant(ui, tex, assets, tr("ui.feedback.view"), action.size(), SkinButtonStyle::Blue);
            web_link(link, format_args!("/#{}", issue.id), &mut self.notice);
        });
        let mut send = false;
        if can_send {
            let area = foot.with_min_x(foot.right() - 321.).with_max_x(action.left() - 8.);
            skin::region(ui, area, |ui| {
                send = skin_button_variant(ui, tex, assets, tr("ui.feedback.supplement"),
                    area.size(), SkinButtonStyle::Green).clicked();
            });
        }
        let body = page.with_min_y(head.bottom() + 26.).with_max_y(foot.top() - 26.);
        skin::region(ui, body, |ui| {
            ui.visuals_mut().override_text_color = Some(INK);
            ui.spacing_mut().item_spacing = vec2(8., 14.);
            ScrollArea::vertical().id_salt(("report_detail", issue.id)).auto_shrink([false, false]).show(ui, |ui| {
                let description = |ui: &mut Ui| {
                    ui.add(egui::Label::new(RichText::new(&issue.description).size(18.)).wrap().selectable(true));
                };
                if !requested { description(ui); }
                if !issue.note.is_empty() {
                    egui::Frame::new().fill(Color32::from_white_alpha(55)).inner_margin(12).show(ui, |ui| {
                        ui.set_min_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 6.;
                        let title = if requested { "ui.feedback.request" } else { "ui.feedback.note" };
                        ui.label(RichText::new(tr(title)).strong().color(INK));
                        ui.add(egui::Label::new(&issue.note).wrap().selectable(true));
                    });
                }
                if requested { description(ui); }
                if !issue.files.is_empty() {
                    self.photo.attachments(ui, tex, assets, issue, &mut self.notice);
                }
            });
        });
        send.then(|| Supplement { id:issue.id, revision:issue.revision, kind:issue.kind,
            note:issue.note.clone(), contact:String::new(), original:Default::default() })
    }
}

impl Photo {
    //选中反馈时只取首张缩略图，其余图片按需读取。
    fn select(&mut self, id: u64) {
        self.id = Some(id);
        self.error.clear();
        self.image = None;
        self.request = Some(thread::spawn(move || preview(id).map_err(|e| e.to_string())));
    }

    //图片按顺序切换，视频交给公示网页播放。
    fn attachments(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, issue: &Issue, notice: &mut String) {
        let images = issue.files.iter().filter(|f| f.kind == "image");
        if self.id.is_none() && let Some(first) = images.clone().next() { self.select(first.id); }
        ui.horizontal_wrapped(|ui| {
            ui.label(RichText::new(tr("ui.feedback.attachments")).strong().color(INK));
            if images.clone().nth(1).is_some() {
                for (i, file) in images.enumerate() {
                    let number = (i + 1).to_string();
                    if skin_button(ui, tex, assets, &number, vec2(34., 34.), self.id == Some(file.id)).clicked() {
                        self.select(file.id);
                    }
                }
            }
            if issue.files.iter().any(|f| f.kind == "video") {
                let video = skin_button(ui, tex, assets, tr("ui.feedback.video"), vec2(112., 34.), false);
                web_link(video, format_args!("/#{}", issue.id), notice);
            }
            if let Some(id) = self.id {
                let original = skin_button(ui, tex, assets, tr("ui.feedback.original"), vec2(116., 34.), false);
                web_link(original, format_args!("/api/files/{id}"), notice);
            }
        });
        if let Some(result) = completed(&mut self.request) {
            match result {
                Ok(img) => self.image = Some(ui.ctx().load_texture("feedback_image", img, Default::default())),
                Err(err) => self.error = err,
            }
        }
        if self.request.is_some() { ui.spinner(); }
        if !self.error.is_empty() { ui.label(&self.error); }
        if let (Some(id), Some(image)) = (self.id, &self.image) {
            let size = image.size_vec2();
            let size = size * ((ui.available_width() - 8.) / size.x).min(1.);
            ui.vertical_centered(|ui| {
                let (frame, response) = ui.allocate_exact_size(size + Vec2::splat(8.), Sense::click());
                ui.painter().rect_filled(frame, 0., if response.hovered() { Color32::GOLD } else { INK });
                let uv = Rect::from_min_max(pos2(0., 0.), pos2(1., 1.));
                ui.painter().image(image.id(), frame.shrink(4.), uv, Color32::WHITE);
                let link = response.on_hover_cursor(CursorIcon::PointingHand).on_hover_text(tr("ui.feedback.original"));
                web_link(link, format_args!("/api/files/{id}"), notice);
            });
        }
    }
}
