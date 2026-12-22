use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(crate) const FEATURES: wgpu::Features =
    wgpu::Features::TIMESTAMP_QUERY.union(wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS);

//提交命令后异步读回两个时间戳，等待期间跳过采样，不阻塞图形队列。
pub struct GpuTimer {
    queries: wgpu::QuerySet,
    resolve: wgpu::Buffer,
    readback: wgpu::Buffer,
    pending: Option<Receiver<Result<(), wgpu::BufferAsyncError>>>,
    latest: Option<f32>,
}

impl GpuTimer {
    //只在设备支持命令编码器时间戳时创建查询资源。
    pub fn new(device: &wgpu::Device) -> Option<Self> {
        if !device.features().contains(FEATURES) {
            return None;
        }
        let queries = device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("frame_timestamps"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        });
        let buffer = |name, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(name),
                size: 16,
                usage,
                mapped_at_creation: false,
            })
        };
        let resolve = buffer("gpu_resolve", wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC);
        let readback = buffer("gpu_time", wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ);
        Some(Self { queries, resolve, readback, pending: None, latest: None })
    }

    //读取已经完成的那一帧，并尽可能开始下一次采样。
    pub fn begin(&mut self, encoder: &mut wgpu::CommandEncoder, queue: &wgpu::Queue) -> Result<Option<f32>, String> {
        if let Some(rx) = &self.pending {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return Ok(self.latest),
                Err(TryRecvError::Disconnected) => return Err("GPU 计时回读通道中断".into()),
                Ok(result) => result.map_err(|e| e.to_string())?,
            }
            let bytes = self.readback.slice(..).get_mapped_range();
            let times: &[u64] = bytemuck::cast_slice(&bytes);
            self.latest = times[1].checked_sub(times[0]).map(|t| t as f32 * queue.get_timestamp_period() * 1e-6);
            drop(bytes);
            self.readback.unmap();
            self.pending = None;
        }
        encoder.write_timestamp(&self.queries, 0);
        Ok(self.latest)
    }

    //在最后一个场景通道之后写结束时间，解析到独立的可映射缓冲。
    pub fn end(&self, encoder: &mut wgpu::CommandEncoder) {
        if self.pending.is_some() {
            return;
        }
        encoder.write_timestamp(&self.queries, 1);
        encoder.resolve_query_set(&self.queries, 0..2, &self.resolve, 0);
        encoder.copy_buffer_to_buffer(&self.resolve, 0, &self.readback, 0, 16);
    }

    //必须在提交包含复制指令的命令缓冲后调用。
    pub fn submitted(&mut self) {
        if self.pending.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        self.readback.slice(..).map_async(wgpu::MapMode::Read, move |result| {
            let _ = tx.send(result);
        });
        self.pending = Some(rx);
    }
}
