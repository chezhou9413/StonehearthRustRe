use crate::i18n as lang;
use serde::Serialize;
use std::cell::Cell;
use std::collections::HashMap;
use std::sync::{Arc, Mutex, atomic::{AtomicBool, Ordering}};
use std::time::Instant;

//关闭时只检查开关，不访问时钟、线程缓存和互斥量。
static ACTIVE: AtomicBool = AtomicBool::new(false);
static THREADS: Mutex<Vec<Arc<Mutex<Batch>>>> = Mutex::new(Vec::new());
thread_local! {
    static CHILDREN: Cell<u64> = const { Cell::new(0) };
    static LOCAL: Arc<Mutex<Batch>> = {
        let local = Arc::new(Mutex::new(Batch::default()));
        THREADS.lock().unwrap().push(local.clone());
        local
    };
}

//同一线程内嵌套的计时会扣除子区间，其他工作线程单独统计。
#[derive(Default, Clone, Copy, Debug, Serialize)]
pub struct Stat {
    pub calls: u64,
    pub total_ns: u64,
    pub self_ns: u64,
    pub max_ns: u64,
}

impl Stat {
    //累计期间保留最慢一次调用。
    pub fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.total_ns += other.total_ns;
        self.self_ns += other.self_ns;
        self.max_ns = self.max_ns.max(other.max_ns);
    }
}

//水石记下位置和类型，同一件物品搬迁后按新位置分别统计。
#[derive(Clone, Copy, Serialize)]
pub struct WaterSource {
    pub id: u32,
    pub cell: [i32; 3],
    pub drain: bool,
    pub calls: u64,
    pub idle: u64,
    pub total_ns: u64,
    pub max_ns: u64,
    pub visited: u64,
    pub max_visited: u64,
}

impl WaterSource {
    //保留最慢一次和搜索最多的一次，两者可能发生在不同帧。
    fn merge(&mut self, other: Self) {
        self.calls += other.calls;
        self.idle += other.idle;
        self.total_ns += other.total_ns;
        self.max_ns = self.max_ns.max(other.max_ns);
        self.visited += other.visited;
        self.max_visited = self.max_visited.max(other.max_visited);
    }
}

//居民按稳定编号与工作阶段拆分。DLL 使用绑定的完整标识。
#[derive(Default)]
pub struct Batch {
    pub systems: HashMap<&'static str, Stat>,
    pub functions: HashMap<&'static str, Stat>,
    pub citizens: HashMap<(u32, &'static str), Stat>,
    pub hooks: HashMap<String, Stat>,
    pub counters: HashMap<&'static str, u64>,
    pub water_sources: HashMap<(u32, [i32; 3], bool), WaterSource>,
}

impl Batch {
    //每秒合并工作线程的局部统计，热路径上不争用同一张表。
    pub fn merge(&mut self, b: &Self) {
        for (&k, &s) in &b.systems { self.systems.entry(k).or_default().merge(s); }
        for (&k, &s) in &b.functions { self.functions.entry(k).or_default().merge(s); }
        for (&k, &s) in &b.citizens { self.citizens.entry(k).or_default().merge(s); }
        for (k, &s) in &b.hooks { self.hooks.entry(k.clone()).or_default().merge(s); }
        for (&k, &n) in &b.counters { *self.counters.entry(k).or_default() += n; }
        for (&k, &s) in &b.water_sources { self.water_sources.entry(k).and_modify(|v| v.merge(s)).or_insert(s); }
    }
}

//只在完整帧的交界处启动与停止，保证没有跨会话的计时。
pub fn enable(on: bool) { ACTIVE.store(on, Ordering::Relaxed); }

//主循环在一帧结束后汇总，各工作线程保留容器容量。
pub fn collect() -> Batch {
    let mut batch = Batch::default();
    THREADS.lock().unwrap().retain(|thread| {
        let mut b = thread.lock().unwrap();
        batch.merge(&b);
        if !enabled() { *b = Batch::default(); }
        else {
            b.systems.clear();
            b.functions.clear();
            b.citizens.clear();
            b.hooks.clear();
            b.counters.clear();
            b.water_sources.clear();
        }
        Arc::strong_count(thread) > 1
    });
    batch
}

//调用方用它保护只为诊断构造的参数。
#[inline(always)]
pub fn enabled() -> bool { ACTIVE.load(Ordering::Relaxed) }

//非时间计数器用于解释卡顿时的积压和寻路工作量。
#[inline]
pub fn count(name: &'static str, n: usize) {
    if enabled() && n > 0 {
        let name = lang::tr(name);
        LOCAL.with(|local| *local.lock().unwrap().counters.entry(name).or_default() += n as u64);
    }
}

//只由开启采集的水文步调用，逐格搜索不读时钟。
pub fn water_source(id: u32, cell: [i32; 3], drain: bool, elapsed: std::time::Duration, visited: usize, idle: bool) {
    let ns = elapsed.as_nanos() as u64;
    let s = WaterSource { id, cell, drain, calls: 1, idle: u64::from(idle), total_ns: ns, max_ns: ns,
        visited: visited as u64, max_visited: visited as u64 };
    LOCAL.with(|local| {
        local.lock().unwrap().water_sources.entry((id, cell, drain)).and_modify(|v| v.merge(s)).or_insert(s);
    });
}

//每个计时点的名称在编译时固定，模组名称由绑定表提供。
enum Key<'a> {
    System(&'static str, Option<&'static str>),
    Function(&'static str),
    Citizen(u32, &'static str),
    Hook(&'a str),
}

//作用域退出时处理提前返回和循环跳转。计时必须在同一线程结束。
#[must_use]
pub struct Span<'a> {
    key: Key<'a>,
    start: Instant,
    parent: u64,
    local: std::marker::PhantomData<*const ()>,
}

//只有开启采集时才进入计时逻辑。
#[inline(never)]
fn begin(key: Key<'_>) -> Span<'_> {
    let parent = CHILDREN.replace(0);
    Span { key, start: Instant::now(), parent, local: std::marker::PhantomData }
}

//一组连续的模拟或渲染工作。
#[inline(always)]
pub fn system(name: &'static str) -> Option<Span<'static>> {
    enabled().then(|| begin(Key::System(lang::tr(name), None)))
}

//同一个入口同时作为系统和函数统计，避免重复计时影响自身耗时。
#[inline(always)]
pub fn subsystem(name: &'static str, function: &'static str) -> Option<Span<'static>> {
    enabled().then(|| begin(Key::System(lang::tr(name), Some(function))))
}

//指定函数的精确调用次数、总耗时和峰值。
#[inline(always)]
pub fn function(name: &'static str) -> Option<Span<'static>> {
    enabled().then(|| begin(Key::Function(name)))
}

//只归属该居民实际执行的工作，不均摊全局派工和渲染耗时。
#[inline(always)]
pub fn citizen(id: u32, phase: &'static str) -> Option<Span<'static>> {
    enabled().then(|| begin(Key::Citizen(id, lang::tr(phase))))
}

//本体 DLL 和玩家 DLL 的回调在同一位置计时。
#[inline(always)]
pub fn hook(id: &str) -> Option<Span<'_>> {
    enabled().then(|| begin(Key::Hook(id)))
}

impl Drop for Span<'_> {
    //嵌套时只把整个区间计入直接父层一次。
    #[inline(never)]
    fn drop(&mut self) {
        let elapsed = self.start.elapsed().as_nanos() as u64;
        let children = CHILDREN.replace(self.parent + elapsed);
        let stat = Stat { calls: 1, total_ns: elapsed, self_ns: elapsed.saturating_sub(children), max_ns: elapsed };
        LOCAL.with(|local| {
            let mut b = local.lock().unwrap();
            let entry = match self.key {
                Key::System(s, function) => {
                    if let Some(f) = function { b.functions.entry(f).or_default().merge(stat); }
                    b.systems.entry(s).or_default()
                }
                Key::Function(s) => b.functions.entry(s).or_default(),
                Key::Citizen(id, phase) => b.citizens.entry((id, phase)).or_default(),
                Key::Hook(s) => {
                    if let Some(v) = b.hooks.get_mut(s) { v.merge(stat); return; }
                    b.hooks.entry(s.to_owned()).or_default()
                }
            };
            entry.merge(stat);
        });
    }
}
