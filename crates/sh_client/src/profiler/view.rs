use egui::{Align2, Color32, Context, FontId, Rect, RichText, ScrollArea, Sense, Ui, pos2, vec2};
use sh_assets::AssetDatabase;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{control_font, game_window, paint_skin_row, skin_button_variant, skin_section_bar, skin_tab, SkinButtonStyle, WindowPosition};
use super::{Action, Monitor, report::{Report, Row}};

//按采集批次和搜索条件缓存行号，长列表只绘制当前可见行。
#[derive(Default)]
pub(super) struct Filter {
    revision: u64,
    tab: usize,
    text: String,
    peak: bool,
    rows: Vec<usize>,
}

impl Report {
    //普通计时和采样只共用行布局，列的含义由页签决定。
    fn table(&self, tab: usize) -> &[Row] {
        match tab { 0 => &self.systems, 1 => &self.functions, 2 => &self.citizens, 3 => &self.hooks, _ => &[] }
    }

    //按完整函数名和居民编号匹配。
    fn name(&self, tab: usize, i: usize) -> &str {
        if tab == 4 { &self.main_thread_samples[i].name } else { &self.table(tab)[i].name }
    }
}

impl Monitor {
    //隐藏窗口后保留小型采集标记，玩家可以随时回到报告。
    pub fn draw(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, open: &mut bool) {
        if !*open && self.run.is_some() {
            egui::Area::new("profile_recording".into()).anchor(Align2::RIGHT_TOP, vec2(-136.0, 52.0))
                .order(egui::Order::Foreground).show(ctx, |ui| {
                    let text = format!("采集中　{:.0} FPS　1% Low {:.0}", self.latest.fps, self.report.frame.low_1_fps);
                    if skin_button_variant(ui, tex, assets, &text, vec2(271.0, 34.0), SkinButtonStyle::Gold).clicked() {
                        *open = true;
                    }
                });
        }
        if !*open { return; }
        let start = ctx.screen_rect().center() - vec2(480.0, 327.0);
        game_window(ctx, tex, assets, "sh_profiler", "性能分析器", vec2(960.0, 654.0),
            WindowPosition::TitleDrag(start), open, |ui, tex| {
                self.toolbar(ui, tex, assets);
                let f = self.report.frame;
                let status = if f.frames == 0 {
                    "点击开始采集后正常游玩，隐藏窗口可继续记录。停止时自动保存报告。".to_owned()
                } else {
                    format!("{:.1} 秒　{} 帧　平均 {:.1} FPS　1% Low {:.1}　0.1% Low {:.1}　P99 {:.1} ms",
                        f.seconds, f.frames, f.fps, f.low_1_fps, f.low_0_1_fps, f.p99_ms)
                };
                skin_section_bar(ui, tex, assets, &status);
                ui.horizontal(|ui| {
                    for (tab, label) in ["系统", "函数计时", "居民", "模组回调", "主线程采样", "积压与寻路", "帧时与水体"].iter().enumerate() {
                        if skin_tab(ui, tex, assets, label, vec2(116.0, 33.0), self.tab == tab).clicked() {
                            self.tab = tab;
                            self.selected = None;
                            self.search.clear();
                        }
                    }
                });
                match self.tab {
                    5 => self.counters(ui),
                    6 => self.frame_times(ui),
                    _ => self.table(ui, tex, assets),
                }
                let note = if self.message.is_empty() { "报告和逐秒数据保存在 logs 目录" } else { &self.message };
                ui.label(RichText::new(note).size(14.0).color(Color32::from_rgb(236, 199, 116)));
            });
    }

    //开始和导出分开，玩家可连续采集多份对照快照。
    fn toolbar(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        let running = self.run.is_some();
        ui.horizontal(|ui| {
            let (toggle, style) = if running { ("停止并保存", SkinButtonStyle::Red) } else { ("开始新采集", SkinButtonStyle::Gold) };
            if skin_button_variant(ui, tex, assets, toggle, vec2(150.0, 39.0), style).clicked() {
                self.pending = Some(if running { Action::Stop } else { Action::Start });
            }
            if skin_button_variant(ui, tex, assets, "导出报告", vec2(132.0, 39.0), SkinButtonStyle::Metal).clicked() {
                if self.report.frame.frames > 0 || running { self.pending = Some(Action::Export); }
                else { self.message = "尚无数据，请先开始采集。".into(); }
            }
            if skin_button_variant(ui, tex, assets, "报告目录", vec2(130.0, 39.0), SkinButtonStyle::Metal).clicked() {
                self.open_folder();
            }
            if running {
                ui.label(format!("最近一段  {:.1} FPS  ·  ≥50 ms 共 {} 帧", self.latest.fps, self.latest.stalls_50ms));
            } else { ui.label("采集已关闭"); }
        });
    }

    //横轴每一格对应一次提交，保留短暂的帧时尖峰。
    fn frame_times(&self, ui: &mut Ui) {
        let f = self.report.frame;
        ui.label(format!("最近 {} 帧　全程 P95 {:.2} ms　最慢 {:.2} ms　≥50 ms 共 {} 帧　峰值积压 {} 步",
            self.history.len(), f.p95_ms, f.worst_ms, f.stalls_50ms, f.peak_backlog));
        let (box_rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 156.0), Sense::hover());
        paint_skin_row(ui, box_rect, false, false, true);
        let mut plot = box_rect.shrink(9.0);
        plot.min.x += 64.0;
        let peak = self.history.iter().max().copied().unwrap_or(0) as f32 / 1e6;
        let scale = (peak * 1.08).max(60.0);
        let y = |ms: f32| plot.bottom() - plot.height() * ms / scale;
        let painter = ui.painter();
        let mut last_label = plot.bottom() + 18.0;
        for ms in [16.67, 33.33, 50.0] {
            let h = y(ms);
            if last_label - h < 15.0 { continue; }
            last_label = h;
            painter.text(pos2(plot.left() - 4.0, h), Align2::RIGHT_CENTER, format!("{ms:.1} ms"),
                control_font(12.0), Color32::LIGHT_GRAY);
            painter.hline(plot.x_range(), h, (1.0, Color32::from_gray(98)));
        }
        let width = plot.width() / self.history.len().max(1) as f32;
        let mut last = None;
        for (i, &ns) in self.history.iter().enumerate() {
            let point = pos2(plot.left() + (i as f32 + 0.5) * width, y(ns as f32 / 1e6));
            let color = if ns >= 50_000_000 { Color32::LIGHT_RED }
                else if ns >= 16_666_667 { Color32::GOLD } else { Color32::LIGHT_GREEN };
            if let Some(prev) = last { painter.line_segment([prev, point], (1.5, color)); }
            if ns >= 50_000_000 || i == 0 { painter.circle_filled(point, 2.0, color); }
            last = Some(point);
        }
        if let Some(at) = response.hover_pos().filter(|&p| plot.contains(p)) {
            let i = ((at.x - plot.left()) / width) as usize;
            if let Some(ns) = self.history.get(i) {
                painter.vline(at.x, plot.y_range(), (1.0, Color32::WHITE));
                response.on_hover_text(format!("距最新帧 {} 帧　{:.3} ms", self.history.len() - 1 - i, *ns as f64 / 1e6));
            }
        }
        let sources = &self.report.water_sources;
        if sources.is_empty() {
            ui.label("本次采集尚无水石记录。");
            return;
        }
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width() - 22.0, 26.0), Sense::hover());
        columns(ui, header, &["水石及坐标", "检查次数", "休眠次数", "累计 ms", "峰值 ms", "搜索格数", "单次最多"], Color32::GOLD);
        let height = (ui.available_height() - 42.0).max(60.0);
        ScrollArea::vertical().id_salt("water_sources").max_height(height).show_rows(ui, 26.0, sources.len(), |ui, range| {
            for i in range {
                let s = &sources[i];
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                paint_skin_row(ui, r, false, resp.hovered(), i % 2 == 0);
                let kind = if s.drain { "干石" } else { "湿石" };
                columns(ui, r, &[format!("{kind} #{}  {:?}", s.id, s.cell), s.calls.to_string(), s.idle.to_string(),
                    format!("{:.3}", s.total_ns as f64 / 1e6), format!("{:.3}", s.max_ns as f64 / 1e6),
                    s.visited.to_string(), s.max_visited.to_string()], Color32::WHITE);
            }
        });
    }

    //统计的是事件发生人次，不能当成唯一居民人数。
    fn counters(&self, ui: &mut Ui) {
        let f = self.report.frame;
        ui.label(format!("模拟积压 {} 帧　超过或等于 50 ms 共 {} 帧　峰值积压 {} 步", f.queued_frames, f.stalls_50ms, f.peak_backlog));
        ui.label("待派工、待送货按模拟步累计人次。逐秒记录中，闲置只统计没有任务且没有移动路线的居民。");
        ScrollArea::vertical().id_salt("counter_list").max_height(315.0).show(ui, |ui| {
            for (i, (key, n)) in self.report.counters.iter().enumerate() {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 29.0), Sense::hover());
                paint_skin_row(ui, r, false, resp.hovered(), i % 2 == 0);
                columns(ui, r, &[key.to_string(), n.to_string()], Color32::WHITE);
            }
        });
    }

    //按名称、总耗时或单次峰值查看。选择一行可检查长名称和居民各阶段。
    fn table(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        let sampling = self.tab == 4;
        ui.horizontal(|ui| {
            crate::ui_hud::skin::search(ui, tex, assets, &mut self.search, "搜索名称或居民编号", 242.0);
            if !sampling && skin_tab(ui, tex, assets, if self.by_peak { "按峰值" } else { "按累计" },
                vec2(106.0, 30.0), self.by_peak).clicked() { self.by_peak = !self.by_peak; }
            let help = if sampling { "采样估算主线程停留时间，内联函数归入调用方。" }
                else if self.tab == 2 { "点击居民查看阶段耗时。次数按计时区间统计。" }
                else { "单位 ms。自身耗时扣除同线程已计时的子调用。" };
            ui.label(RichText::new(help).size(14.0));
        });
        let f = &mut self.filtered;
        let tab = self.tab;
        let data = self.report.table(tab);
        if f.revision != self.revision || f.text != self.search || f.tab != tab || f.peak != self.by_peak {
            f.revision = self.revision;
            f.tab = tab;
            f.text.clone_from(&self.search);
            f.peak = self.by_peak;
            let needle = self.search.trim().to_ascii_lowercase();
            let n = if sampling { self.report.main_thread_samples.len() } else { data.len() };
            f.rows.clear();
            f.rows.extend((0..n).filter(|&i| needle.is_empty() || self.report.name(tab, i).to_ascii_lowercase().contains(&needle)));
            if !sampling && self.by_peak { f.rows.sort_unstable_by(|&a, &b| data[b].max_ms.total_cmp(&data[a].max_ms)); }
        }
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width() - 22.0, 25.0), Sense::hover());
        let titles: &[&str] = if sampling { &["函数", "命中", "估算 ms"] }
            else { &["名称", "次数", "累计", "自身", "平均", "峰值"] };
        columns(ui, header, titles, Color32::from_rgb(255, 210, 80));
        let height = (ui.available_height() - 112.0).max(110.0);
        let mut copied = false;
        ui.allocate_ui(vec2(ui.available_width(), height), |ui| {
            ScrollArea::vertical().id_salt(("profile_table", tab)).auto_shrink([false, false]).show_rows(ui, 26.0, f.rows.len(), |ui, range| {
                for at in range {
                    let i = f.rows[at];
                    let name = self.report.name(tab, i);
                    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
                    paint_skin_row(ui, rect, self.selected.as_deref() == Some(name), response.hovered(), at % 2 == 0);
                    if sampling {
                        let r = &self.report.main_thread_samples[i];
                        columns(ui, rect, &[name.to_owned(), r.hits.to_string(), format!("{:.2}", r.estimated_ms)], Color32::WHITE);
                    } else {
                        let r = &data[i];
                        columns(ui, rect, &[name.to_owned(), r.calls.to_string(), format!("{:.2}", r.total_ms),
                            format!("{:.2}", r.self_ms), format!("{:.4}", r.mean_ms), format!("{:.3}", r.max_ms)], Color32::WHITE);
                    }
                    if response.clicked() {
                        self.selected = Some(name.to_owned());
                        ui.ctx().copy_text(name.to_owned());
                        copied = true;
                    }
                }
            });
        });
        if copied { self.message = "已复制完整名称。".into(); }
        let mut info = self.selected.clone().unwrap_or_else(|| "点击一行查看详情并复制完整名称".to_owned());
        if sampling && let Some(err) = &self.report.sampling_error { info = err.clone(); }
        if tab == 2 && let Some(row) = data.iter().find(|r| r.name == info) {
            for (phase, ms) in &row.phases_ms { info.push_str(&format!("　{phase} {ms:.2} ms")); }
        }
        ScrollArea::vertical().id_salt("profile_detail").max_height(62.0).show(ui, |ui| {
            ui.label(RichText::new(info).size(14.0));
        });
    }
}

//固定数字列，长名称只裁剪自己的单元格，完整文本可在详情中滚动查看。
fn columns(ui: &Ui, row: Rect, values: &[impl AsRef<str>], color: Color32) {
    let numeric = 99.0;
    let mut x = row.left();
    for (i, value) in values.iter().enumerate() {
        let end = row.right() - (values.len() - i - 1) as f32 * numeric;
        let r = Rect::from_min_max(pos2(x+4.0, row.top()), pos2(end-4.0, row.bottom()));
        let font = if i == 0 { FontId::proportional(14.5) } else { control_font(14.0) };
        let align = if i == 0 { Align2::LEFT_CENTER } else { Align2::RIGHT_CENTER };
        ui.painter().with_clip_rect(r.intersect(ui.clip_rect())).text(align.pos_in_rect(&r), align, value.as_ref(), font, color);
        x = end;
    }
}
