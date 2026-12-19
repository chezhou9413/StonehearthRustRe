use std::collections::{BTreeMap, VecDeque};
use std::time::Duration;

//界面使用最近一秒的完整帧，最慢的一帧也按实际耗时计入。
#[derive(Default)]
pub(crate) struct FpsWindow {
    samples: VecDeque<Duration>,
    elapsed: Duration,
}

impl FpsWindow {
    //保留跨过窗口左边界的那一帧。
    pub fn push(&mut self, dt: Duration) {
        self.samples.push_back(dt);
        self.elapsed += dt;
        while self.elapsed - self.samples[0] >= Duration::from_secs(1) {
            self.elapsed -= self.samples.pop_front().unwrap();
        }
    }

    //帧数除以窗口持续时间，不对瞬时帧率取平均。
    pub fn fps(&self) -> f32 {
        if self.elapsed.is_zero() { return 0.0; }
        self.samples.len() as f32 / self.elapsed.as_secs_f32()
    }
}

//采集和压测共用原始帧耗时分布，只为不同的时长保存一份计数。
#[derive(Default)]
pub(crate) struct FrameTimes {
    counts: BTreeMap<u64, u64>,
    pub frames: u64,
    pub total_ns: u64,
}

impl FrameTimes {
    //保留系统时钟的纳秒精度，长帧不截断。
    pub fn add(&mut self, ns: u64) {
        *self.counts.entry(ns).or_default() += 1;
        self.frames += 1;
        self.total_ns += ns;
    }

    //按最近秩从慢到快查找分位数。
    pub fn percentile_ms(&self, percent: u64) -> f64 {
        let mut skip = self.frames * (100 - percent) / 100;
        for (&ns, &n) in self.counts.iter().rev() {
            if skip < n { return ns as f64 / 1e6; }
            skip -= n;
        }
        0.0
    }

    //取最慢的 1/N 帧，用这些帧的数量除以它们实际消耗的时间。
    pub fn low(&self, divisor: u64) -> f64 {
        let n = self.frames.div_ceil(divisor);
        let mut left = n;
        let mut sum = 0;
        for (&ns, &count) in self.counts.iter().rev() {
            let taken = left.min(count);
            sum += taken * ns;
            left -= taken;
            if left == 0 { break; }
        }
        if sum == 0 { 0.0 } else { n as f64 * 1e9 / sum as f64 }
    }

    //压测结算显示瞬时帧率范围。
    pub fn range(&self) -> (f64, f64) {
        let (Some((&best, _)), Some((&worst, _))) = (self.counts.first_key_value(), self.counts.last_key_value())
            else { return (0.0, 0.0); };
        (1e9 / worst as f64, 1e9 / best as f64)
    }
}
