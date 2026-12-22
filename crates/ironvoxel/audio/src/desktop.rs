use crate::{MIX_FRAMES, MIX_RATE, MIX_SAMPLES};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig, traits::{DeviceTrait, HostTrait, StreamTrait}};
use std::sync::{Arc, atomic::{AtomicU64, AtomicUsize, Ordering}, mpsc};

type Block = [i16; MIX_SAMPLES];
const QUEUE: usize = 4;

//由 CoreAudio 或 ALSA 消费混音结果，设备回调不阻塞等候游戏线程。
pub struct Output {
    _stream: Stream,
    tx: mpsc::SyncSender<Block>,
    queued: Arc<AtomicUsize>,
    consumed: Arc<AtomicU64>,
    error: mpsc::Receiver<cpal::StreamError>,
}

impl Output {
    //尊重设备默认采样率和声道数。
    pub fn open() -> Result<Self, String> {
        let device = cpal::default_host().default_output_device().ok_or("未找到音频输出设备")?;
        let cfg = device.default_output_config().map_err(|e| e.to_string())?;
        match cfg.sample_format() {
            SampleFormat::F32 => Self::stream::<f32>(&device, &cfg.into()),
            SampleFormat::I16 => Self::stream::<i16>(&device, &cfg.into()),
            SampleFormat::I32 => Self::stream::<i32>(&device, &cfg.into()),
            SampleFormat::U16 => Self::stream::<u16>(&device, &cfg.into()),
            format => Err(format!("不支持的设备采样格式 {format}")),
        }
    }

    //分数相位跨输出缓冲保留，播放时钟使用源音频帧数。
    fn stream<T: SizedSample + FromSample<f32>>(device: &cpal::Device, config: &StreamConfig) -> Result<Self, String> {
        let (tx, rx) = mpsc::sync_channel::<Block>(QUEUE);
        let (fail, error) = mpsc::channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let consumed = Arc::new(AtomicU64::new(0));
        let (pending, count) = (queued.clone(), consumed.clone());
        let step = f64::from(MIX_RATE) / f64::from(config.sample_rate);
        let channels = usize::from(config.channels);
        let mut cursor = MIX_FRAMES as f64;
        let mut samples = [0; MIX_SAMPLES];
        let stream = device.build_output_stream(config, move |out: &mut [T], _| {
            for frame in out.chunks_exact_mut(channels) {
                if cursor >= MIX_FRAMES as f64 {
                    let Ok(block) = rx.try_recv() else { frame.fill(T::from_sample(0.0)); continue };
                    samples = block;
                    pending.fetch_sub(1, Ordering::Release);
                    cursor -= MIX_FRAMES as f64;
                }
                let index = cursor as usize * 2;
                for (ch, value) in frame.iter_mut().enumerate() {
                    let v = if channels == 1 { (samples[index] as f32 + samples[index+1] as f32) * 0.5 }
                        else if ch < 2 { samples[index+ch] as f32 } else { 0.0 };
                    *value = T::from_sample(v / 32768.0);
                }
                cursor += step;
                if cursor >= MIX_FRAMES as f64 { count.fetch_add(MIX_FRAMES as u64, Ordering::Relaxed); }
            }
        }, move |e| { let _ = fail.send(e); }, None).map_err(|e| e.to_string())?;
        stream.play().map_err(|e| e.to_string())?;
        Ok(Self { _stream: stream, tx, queued, consumed, error })
    }

    //每轮最多提交一个音频块，留出处理暂停和退出消息的机会。
    pub fn pump(&mut self, played: &AtomicU64, mut fill: impl FnMut(&mut Block)) -> Result<bool, String> {
        if let Ok(e) = self.error.try_recv() { return Err(e.to_string()); }
        played.store(self.consumed.load(Ordering::Relaxed), Ordering::Relaxed);
        if self.queued.load(Ordering::Acquire) >= QUEUE { return Ok(false); }
        let mut block = [0; MIX_SAMPLES];
        fill(&mut block);
        self.queued.fetch_add(1, Ordering::Release);
        self.tx.send(block).map_err(|e| e.to_string())?;
        Ok(true)
    }
}
