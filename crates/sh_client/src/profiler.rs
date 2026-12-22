use sh_assets::i18n as lang;
mod report;
#[cfg(all(windows, target_arch = "x86_64"))]
mod sampling;
mod view;

use std::{collections::HashMap, fs::{self, File}, io::{BufWriter, Write}, path::PathBuf,
    sync::Arc, time::{Instant, SystemTime, UNIX_EPOCH}};
use sh_assets::{logger, profile::{self, Batch, Stat}};
use sh_sim::GameWorld;
use report::{Frames, Report, Summary};
use crate::renderer::RenderStats;

//所有控制都在提交帧后生效，保证嵌套的计时区间已结束。
#[derive(PartialEq, Eq, Clone, Copy)]
enum Action { Start, Stop, Export }

//停止后只留汇总报告，释放计时器、采样线程和工作表。
#[derive(Default)]
pub(crate) struct Monitor {
    run: Option<Box<Recording>>,
    between_frames: Option<profile::Span<'static>>,
    report: Report,
    latest: Summary,
    history: std::collections::VecDeque<u64>,
    pending: Option<Action>,
    message: String,
    tab: usize,
    search: String,
    selected: Option<String>,
    by_peak: bool,
    revision: u64,
    filtered: view::Filter,
}

//整次采集与最近一秒分别统计，文件随时间追加，内存按实体和函数种类增长。
struct Recording {
    frames: Frames,
    recent: Frames,
    frame_times_ns: Vec<u64>,
    totals: Batch,
    names: HashMap<u32, String>,
    samples: HashMap<Arc<str>, Stat>,
    last: Instant,
    interval: Instant,
    stream: BufWriter<File>,
    #[cfg(all(windows, target_arch = "x86_64"))]
    sampler: Option<sampling::Sampler>,
}

//本地性能文件和日志放在一起，名称包含进程和微秒时间。
fn filename(suffix: &str) -> PathBuf {
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_micros();
    logger::log_path().with_file_name(format!("profile-{stamp}-{}.{suffix}", std::process::id()))
}

impl Monitor {
    //只有玩家点击采集才会创建文件、开启计时和解析函数符号。
    fn start(&mut self, gpu: &str) -> Result<(), String> {
        let path = filename("jsonl");
        let file = File::create_new(&path).map_err(|e| lang::trf("client.profiler.unable_create", &[format_args!("{}", path.display()), format_args!("{e}")]))?;
        let mut report = Report {
            version: env!("CARGO_PKG_VERSION"), gpu: gpu.to_owned(),
            timeline: path.file_name().unwrap().to_string_lossy().into_owned(),
            notes: lang::tr("client.profiler.time_consuming_range_called_self"), ..Default::default()
        };
        #[cfg(all(windows, target_arch = "x86_64"))]
        let sampler = match sampling::Sampler::start() {
            Ok(s) => Some(s),
            Err(e) => { log::error!("{}", lang::trf("client.profiler.could_start_function_sampling", &[format_args!("{e}")])); report.sampling_error = Some(e); None }
        };
        let now = Instant::now();
        self.run = Some(Box::new(Recording { frames: Frames::default(), recent: Frames::default(), totals: Batch::default(),
            frame_times_ns: Vec::new(), names: HashMap::new(), samples: HashMap::new(), last: now, interval: now, stream: BufWriter::new(file),
            #[cfg(all(windows, target_arch = "x86_64"))] sampler }));
        self.message = lang::trf("client.profiler.writing_ongoing_basis_logs", &[format_args!("{}", report.timeline)]);
        self.latest = Summary::default();
        self.history.clear();
        self.report = report;
        self.selected = None;
        self.revision += 1;
        profile::enable(true);
        Ok(())
    }

    //一次导出生成独立快照，持续采集不清零。
    fn export(&mut self) -> Result<(), String> {
        let path = filename("json");
        let write = || -> std::io::Result<()> {
            let mut file = BufWriter::new(File::create_new(&path)?);
            serde_json::to_writer_pretty(&mut file, &self.report)?;
            file.flush()
        };
        write().map_err(|e| lang::trf("client.profiler.performance_report_export_failed", &[format_args!("{e}")]))?;
        log::info!("{}", lang::trf("client.profiler.exported_performance_report", &[format_args!("{}", path.display())]));
        self.message = lang::trf("client.profiler.exported_logs", &[format_args!("{}", path.file_name().unwrap().to_string_lossy())]);
        Ok(())
    }

    //结束上次提交后的等待区间，窗口事件和系统调度不计入战斗或渲染。
    #[inline]
    pub fn begin_frame(&mut self) {
        self.between_frames = None;
    }

    //在完整帧之后合并各线程数据。关闭时不取时间、不读取世界。
    #[inline]
    pub fn frame(&mut self, world: &GameWorld, stats: RenderStats, gpu: &str) {
        if self.run.is_none() && self.pending.is_none() { return; }
        if let Err(e) = self.process(world, stats, gpu) {
            self.message = e;
            log::error!("{}", self.message);
        }
        self.between_frames = profile::system("client.profiler.frame_waiting_window_events");
    }

    //退出游戏时也提交不足一秒的尾段。
    pub fn finish(&mut self, world: &GameWorld, stats: RenderStats, gpu: &str) {
        if self.run.is_some() {
            self.begin_frame();
            self.pending = Some(Action::Stop);
            self.frame(world, stats, gpu);
        }
    }

    //按秒写入带上下文的时间线，手动导出或停止会提前结算当前周期。
    fn process(&mut self, world: &GameWorld, stats: RenderStats, gpu: &str) -> Result<(), String> {
        let action = self.pending.take();
        if action == Some(Action::Start) { return self.start(gpu); }
        let Some(run) = self.run.as_mut() else {
            return if action == Some(Action::Export) { self.export() } else { Ok(()) };
        };
        let now = Instant::now();
        let dt = (now - run.last).as_nanos() as u64;
        run.last = now;
        run.frames.add(dt, world.pending_ticks());
        run.recent.add(dt, world.pending_ticks());
        run.frame_times_ns.push(dt);
        if self.history.len() == 300 { self.history.pop_front(); }
        self.history.push_back(dt);
        if action.is_none() && (now - run.interval).as_secs() == 0 { return Ok(()); }
        if action == Some(Action::Stop) { profile::enable(false); }
        //汇总发生在本帧计时结束之后，耗时归到下一个采样区间。
        let _aggregate = profile::system("client.profiler.analyser_summary_writing_disk");
        let batch = profile::collect();
        run.totals.merge(&batch);
        #[cfg(all(windows, target_arch = "x86_64"))]
        if let Some(s) = &mut run.sampler {
            if action == Some(Action::Stop) { s.stop(); }
            let (samples, failure) = s.take();
            if let Some(e) = failure { self.report.sampling_error = Some(e); }
            for (name, stat) in samples { run.samples.entry(name).or_default().merge(stat); }
        }
        for c in &world.citizens {
            run.names.entry(c.id).or_insert_with(|| format!("{} · {}", c.id, c.name));
        }
        self.latest = run.recent.summary();
        if world.is_camp_placed || self.report.active_mods.is_empty() {
            self.report.town.clone_from(&world.town_name);
            self.report.world_seed = world.world_seed;
            self.report.active_mods.clone_from(&world.resources.active_mods);
            self.report.tick = world.tick_count;
            self.report.population = world.citizens.len();
        }
        self.report.frame = run.frames.summary();
        self.report.update(&run.totals, &run.names, &run.samples);
        self.revision += 1;
        let slice = report::interval(&batch, world, self.report.frame.seconds, self.latest, &run.frame_times_ns, stats);
        self.report.engine = slice.engine;
        if let Err(err) = serde_json::to_writer(&mut run.stream, &slice).map_err(std::io::Error::from)
            .and_then(|()| run.stream.write_all(b"\n")).and_then(|()| run.stream.flush()) {
            profile::enable(false);
            self.run = None;
            return Err(lang::trf("client.profiler.timeline_writing_failed_collection_stopped", &[format_args!("{err}")]));
        }
        run.recent = Frames::default();
        run.frame_times_ns.clear();
        run.interval = now;
        if action == Some(Action::Stop) { self.run = None; }
        if action.is_some() { self.export()?; }
        Ok(())
    }

    //打开本轮报告所在目录。
    fn open_folder(&mut self) {
        let dir = logger::log_path().parent().unwrap();
        if let Err(e) = fs::create_dir_all(dir).and_then(|_| std::process::Command::new("explorer.exe").arg(dir).spawn()) {
            self.message = lang::trf("client.profiler.unable_open_report_directory", &[format_args!("{e}")]);
            log::error!("{}", self.message);
        }
    }
}
