mod expedition;
use ironvoxel::{ecs::Dense, maps::Entity, stream::{Journal, RegionBatch}};
use std::{hint::black_box, time::Instant};

//固定规模的无窗口基准，计时不包含建表、文件读写和程序启动。
struct Unit {
    id: u64,
    position: f32,
}

impl Entity for Unit {
    //使用稀疏编号避免把数组下标当成身份。
    fn entity_id(&self) -> u64 { self.id }
}

//先预热一次，再记录整批工作耗时，保留中位和第 95 百分位。
fn measure(name: &str, mut work: impl FnMut() -> u64) -> u64 {
    let fingerprint = black_box(work());
    let mut samples = [0.0; 31];
    for elapsed in &mut samples {
        let start = Instant::now();
        let result = black_box(work());
        *elapsed = start.elapsed().as_secs_f64() * 1000.0;
        assert_eq!(result, fingerprint, "相同输入的结算结果发生变化");
    }
    samples.sort_by(f64::total_cmp);
    println!("{name}  p50={:.4} ms  p95={:.4} ms  result={fingerprint}", samples[15], samples[29]);
    fingerprint
}

//比较同一组查找，再测连续更新和带负坐标的写时复制快照。
pub fn report() -> Result<(), String> {
    if cfg!(debug_assertions) { return Err("请使用发布版运行基准".into()); }
    let mut actors = Dense::default();
    for i in 0..10_000 { actors.push(Unit { id: i * 7 + 1, position: i as f32 }); }
    let keys: Vec<u64> = (0..4096).map(|i| (i * 7919 % 10_000) * 7 + 1).collect();
    println!("IronVoxel {}  {}  {}  n=31", ironvoxel::VERSION, std::env::consts::OS, std::env::consts::ARCH);
    let linear = measure("linear-4096", || keys.iter().map(|&id| {
        let key = black_box(id);
        actors.iter().find(|u| u.id == key).unwrap().position as u64
    }).sum());
    let indexed = measure("dense-4096", || keys.iter().map(|&id| actors.by_id(black_box(id)).unwrap().position as u64).sum());
    if linear != indexed { return Err("索引查询与顺序查询结果不符".into()); }
    measure("update-10000x100", || {
        for t in 0..100 {
            for unit in actors.iter_mut() { unit.position = unit.id as f32 * 0.5 + t as f32; }
            black_box(&actors);
        }
        actors.last().unwrap().position.to_bits() as u64
    });
    let mut log = Journal::default();
    for x in -256..256 {
        for z in -128..128 {
            log.insert(ironvoxel::ecs::Cell::new(x, 1, z), 3u8);
        }
    }
    measure("snapshot-131072x1000", || {
        for _ in 0..1000 { black_box(log.clone()); }
        log.pages().len() as u64
    });
    let batches = log.batches(|_, &m| m);
    let cells = measure("apply-131072", || {
        let mut count = 0;
        RegionBatch::apply(&batches, |p, &m| p.y == 1 && m == 3, |p, m| {
            black_box((p,m));
            count += 1;
        }).unwrap();
        count
    });
    if cells != 131_072 { return Err("区域同步数量不符".into()); }
    expedition::report();
    Ok(())
}
