use std::sync::{Arc, atomic::{AtomicBool, Ordering}};
use std::time::{Duration, Instant};

//交换链等待和提交计入主线程渲染用时，GPU 时间由设备异步返回。
pub(crate) struct Diagnostics {
    failed: Arc<AtomicBool>,
    next_sample: Instant,
    next_report: Instant,
    next_warning: Instant,
    pub wait_ms: f32,
    pub submit_ms: f32,
    pub present_ms: f32,
    last_gpu_ms: Option<f32>,
}

impl Diagnostics {
    //回调可能来自驱动线程，只记录错误并通知事件循环停止使用设备。
    pub fn new(device: &wgpu::Device, backend: wgpu::Backend) -> Self {
        let failed = Arc::new(AtomicBool::new(false));
        let lost = failed.clone();
        device.set_device_lost_callback(move |reason, message| {
            if reason == wgpu::DeviceLostReason::Unknown {
                lost.store(true, Ordering::Relaxed);
                log::error!(target: "gpu", "backend={backend:?} device_lost={reason:?} {message}");
            }
        });
        let error = failed.clone();
        device.on_uncaptured_error(Box::new(move |e| {
            if !error.swap(true, Ordering::Relaxed) {
                log::error!(target: "gpu", "backend={backend:?} device_error={e}");
            }
        }));
        let now = Instant::now();
        Self {
            failed, next_sample: now, next_report: now + Duration::from_secs(5), next_warning: now,
            wait_ms: 0.0, submit_ms: 0.0, present_ms: 0.0, last_gpu_ms: None,
        }
    }

    //加载画面与游戏共用同一个设备状态。
    pub fn failed(&self) -> bool {
        self.failed.load(Ordering::Relaxed)
    }

    //超时只跳过当前帧，设备内存耗尽或无法恢复时终止绘制。
    pub fn surface_error(&mut self, err: &wgpu::SurfaceError) {
        let now = Instant::now();
        let wait_ms = self.wait_ms;
        match err {
            wgpu::SurfaceError::Timeout | wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated => {
                if now >= self.next_warning {
                    self.next_warning = now + Duration::from_secs(5);
                    log::warn!(target: "gpu", "surface={err:?} acquire_ms={wait_ms:.2}");
                }
            }
            _ => {
                self.failed.store(true, Ordering::Relaxed);
                log::error!(target: "gpu", "surface={err:?} acquire_ms={wait_ms:.2}");
            }
        }
    }

    //常规游玩每秒取样一次，性能分析模式仍逐帧采集。
    pub fn sample_due(&mut self) -> bool {
        let now = Instant::now();
        if now < self.next_sample { return false; }
        self.next_sample = now + Duration::from_secs(1);
        true
    }

    //定期记录一帧，明显卡顿时提前记录，连续慢帧不刷屏。
    pub fn record(&mut self, render_ms: f32, stats: super::RenderStats, limit: u16) {
        if let Some(ms) = stats.terrain.gpu_ms { self.last_gpu_ms = Some(ms); }
        let now = Instant::now();
        let slow = render_ms >= 100.0;
        if now < self.next_report && !(slow && now >= self.next_warning) { return; }
        self.next_report = now + Duration::from_secs(30);
        if slow { self.next_warning = now + Duration::from_secs(5); }
        let gpu = self.last_gpu_ms.map_or_else(|| "n/a".to_owned(), |ms| format!("{ms:.2}"));
        log::info!(target: "gpu", "frame_limit={limit} render_ms={render_ms:.2} acquire_ms={:.2} submit_ms={:.2} present_ms={:.2} last_scene_gpu_ms={gpu} draws={} chunks={}/{}",
            self.wait_ms, self.submit_ms, self.present_ms, stats.draw_calls, stats.visible_chunks, stats.total_chunks);
    }
}
