use crate::map::{Level, actors::Motion};
use egui::{Color32, RichText};
use ironvoxel_render::{InstancedDraw, timing::GpuTimer};
use serde::Serialize;
use std::{collections::VecDeque, fs::File, path::Path, time::{Instant, SystemTime}};

const LIMIT: usize = 240;

//帧间隔包括显示等待。CPU 提交与异步回读的 GPU 时间不能直接相加。
#[derive(Default, Serialize)]
struct Sample {
    interval_ms: f32,
    update_ms: f32,
    acquire_ms: f32,
    terrain_ms: f32,
    submit_ms: f32,
    gpu_last_ms: Option<f32>,
    draws: usize,
    shadows: usize,
    triangles: usize,
    regions: usize,
    terrain_lod: [usize; 3],
    pending: usize,
    actors: usize,
    objects: usize,
}

//窗口关闭或切出三维页时不采样，恢复时舍弃跨越空闲期的帧间隔。
#[derive(Default)]
pub(crate) struct Monitor {
    previous: Option<Instant>,
    current: Sample,
    samples: VecDeque<Sample>,
    timer: Option<GpuTimer>,
    gpu_error: String,
    frozen: bool,
    playing: bool,
    pub active: bool,
    status: String,
}

impl Monitor {
    //开始试运行时清空旧帧，停止后冻结试运行数据以便导出。
    pub fn mode(&mut self, visible: bool, playing: bool) {
        if self.playing != playing {
            self.playing = playing;
            self.frozen = !playing;
            self.previous = None;
            if playing { self.samples.clear(); self.status.clear(); }
        }
        self.active = visible && !self.frozen;
        if !self.active { self.previous = None; }
    }

    //相机和区域任务已更新，统计当前地图驻留规模。
    pub fn update(&mut self, now: Instant, update: Instant, map: &Level) {
        self.current = Sample {
            interval_ms: self.previous.replace(now).map_or(0.0, |t| (now - t).as_secs_f32() * 1000.0),
            update_ms: elapsed(update), regions: map.stream.loaded().iter().len(), pending: map.stream.pending(),
            actors: map.actors.positions().len(), objects: map.objects.items.len(), ..Default::default()
        };
    }

    //等待交换链与地形网格同步分别计时。
    pub fn terrain(&mut self, terrain_ms: f32, lod: [usize; 3]) {
        self.current.terrain_ms = terrain_ms;
        self.current.terrain_lod = lod;
    }

    //统计主视图几何量，设备支持时记录三维场景和后处理命令的时间戳。
    pub fn begin(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder,
        draws: &[InstancedDraw<'_>], shadows: usize) {
        self.current.draws = draws.len();
        self.current.shadows = shadows;
        self.current.triangles = draws.iter().map(|d| d.indices.len() / 3 * d.instances.len()).sum();
        if self.timer.is_none() && self.gpu_error.is_empty() {
            self.timer = GpuTimer::new(device);
            if self.timer.is_none() { self.gpu_error = "不支持时间戳".into(); }
        }
        if let Some(timer) = &mut self.timer {
            match timer.begin(encoder, queue) {
                Ok(ms) => self.current.gpu_last_ms = ms,
                Err(e) => { self.gpu_error = e; self.timer = None; }
            }
        }
    }

    //结束时间戳不包含面板本身。
    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        if let Some(timer) = &self.timer { timer.end(encoder); }
    }

    //GPU 结果在后续帧读取，不同步等待显卡。
    pub fn submit(&mut self, start: Instant, acquire_ms: f32) {
        if let Some(timer) = &mut self.timer { timer.submitted(); }
        self.current.acquire_ms = acquire_ms;
        self.current.submit_ms = elapsed(start) - acquire_ms;
        if self.current.interval_ms <= 0.0 { return; }
        if self.samples.len() == LIMIT { self.samples.pop_front(); }
        self.samples.push_back(std::mem::take(&mut self.current));
    }

    //导出最近一段原始数据，不包含用户路径、存档内容或模型。
    fn export(&self, path: &Path, adapter: &str) -> Result<String, String> {
        let stamp = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_err(|e| e.to_string())?.as_millis();
        let out = path.with_extension(format!("profile-{stamp}.json"));
        let file = File::create_new(&out).map_err(|e| e.to_string())?;
        let report = serde_json::json!({"engine": ironvoxel::VERSION, "gpu": adapter, "frames": self.samples});
        serde_json::to_writer(file, &report).map_err(|e| e.to_string())?;
        Ok(format!("已导出 {}", out.display()))
    }

    //面板只统计有连续帧的区间，曲线上的水平线表示每秒 60 帧的预算。
    pub fn panel(&mut self, ctx: &egui::Context, visible: &mut bool, map: &Level, path: &Path, adapter: &str) {
        egui::Window::new("性能监视器   F3").open(visible).default_pos([16.0, 108.0])
            .default_width(310.0).resizable(false).show(ctx, |ui| {
            ui.label(adapter);
            if let Some(last) = self.samples.back() {
                let mut values: Vec<_> = self.samples.iter().map(|s| s.interval_ms).collect();
                let mean = values.iter().sum::<f32>() / values.len() as f32;
                let i = (values.len() * 95).div_ceil(100) - 1;
                let p95 = *values.select_nth_unstable_by(i, f32::total_cmp).1;
                let max = values.iter().copied().fold(33.34_f32, f32::max);
                ui.horizontal(|ui| {
                    ui.label(RichText::new(format!("{:.1} FPS", 1000.0 / mean)).color(Color32::LIGHT_GREEN).size(19.0));
                    ui.label(format!("均值 {mean:.2}   P95 {p95:.2} ms"));
                });
                let (rect, _) = ui.allocate_exact_size(egui::vec2(294.0, 62.0), egui::Sense::hover());
                let painter = ui.painter();
                painter.rect_filled(rect, 3.0, Color32::from_gray(19));
                let y = |ms| rect.bottom() - rect.height() * ms / max;
                painter.hline(rect.x_range(), y(1000.0 / 60.0), (1.0, Color32::from_gray(105)));
                let line = self.samples.iter().enumerate().map(|(i, s)| {
                    egui::pos2(rect.left() + i as f32 * rect.width() / (LIMIT - 1) as f32, y(s.interval_ms))
                }).collect();
                painter.add(egui::Shape::line(line, (1.5, Color32::LIGHT_BLUE)));
                ui.label(format!("最近 {} 帧    参考线 16.67 ms", values.len()));
                let gpu = last.gpu_last_ms.map(|v| format!("{v:.2} ms")).unwrap_or_else(|| {
                    if self.gpu_error.is_empty() { "等待读回".into() } else { self.gpu_error.clone() }
                });
                ui.separator();
                ui.label(format!("模拟与分区 {:.2} ms    等待画面 {:.2} ms", last.update_ms, last.acquire_ms));
                ui.label(format!("CPU 绘制 {:.2} ms    其中地形 {:.2} ms", last.submit_ms, last.terrain_ms));
                ui.label(format!("GPU 场景    {gpu}"));
                ui.label(format!("主视图 {} 批    阴影 {} 批", last.draws, last.shadows));
                ui.label(format!("主视图 {} 三角形    物体 {}    实体 {}", last.triangles, last.objects, last.actors));
                ui.label(format!("驻留 {} 区    排队 {}", last.regions, last.pending));
                let [near, middle, far] = last.terrain_lod;
                ui.label(format!("地形分区    近 {near}    中 {middle}    远 {far}"));
            } else { ui.label("等待连续帧…"); }
            let stats = map.stream.stats();
            ui.collapsing("当前分区与模拟", |ui| {
                ui.label(format!("行进 {}    休眠区 {}    释放 {}", map.actors.column::<Motion>().len(),
                    map.regions.sleeping_regions(), stats.released));
                ui.label(format!("上次加载 {:.2} ms    写回 {:.2} ms", stats.last_load.as_secs_f32() * 1000.0,
                    stats.last_save.as_secs_f32() * 1000.0));
                ui.label(format!("镜头 {:.1}   {:.1}   {:.1}", map.focus.x, map.focus.y, map.focus.z));
            });
            ui.horizontal(|ui| {
                if ui.button(if self.frozen { "继续采样" } else { "冻结" }).clicked() { self.frozen = !self.frozen; }
                if ui.button("清空").clicked() { self.samples.clear(); self.previous = None; self.status.clear(); }
                if ui.add_enabled(!self.samples.is_empty(), egui::Button::new("导出 JSON")).clicked() {
                    self.status = self.export(path, adapter).unwrap_or_else(|e| e);
                }
            });
            if !self.status.is_empty() { ui.label(&self.status); }
        });
    }
}

//把单调时钟间隔转换为毫秒。
pub(super) fn elapsed(start: Instant) -> f32 { start.elapsed().as_secs_f32() * 1000.0 }
