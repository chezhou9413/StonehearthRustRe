use sh_assets::i18n as lang;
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
                    let text = lang::trf("client.profiler.collecting_fps_low", &[format_args!("{:.0}", self.latest.fps), format_args!("{:.0}", self.report.frame.low_1_fps)]);
                    if skin_button_variant(ui, tex, assets, &text, vec2(271.0, 34.0), SkinButtonStyle::Gold).clicked() {
                        *open = true;
                    }
                });
        }
        if !*open { return; }
        let start = ctx.screen_rect().center() - vec2(480.0, 327.0);
        game_window(ctx, tex, assets, "sh_profiler", lang::tr("client.profiler.performance_analyzer"), vec2(960.0, 654.0),
            WindowPosition::TitleDrag(start), open, |ui, tex| {
                self.toolbar(ui, tex, assets);
                let f = self.report.frame;
                let status = if f.frames == 0 {
                    lang::tr("client.profiler.click_start_collection_play_normally").to_owned()
                } else {
                    lang::trf("client.profiler.s_frame_average_fps_low", &[format_args!("{:.1}", f.seconds),
                        format_args!("{}", f.frames),
                        format_args!("{:.1}", f.fps),
                        format_args!("{:.1}", f.low_1_fps),
                        format_args!("{:.1}", f.low_0_1_fps),
                        format_args!("{:.1}", f.p99_ms)])
                };
                skin_section_bar(ui, tex, assets, &status);
                ui.horizontal(|ui| {
                    for (tab, label) in [lang::tr("client.profiler.system"), lang::tr("client.profiler.function_timing"), lang::tr("client.profiler.citizens"), lang::tr("client.profiler.model_group_echo"), lang::tr("client.profiler.main_line_scale_sampling"), lang::tr("client.profiler.backlog_finding_way"), lang::tr("client.profiler.frames_water"), "IronVoxel"].iter().enumerate() {
                        if skin_tab(ui, tex, assets, label, vec2(103.0, 33.0), self.tab == tab).clicked() {
                            self.tab = tab;
                            self.selected = None;
                            self.search.clear();
                        }
                    }
                });
                match self.tab {
                    5 => self.counters(ui),
                    6 => self.frame_times(ui),
                    7 => self.engine(ui),
                    _ => self.table(ui, tex, assets),
                }
                let note = if self.message.is_empty() { lang::tr("client.profiler.report_second_data_saved_logs") } else { &self.message };
                ui.label(RichText::new(note).size(14.0).color(Color32::from_rgb(236, 199, 116)));
            });
    }

    //开始和导出分开，玩家可连续采集多份对照快照。
    fn toolbar(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase) {
        let running = self.run.is_some();
        ui.horizontal(|ui| {
            let (toggle, style) = if running { (lang::tr("client.profiler.stop_save"), SkinButtonStyle::Red) } else { (lang::tr("client.profiler.start_new_collection"), SkinButtonStyle::Gold) };
            if skin_button_variant(ui, tex, assets, toggle, vec2(150.0, 39.0), style).clicked() {
                self.pending = Some(if running { Action::Stop } else { Action::Start });
            }
            if skin_button_variant(ui, tex, assets, lang::tr("client.profiler.export_report"), vec2(132.0, 39.0), SkinButtonStyle::Metal).clicked() {
                if self.report.frame.frames > 0 || running { self.pending = Some(Action::Export); }
                else { self.message = lang::tr("client.profiler.data_available_please_start_collecting").into(); }
            }
            if skin_button_variant(ui, tex, assets, lang::tr("client.profiler.contents_report"), vec2(130.0, 39.0), SkinButtonStyle::Metal).clicked() {
                self.open_folder();
            }
            if running {
                ui.label(lang::trf("client.profiler.last_one_fps_total_ms", &[format_args!("{:.1}", self.latest.fps), format_args!("{}", self.latest.stalls_50ms)]));
            } else { ui.label(lang::tr("client.profiler.collection_closed")); }
        });
    }

    //横轴每一格对应一次提交，保留短暂的帧时尖峰。
    fn frame_times(&self, ui: &mut Ui) {
        let f = self.report.frame;
        ui.label(lang::trf("client.profiler.recent_frame_full_p95_ms", &[format_args!("{}", self.history.len()),
                            format_args!("{:.2}", f.p95_ms),
                            format_args!("{:.2}", f.worst_ms),
                            format_args!("{}", f.stalls_50ms),
                            format_args!("{}", f.peak_backlog)]));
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
                response.on_hover_text(lang::trf("client.profiler.distance_latest_frame_frame_ms", &[format_args!("{}", self.history.len() - 1 - i), format_args!("{:.3}", *ns as f64 / 1e6)]));
            }
        }
        let sources = &self.report.water_sources;
        if sources.is_empty() {
            ui.label(lang::tr("client.profiler.s_record_waterstones_collection"));
            return;
        }
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width() - 22.0, 26.0), Sense::hover());
        columns(ui, header, &[lang::tr("client.profiler.waterstones_coordinates"), lang::tr("client.profiler.number_inspections"), lang::tr("client.profiler.number_hibernations"), lang::tr("client.profiler.cumulative_ms"), lang::tr("client.profiler.peak_ms"), lang::tr("client.profiler.search_grids"), lang::tr("client.profiler.maximum_number_times")], Color32::GOLD);
        let height = (ui.available_height() - 42.0).max(60.0);
        ScrollArea::vertical().id_salt("water_sources").max_height(height).show_rows(ui, 26.0, sources.len(), |ui, range| {
            for i in range {
                let s = &sources[i];
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::hover());
                paint_skin_row(ui, r, false, resp.hovered(), i % 2 == 0);
                let kind = if s.drain { lang::tr("client.profiler.drystone") } else { lang::tr("client.profiler.wet_stone") };
                columns(ui, r, &[format!("{kind} {}  {:?}", s.id, s.cell), s.calls.to_string(), s.idle.to_string(),
                    format!("{:.3}", s.total_ns as f64 / 1e6), format!("{:.3}", s.max_ns as f64 / 1e6),
                    s.visited.to_string(), s.max_visited.to_string()], Color32::WHITE);
            }
        });
    }

    //保持采样窗口和导出报告口径一致，未取得显卡时间戳时不显示零毫秒。
    fn engine(&self, ui: &mut Ui) {
        let e = self.report.engine;
        if self.report.frame.frames == 0 { return; }
        let t = e.terrain;
        let [simulation, gui, meshes, render] = e.cpu_ms;
        let gpu = t.gpu_ms.map(|ms| format!("{ms:.2} ms"))
            .unwrap_or_else(|| lang::tr("client.profiler.iv_unavailable").to_owned());
        let rows = [
            ("client.profiler.iv_cpu", format!("{simulation:.2} / {gui:.2} / {meshes:.2} / {render:.2} ms")),
            ("client.profiler.iv_gpu", gpu),
            ("client.profiler.iv_regions", format!("{} / {} / {}", t.regions, e.visible, e.chunks)),
            ("client.profiler.iv_memory", format!("{:.2} / {:.2} MiB", e.chunk_bytes as f64 / 1048576.0, t.buffer_bytes as f64 / 1048576.0)),
            ("client.profiler.iv_mesh", format!("{} / {:.2} ms", t.meshes, t.mesh_ms)),
            ("client.profiler.iv_maps", format!("{} / {}", e.residents, e.remote_maps)),
            ("client.profiler.iv_people", format!("{} / {}", e.away, e.sleeping)),
            ("client.profiler.iv_paths", format!("{} / {} / {:.2} ms", e.paths, e.expanded, e.path_ms)),
        ];
        for (i, (key, value)) in rows.into_iter().enumerate() {
            let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            paint_skin_row(ui, r, false, resp.hovered(), i % 2 == 0);
            let font = control_font(16.0);
            ui.painter().text(r.left_center() + vec2(12.0, 0.0), Align2::LEFT_CENTER, lang::tr(key), font.clone(), Color32::WHITE);
            ui.painter().text(r.right_center() - vec2(12.0, 0.0), Align2::RIGHT_CENTER, value, font, Color32::from_rgb(251, 218, 145));
        }
    }

    //统计的是事件发生人次，不能当成唯一居民人数。
    fn counters(&self, ui: &mut Ui) {
        let f = self.report.frame;
        ui.label(lang::trf("client.profiler.simulation_backlog_frame_more_than", &[format_args!("{}", f.queued_frames),
                            format_args!("{}", f.stalls_50ms),
                            format_args!("{}", f.peak_backlog)]));
        ui.label(lang::tr("client.profiler.number_people_sent_delivered_aggregated"));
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
            crate::ui_hud::skin::search(ui, tex, assets, &mut self.search, lang::tr("client.profiler.search_name_resident_number"), 242.0);
            if !sampling && skin_tab(ui, tex, assets, if self.by_peak { lang::tr("client.profiler.peak_2") } else { lang::tr("client.profiler.cumulative_2") },
                vec2(106.0, 30.0), self.by_peak).clicked() { self.by_peak = !self.by_peak; }
            let help = if sampling { lang::tr("client.profiler.samples_estimate_length_main_route") }
                else if self.tab == 2 { lang::tr("client.profiler.number_times_click_resident_view") }
                else { lang::tr("client.profiler.ms_time_consuming_deduct_timed") };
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
        let titles: &[&str] = if sampling { &[lang::tr("client.profiler.functions"), lang::tr("client.profiler.hit"), lang::tr("client.profiler.estimated_ms")] }
            else { &[lang::tr("client.profiler.name"), lang::tr("client.profiler.number"), lang::tr("client.profiler.cumulative"), lang::tr("client.profiler.self"), lang::tr("client.profiler.average"), lang::tr("client.profiler.peak")] };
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
        if copied { self.message = lang::tr("client.profiler.duplicate_full_name").into(); }
        let mut info = self.selected.clone().unwrap_or_else(|| lang::tr("client.profiler.click_line_see_details_copy").to_owned());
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
