use std::time::{Duration, Instant};

//固定步长、单帧积压上限和主线程的模拟时间预算。
pub struct FixedStep {
    pub seconds: f32,
    pub max_steps: usize,
    pub budget: Duration,
}

impl FixedStep {
    //积压保留到下一帧，按本帧最慢的一步预留时间。回调收到本帧截止时刻。
    pub fn advance(&self, accumulated: f32, mut tick: impl FnMut(Instant)) -> (f32, usize) {
        let mut remaining = accumulated.min(self.seconds * self.max_steps as f32);
        if remaining < self.seconds {
            return (remaining, 0);
        }
        let start = Instant::now();
        let deadline = start + self.budget;
        let mut ticks = 0;
        let mut elapsed = 0;
        let mut peak = 0;
        while remaining >= self.seconds && ticks < self.max_steps {
            remaining -= self.seconds;
            tick(deadline);
            ticks += 1;
            if remaining < self.seconds {
                break;
            }
            let now = start.elapsed().as_micros();
            peak = peak.max(now - elapsed);
            elapsed = now;
            if elapsed + peak > self.budget.as_micros() {
                break;
            }
        }
        (remaining, ticks)
    }
}

//无窗口的固定频率主循环，处理超时时直接进入下一步，不额外休眠。
pub fn run_headless(step: Duration, mut frame: impl FnMut(f32)) -> ! {
    let seconds = step.as_secs_f32();
    loop {
        let start = Instant::now();
        frame(seconds);
        if let Some(wait) = step.checked_sub(start.elapsed()) {
            std::thread::sleep(wait);
        }
    }
}
