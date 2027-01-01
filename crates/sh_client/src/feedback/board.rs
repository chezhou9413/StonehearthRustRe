mod detail;

use std::{thread, time::{Duration, UNIX_EPOCH}};
use egui::{Align2, Color32, ComboBox, CursorIcon, FontId, ScrollArea, Sense, Ui, pos2, vec2};
use serde::Deserialize;
use sh_assets::{AssetDatabase, i18n::{tr, trf}};
use crate::{ui_assets::UiTextures, ui_game_skin::{skin_button, tools}, ui_hud::skin};
use super::{Kind, Worker, completed, materials, report::{SITE, agent}, supplement::Supplement, window::message};

//媒体按钮按报告中的顺序编号，真实文件编号只供请求使用。
#[derive(Deserialize)]
struct Media { id: u64, kind: String }

//公示只读取玩家可见的字段。
#[derive(Deserialize)]
struct Issue {
    id: u64, kind: Kind, version: String, description: String, status: String,
    note: String, files: Vec<Media>, revision: u64,
    #[serde(deserialize_with = "submitted")]
    created: String,
}

//在接收列表时将提交时间转为本地时间。
fn submitted<'de, D: serde::Deserializer<'de>>(reader: D) -> Result<String, D::Error> {
    let time = UNIX_EPOCH.checked_add(Duration::from_secs(u64::deserialize(reader)?))
        .ok_or_else(|| serde::de::Error::custom("反馈时间超出范围"))?;
    Ok(materials::stamp(time))
}

//服务端通过多查一条记录判断能否继续翻页。
#[derive(Default, Deserialize)]
struct Listing { items: Vec<Issue>, more: bool }

//公示和我的反馈共用筛选条件，翻页后从第一条开始阅读。
#[derive(Default)]
pub(super) struct Board {
    query: String,
    kind: Option<Kind>,
    status: &'static str,
    page: usize,
    data: Listing,
    pub(super) notice: String,
    request: Worker<Listing>,
    selected: usize,
    photo: detail::Photo,
}

const STATES: [&str; 7] = ["", "pending", "needs_info", "reviewed", "working", "done", "rejected"];

//客户端和管理页共用审核状态。
fn label(code: &str) -> &'static str {
    tr(match code {
        "pending" => "ui.feedback.pending",
        "needs_info" => "ui.feedback.needs_info",
        "reviewed" => "ui.feedback.reviewed",
        "working" => "ui.feedback.working",
        "done" => "ui.feedback.resolved",
        "rejected" => "ui.feedback.rejected",
        _ => "ui.feedback.all_status",
    })
}

//列表和详情使用相同的状态色。
fn status_color(status: &str) -> Color32 {
    match status {
        "needs_info" => Color32::from_rgb(255, 180, 117),
        "working" => Color32::from_rgb(255, 208, 96),
        "done" => Color32::from_rgb(161, 223, 127),
        "rejected" => Color32::from_rgb(253, 151, 132),
        "reviewed" => Color32::from_rgb(187, 175, 243),
        _ => Color32::from_rgb(156, 213, 239),
    }
}

//后台拉取一页，按需要筛选本机提交过的编号。
fn load(query: String, kind: Option<Kind>, status: &str, page: usize, mine: Option<Vec<u64>>)
    -> Result<Listing, Box<dyn std::error::Error>> {
    if mine.as_ref().is_some_and(Vec::is_empty) { return Ok(Listing::default()); }
    let ids = mine.unwrap_or_default().iter().map(u64::to_string).collect::<Vec<_>>().join(",");
    let mut res = agent().get(format!("{SITE}/api/issues"))
        .query("q", query).query("page", page.to_string()).query("status", status)
        .query("kind", kind.map_or("", Kind::key)).query("ids", ids)
        .config().timeout_global(Some(Duration::from_secs(18))).build().call()?;
    if !res.status().is_success() { return Err(format!("HTTP {}", res.status()).into()); }
    let raw = res.body_mut().with_config().limit(2*1024*1024).read_to_string()?;
    Ok(serde_json::from_str(&raw)?)
}

//提醒只查询本机编号，不发送联系方式和私有回执。
pub(super) fn needs_info(ids: Vec<u64>) -> Result<bool, String> {
    load(String::new(), None, "needs_info", 0, Some(ids))
        .map(|page| !page.items.is_empty()).map_err(|e| e.to_string())
}

impl Board {
    //清除上一次搜索条件，避免待补充的反馈被隐藏。
    pub fn show_requests(&mut self, ids: &Vec<u64>) {
        self.query.clear();
        self.kind = None;
        self.status = "needs_info";
        self.refresh(Some(ids), 0);
    }

    //切页时丢弃旧图及其后台结果。
    pub fn refresh(&mut self, mine: Option<&Vec<u64>>, page: usize) {
        self.page = page;
        self.selected = 0;
        self.photo = Default::default();
        self.data = Listing::default();
        self.notice.clear();
        let (query, kind, status, ids) = (self.query.trim().to_owned(), self.kind, self.status, mine.cloned());
        self.request = Some(thread::spawn(move || load(query, kind, status, page, ids).map_err(|e| e.to_string())));
    }

    //左栏固定检索与翻页，右栏保留整页空间阅读正文和图片。
    pub fn draw(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, mine: Option<&Vec<u64>>) -> Option<Supplement> {
        if let Some(result) = completed(&mut self.request) {
            match result {
                Ok(page) => self.data = page,
                Err(err) => self.notice = format!("{} {err}", tr("ui.feedback.unreachable")),
            }
        }
        if !self.data.items.is_empty() { message(ui, &self.notice); }
        let (area, _) = ui.allocate_exact_size(ui.available_size(), Sense::hover());
        let left = area.with_max_x(area.left() + 394.);
        let paper = area.with_min_x(left.right() + 14.);
        skin::well(ui, tex, assets, left);
        skin::region(ui, left.shrink(14.), |ui| {
            ui.spacing_mut().item_spacing = vec2(8., 8.);
            let refresh = ui.add_enabled_ui(self.request.is_none(), |ui| self.filters(ui, tex, assets)).inner;
            if refresh { self.refresh(mine, 0); }
            self.list(ui, tex, assets, mine);
        });
        self.detail(ui, tex, assets, paper, mine.is_some())
    }

    //搜索可按回车提交，分类和状态改变时直接刷新。
    fn filters(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) -> bool {
        ui.spacing_mut().interact_size.y = 36.;
        let mut refresh = false;
        ui.horizontal(|ui| {
            let size = vec2(ui.available_width() - 106., 36.);
            let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
            let (edit, _) = tools::search_field(ui, tex, rect, ui.id().with("search"),
                egui::TextEdit::singleline(&mut self.query).char_limit(70), tr("ui.feedback.search"));
            refresh |= edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            refresh |= skin_button(ui, tex, assets, tr("ui.feedback.refresh"), vec2(98., 36.), false).clicked();
        });
        ui.horizontal(|ui| {
            let width = (ui.available_width() - ui.spacing().item_spacing.x) * 0.5;
            let all = tr("ui.feedback.all_kind");
            ComboBox::from_id_salt("filter_kind").width(width).truncate()
                .selected_text(self.kind.map_or(all, Kind::label)).show_ui(ui, |ui| {
                    refresh |= ui.selectable_value(&mut self.kind, None, all).changed();
                    for k in Kind::ALL { refresh |= ui.selectable_value(&mut self.kind, Some(k), k.label()).changed(); }
                });
            ComboBox::from_id_salt("filter_status").width(width).truncate()
                .selected_text(label(self.status)).show_ui(ui, |ui| {
                    for &s in &STATES {
                        refresh |= ui.selectable_value(&mut self.status, s, label(s)).changed();
                    }
                });
        });
        refresh
    }

    //只绘制可见条目，切换选中行时释放上一条的预览。
    fn list(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, mine: Option<&Vec<u64>>) {
        let count = self.data.items.len();
        ui.add_space(5.);
        let height = ui.available_height() - 44.;
        ScrollArea::vertical().id_salt(("issues", self.page, mine.is_some()))
            .max_height(height).auto_shrink([false, false]).show_rows(ui, 84., count, |ui, range| {
                for i in range {
                    if row(ui, &self.data.items[i], self.selected == i) && self.selected != i {
                        self.selected = i;
                        self.photo = Default::default();
                    }
                }
            });
        ui.horizontal(|ui| {
            let prev = ui.add_enabled_ui(self.page > 0, |ui| {
                skin_button(ui, tex, assets, tr("ui.feedback.prev_page"), vec2(105., 36.), false)
            });
            let (page, _) = ui.allocate_exact_size(vec2(ui.available_width() - 113., 36.), Sense::hover());
            let text = trf("ui.feedback.page", &[format_args!("{}", self.page + 1)]);
            skin::caption(ui, page, Align2::CENTER_CENTER, &text, 15., Color32::WHITE);
            let next = ui.add_enabled_ui(self.data.more, |ui| {
                skin_button(ui, tex, assets, tr("ui.feedback.next_page"), vec2(105., 36.), false)
            });
            if prev.inner.clicked() { self.refresh(mine, self.page - 1); }
            if next.inner.clicked() { self.refresh(mine, self.page + 1); }
        });
    }
}

//整行可选，编号与状态固定在首行，正文最多显示两行。
fn row(ui: &mut Ui, issue: &Issue, selected: bool) -> bool {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 84.), Sense::click());
    let response = response.on_hover_cursor(CursorIcon::PointingHand);
    let painter = ui.painter();
    let fill = if selected { Color32::from_rgb(92, 72, 45) }
        else if response.hovered() { Color32::from_rgb(76, 65, 57) }
        else { Color32::from_rgb(54, 47, 44) };
    painter.rect_filled(rect, 0., fill);
    if selected {
        painter.rect_filled(rect.with_max_x(rect.left() + 4.), 0., Color32::from_rgb(255, 199, 70));
    }
    let text = rect.shrink2(vec2(14., 9.));
    let top = text.with_max_y(text.top() + 22.);
    let title = format!("#{}   {}", issue.id, issue.kind.label());
    let color = if selected { Color32::from_rgb(255, 222, 134) } else { Color32::WHITE };
    let status = painter.text(top.right_center(), Align2::RIGHT_CENTER, label(&issue.status),
        FontId::proportional(14.), status_color(&issue.status));
    skin::fitted_caption(ui, top.with_max_x(status.left() - 10.), Align2::LEFT_CENTER, &title, 16., 13., color);
    let mut job = egui::text::LayoutJob::simple(issue.description.clone(), FontId::proportional(15.),
        Color32::from_rgb(231, 221, 205), text.width());
    job.wrap.max_rows = 2;
    job.wrap.break_anywhere = true;
    let preview = painter.layout_job(job);
    painter.galley(pos2(text.left(), top.bottom() + 5.), preview, Color32::WHITE);
    response.clicked()
}
