use sh_assets::i18n as lang;
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use serde::Serialize;
use sh_assets::profile::{Batch, Stat, WaterSource};
use sh_sim::{CitizenTask, GameWorld};

//整次采集只保留耗时分布，逐帧数据随时间线分段写出。
#[derive(Default)]
pub(super) struct Frames {
    times: crate::frame_time::FrameTimes,
    stalls: u64,
    peak_backlog: u32,
    queued_frames: u64,
}

impl Frames {
    //使用两次绘制之间的真实间隔，包含呈现等待与超长帧。
    pub fn add(&mut self, ns: u64, pending: u32) {
        self.times.add(ns);
        self.stalls += u64::from(ns >= 50_000_000);
        self.peak_backlog = self.peak_backlog.max(pending);
        self.queued_frames += u64::from(pending > 0);
    }

    //全程与最近一个采样周期使用同一套口径。
    pub fn summary(&self) -> Summary {
        let t = &self.times;
        let seconds = t.total_ns as f64 / 1e9;
        Summary { frames: t.frames, seconds, fps: t.frames as f64 / seconds.max(1e-9),
            low_1_fps: t.low(100), low_0_1_fps: t.low(1000),
            p95_ms: t.percentile_ms(95), p99_ms: t.percentile_ms(99), worst_ms: t.percentile_ms(100), stalls_50ms: self.stalls,
            queued_frames: self.queued_frames, peak_backlog: self.peak_backlog }
    }
}

//积压指尚未执行的整步数量，正常的帧间插值时间不算积压。
#[derive(Clone, Copy, Default, Serialize)]
pub(super) struct Summary {
    pub frames: u64,
    pub seconds: f64,
    pub fps: f64,
    pub low_1_fps: f64,
    pub low_0_1_fps: f64,
    pub p95_ms: f64,
    pub p99_ms: f64,
    pub worst_ms: f64,
    pub stalls_50ms: u64,
    pub queued_frames: u64,
    pub peak_backlog: u32,
}

//每秒记录最近一帧的地形规模和采样周期内的寻路工作量。
#[derive(Default, Serialize, Clone, Copy)]
pub(super) struct Engine {
    pub terrain: ironvoxel::profile::TerrainStats,
    pub chunk_bytes: usize,
    pub chunks: usize,
    pub visible: usize,
    pub cpu_ms: [f32; 4],
    pub residents: usize,
    pub remote_maps: usize,
    pub away: usize,
    pub sleeping: usize,
    pub paths: u64,
    pub path_ms: f64,
    pub expanded: u64,
}

//每秒一个切片，便于定位帧时间突然抬升时的世界规模和居民状态。
#[derive(Serialize)]
pub(super) struct Slice<'a> {
    pub at_seconds: f64,
    pub frame: Summary,
    pub frame_times_ns: &'a [u64],
    pub water_sources: Vec<WaterSource>,
    pub tick: u64,
    pub speed: f32,
    pub paused: bool,
    pub citizens: usize,
    pub idle: usize,
    pub moving: usize,
    pub buildings: usize,
    pub active_sites: usize,
    pub items: usize,
    pub furniture: usize,
    pub draw_calls: usize,
    pub visible_citizens: usize,
    pub engine: Engine,
    pub systems: &'a HashMap<&'static str, Stat>,
    pub functions: &'a HashMap<&'static str, Stat>,
    pub hooks: &'a HashMap<String, Stat>,
    pub counters: &'a HashMap<&'static str, u64>,
    pub slowest_citizens_ns: Vec<(u32, u64)>,
}

//使用真实编号累计每位居民各阶段的总时长。闲逛和撤离中的居民只计入移动。
pub(super) fn interval<'a>(b: &'a Batch, world: &GameWorld, at: f64, frame: Summary,
    frame_times_ns: &'a [u64], render: crate::renderer::RenderStats) -> Slice<'a> {
    let mut residents = HashMap::<u32, u64>::new();
    for (&(id, _), s) in &b.citizens { *residents.entry(id).or_default() += s.total_ns; }
    let mut slowest: Vec<_> = residents.into_iter().collect();
    slowest.sort_unstable_by_key(|&(id, n)| (std::cmp::Reverse(n), id));
    slowest.truncate(10);
    let (remote_maps, away, sleeping) = world.campaigns.expedition_counts(&world.players);
    let paths = b.functions.get("sh_sim::pathfinder::search_open").copied().unwrap_or_default();
    let engine = Engine {
        terrain: render.terrain, chunk_bytes: world.terrain.chunk_bytes(), chunks: render.total_chunks,
        visible: render.visible_chunks, cpu_ms: render.phase_ms, residents: world.citizens.len(),
        remote_maps, away, sleeping, paths: paths.calls, path_ms: paths.total_ns as f64 / 1e6,
        expanded: b.counters.get(lang::tr("sim.pathfinder.find_way_spread_nodes")).copied().unwrap_or(0),
    };
    Slice { engine, at_seconds: at, frame, frame_times_ns, water_sources: water_sources(b),
        tick: world.tick_count, speed: world.time_scale, paused: world.paused,
        citizens: world.citizens.len(),
        idle: world.citizens.iter().filter(|c| c.path.is_empty() && matches!(c.task, CitizenTask::Idle)).count(),
        moving: world.citizens.iter().filter(|c| !c.path.is_empty()).count(),
        buildings: world.buildings.len(), active_sites: world.unfinished_building_indices().len(),
        items: world.dropped_items.len(), furniture: world.furniture.len(),
        draw_calls: render.draw_calls, visible_citizens: render.visible_citizens,
        systems: &b.systems, functions: &b.functions, hooks: &b.hooks, counters: &b.counters, slowest_citizens_ns: slowest }
}

//同一份统计用于窗口表格和 JSON 报告。
#[derive(Clone, Serialize)]
pub(super) struct Row {
    pub name: String,
    pub calls: u64,
    pub total_ms: f64,
    pub self_ms: f64,
    pub mean_ms: f64,
    pub max_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub citizen_id: Option<u32>,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub phases_ms: BTreeMap<&'static str, f64>,
}

impl Row {
    //纳秒只在展示和导出时换算。
    fn new(name: &str, s: Stat) -> Self {
        let total_ms = s.total_ns as f64 / 1e6;
        Self { name: name.to_owned(), calls: s.calls, total_ms, self_ms: s.self_ns as f64 / 1e6,
            mean_ms: total_ms / s.calls.max(1) as f64, max_ms: s.max_ns as f64 / 1e6, citizen_id: None, phases_ms: BTreeMap::new() }
    }
}

//采样命中与精确调用区分展示。主线程采样不推算调用次数和单次峰值。
#[derive(Default, Serialize)]
pub(super) struct Report {
    pub engine: Engine,
    pub version: &'static str,
    pub gpu: String,
    pub town: String,
    pub world_seed: u32,
    pub active_mods: Vec<sh_assets::mod_manager::ModVersion>,
    pub tick: u64,
    pub population: usize,
    pub timeline: String,
    pub notes: &'static str,
    pub frame: Summary,
    pub systems: Vec<Row>,
    pub functions: Vec<Row>,
    pub citizens: Vec<Row>,
    pub hooks: Vec<Row>,
    pub counters: BTreeMap<&'static str, u64>,
    pub water_sources: Vec<WaterSource>,
    pub sampling_error: Option<String>,
    pub main_thread_samples: Vec<Sample>,
}

//主线程落在哪些函数中，外部库和系统等待单独归类。
#[derive(Serialize)]
pub(super) struct Sample {
    pub name: String,
    pub hits: u64,
    pub estimated_ms: f64,
}

//仅每秒整理一次显示排序，列表切换时不需要重新查询游戏世界。
fn rows<K: AsRef<str>>(map: &HashMap<K, Stat>) -> Vec<Row> {
    let mut data: Vec<_> = map.iter().map(|(key, &stat)| Row::new(key.as_ref(), stat)).collect();
    data.sort_unstable_by(|a, b| b.total_ms.total_cmp(&a.total_ms));
    data
}

//耗时最高的水源排在前面，便于直接定位到地图坐标。
fn water_sources(batch: &Batch) -> Vec<WaterSource> {
    let mut sources: Vec<_> = batch.water_sources.values().copied().collect();
    sources.sort_unstable_by_key(|s| (std::cmp::Reverse(s.total_ns), s.id));
    sources
}

impl Report {
    //已离开城镇的居民仍保留最后一次记录的姓名。
    pub fn update(&mut self, b: &Batch, names: &HashMap<u32, String>, samples: &HashMap<Arc<str>, Stat>) {
        self.systems = rows(&b.systems);
        self.functions = rows(&b.functions);
        self.hooks = rows(&b.hooks);
        self.water_sources = water_sources(b);
        self.counters = b.counters.iter().map(|(&key, &n)| (key, n)).collect();
        self.main_thread_samples = samples.iter().map(|(key, s)| Sample {
            name: key.to_string(), hits: s.calls, estimated_ms: s.total_ns as f64 / 1e6,
        }).collect();
        self.main_thread_samples.sort_unstable_by_key(|s| std::cmp::Reverse(s.hits));
        let mut groups = HashMap::<u32, (Stat, BTreeMap<_, _>)>::new();
        for (&(id, phase), &stat) in &b.citizens {
            let (total, parts) = groups.entry(id).or_default();
            total.merge(stat);
            parts.insert(phase, stat.total_ns as f64 / 1e6);
        }
        self.citizens = groups.into_iter().map(|(id, (total, parts))| {
            let mut row = Row::new(names.get(&id).map_or(lang::tr("client.profiler.unnamed_hearthlings"), String::as_str), total);
            row.citizen_id = Some(id);
            row.phases_ms = parts;
            row
        }).collect();
        self.citizens.sort_unstable_by(|a, b| b.total_ms.total_cmp(&a.total_ms));
    }
}
