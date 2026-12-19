use std::collections::{HashMap, hash_map::RandomState};
use std::hash::BuildHasher;
use std::io::Cursor;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use glam::Vec3;
use sh_assets::AssetDatabase;
use sh_sim::{HarvestKind, JobId, MonsterKind, SimEvent};
use symphonia::core::audio::{SampleBuffer, SignalSpec};
use symphonia::core::codecs::{CODEC_TYPE_NULL, Decoder as SymDecoder, DecoderOptions};
use symphonia::core::errors::Error as SymError;
use symphonia::core::formats::{FormatOptions, FormatReader};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

use crate::settings::GameSettings;
use self::effects::Cue;
use self::oneshots::{Scope, ShortSounds, Shot};

mod effects;
mod music;
mod oneshots;
mod scene;
mod score;
mod workshop;
pub use score::BgmTrack;

const MIX_RATE: u32 = 48_000;
const MIX_FRAMES: usize = 512;
const MIX_SAMPLES: usize = MIX_FRAMES * 2;
const RING_BUFFERS: usize = 4;
const MAX_SFX_VOICES: usize = 24;

//按资源别名解析原版和模组媒体，多个声部共用压缩数据。
fn read_clip(
    assets: &AssetDatabase,
    media: &mut HashMap<String, Arc<[u8]>>,
    uri: &str,
) -> Option<Arc<[u8]>> {
    let path = match assets.registry.resolve_uri(uri, "") {
        Ok(path) => path,
        Err(err) => {
            log::warn!("无法解析音频 {uri}，原因是 {err}");
            return None;
        }
    };
    if let Some(bytes) = media.get(&path) {
        return Some(bytes.clone());
    }
    match assets.read_media(&path) {
        Ok(bytes) => {
            let clip: Arc<[u8]> = bytes.into();
            media.insert(path, clip.clone());
            Some(clip)
        }
        Err(err) => {
            log::warn!("无法读取音频 {path}，原因是 {err}");
            None
        }
    }
}

//音频随机选择与模拟随机序列分离，联机客户端可各自选曲。
fn choose_index(count: usize) -> usize {
    if count == 1 { 0 } else { RandomState::new().hash_one(count) as usize % count }
}

//界面反馈与一次性事件音效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SfxKind {
    Combat(crate::combat_sound::CombatSound),
    UiClick,
    UiHover,
    BuildSelect,
    BuildDrag,
    BuildSurface(sh_assets::building_template::BuildMaterial),
    BuildRoad,
    BuildRotate,
    BuildHole,
    BuildErase,
    BuildDecor,
    BuildWindow,
    BuildMaterial,
    BuildHistory,
    BuildLevel,
    BuildCost,
    BuildButton,
    BuildCheckbox,
    BuildMenu,
    BuildSave,
    BuildSubmit,
    BuildError,
    BuildPaint,
    WorkshopOpen(JobId),
    WorkshopClose(JobId),
    WorkshopTrash,
    WorkshopHighlight,
    WorkshopAdjust,
    WorkshopPause,
    WorkshopResume,
    UiSmallClick,
    UiFocus,
    UiMenuOpen,
    UiMenuClose,
    UiSubmenuSelect,
    UiPaperMenu,
    UiReroll,
    UiCancel,
    UiConfirm,
    PlaceStructure,
    UiEmbark,
    UiPause,
    UiResume,
    StoryWriting1,
    StoryWriting2,
    StoryWriting3,
    LoadingSuccess,
    Daybreak,
    Nightfall,
    Rooster,
    Owl,
    CombatFinished,
    BannerGrab,
    BannerBounce,
    JobsOpen,
    JobsClose,
    PromScrollOpen,
    PromStamp,
    PromSubmenu,
    DefendOpen,
    DefendClose,
    MineHit,
    ScaffoldWood,
    Pickup,
    DropWood,
    HealAura,
    TurretFire,
    TrapTrigger,
    BulletinAlert,
    BulletinRedAlert,
    BulletinRedAlertOff,
    BulletinCaravan,
    BulletinPopup,
    BulletinPageDown,
    BulletinPageUp,
    ImmigrationPositive,
    ImmigrationNegative,
    ImmigrationPass,
    ImmigrationFail,
    CityTierAchievement(u8),
    CityTierSuccess,
    ShopBuy,
    ShopSell,
    ShopNegative,
    CleaveSpin,
    GoblinAttack,
    SkeletonAttack,
    ZombieAttack,
}

// 基于 Symphonia 的流式 Ogg/Vorbis 声部（带线性重采样至 48kHz 立体声与无限循环）
struct OggVoice {
    bytes: Arc<[u8]>,
    looped: bool,
    gain: [f32; 2],
    format: Box<dyn FormatReader>,
    decoder: Box<dyn SymDecoder>,
    track_id: u32,
    channels: usize,
    sample_rate: u32,
    pcm: Vec<f32>,
    frame_pos: f64,
    prev_l: f32,
    prev_r: f32,
    finished: bool,
}

impl OggVoice {
    //探测音轨并创建解码器，循环时沿用同一份压缩数据。
    fn open_stream(
        bytes: &Arc<[u8]>,
    ) -> Result<(Box<dyn FormatReader>, Box<dyn SymDecoder>, u32, usize, u32), String> {
        let mss = MediaSourceStream::new(Box::new(Cursor::new(Arc::clone(bytes))), Default::default());
        let mut hint = Hint::new();
        hint.with_extension("ogg");
        let probed = symphonia::default::get_probe()
            .format(&hint, mss, &FormatOptions::default(), &MetadataOptions::default())
            .map_err(|e| format!("探测 Ogg 容器失败: {e}"))?;
        let track = probed
            .format
            .tracks()
            .iter()
            .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
            .ok_or_else(|| "Ogg 文件缺少有效音轨".to_string())?;
        let track_id = track.id;
        let channels = track.codec_params.channels.map(|c| c.count()).unwrap_or(2).max(1);
        let sample_rate = track.codec_params.sample_rate.unwrap_or(MIX_RATE).max(8_000);
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())
            .map_err(|e| format!("创建 Vorbis 解码器失败: {e}"))?;
        Ok((probed.format, decoder, track_id, channels, sample_rate))
    }

    //预读首包以取得实际采样率与声道数。
    fn new(bytes: Arc<[u8]>, looped: bool, gain: [f32; 2]) -> Result<Self, String> {
        let (format, decoder, track_id, channels, sample_rate) = Self::open_stream(&bytes)?;
        let mut voice = Self {
            bytes,
            looped,
            gain,
            format,
            decoder,
            track_id,
            channels,
            sample_rate,
            pcm: Vec::new(),
            frame_pos: 0.0,
            prev_l: 0.0,
            prev_r: 0.0,
            finished: false,
        };
        if !voice.refill() {
            return Err("Ogg 音轨无有效音频采样".to_string());
        }
        Ok(voice)
    }

    // 读取下一包非空 PCM（跳过 Vorbis 零样本引导包；循环模式到达曲末无缝重开）
    fn refill(&mut self) -> bool {
        let mut restarted = false;
        let mut err_streak = 0u8;
        loop {
            match self.format.next_packet() {
                Ok(packet) => {
                    if packet.track_id() != self.track_id {
                        continue;
                    }
                    match self.decoder.decode(&packet) {
                        Ok(decoded) => {
                            err_streak = 0;
                            if decoded.frames() == 0 {
                                continue;
                            }
                            let spec: SignalSpec = *decoded.spec();
                            self.channels = spec.channels.count().max(1);
                            self.sample_rate = spec.rate.max(8_000);
                            let mut buf = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
                            buf.copy_interleaved_ref(decoded);
                            if buf.samples().is_empty() {
                                continue;
                            }
                            self.pcm.clear();
                            self.pcm.extend_from_slice(buf.samples());
                            return true;
                        }
                        Err(SymError::DecodeError(_)) if err_streak < 8 => {
                            err_streak += 1;
                            continue;
                        }
                        Err(_) => {
                            self.finished = true;
                            return false;
                        }
                    }
                }
                Err(_) => {
                    if !self.looped || restarted {
                        self.finished = true;
                        return false;
                    }
                    restarted = true;
                    let Ok((format, decoder, track_id, channels, sample_rate)) =
                        Self::open_stream(&self.bytes)
                    else {
                        self.finished = true;
                        return false;
                    };
                    self.format = format;
                    self.decoder = decoder;
                    self.track_id = track_id;
                    self.channels = channels;
                    self.sample_rate = sample_rate;
                }
            }
        }
    }

    //返回实际写入的样本数，循环音效保留原录音中的静音间隔。
    fn mix_into(&mut self, out: &mut [f32; MIX_SAMPLES], volume: f32) -> usize {
        if self.finished {
            return 0;
        }
        let step = self.sample_rate as f64 / MIX_RATE as f64;
        let [left, right] = self.gain.map(|g| g * volume);
        for f in 0..MIX_FRAMES {
            let total_frames = self.pcm.len() / self.channels;
            let idx = self.frame_pos.floor() as usize;
            if idx >= total_frames {
                self.frame_pos -= total_frames as f64;
                if !self.refill() {
                    return f * 2;
                }
            }
            let total_frames = self.pcm.len() / self.channels;
            let idx = (self.frame_pos.floor() as usize).min(total_frames.saturating_sub(1));
            let frac = (self.frame_pos - idx as f64).clamp(0.0, 1.0) as f32;

            let base0 = idx * self.channels;
            let l0 = self.pcm[base0];
            let r0 = if self.channels >= 2 { self.pcm[base0 + 1] } else { l0 };
            let (l1, r1) = if idx + 1 < total_frames {
                let base1 = (idx + 1) * self.channels;
                let a = self.pcm[base1];
                let b = if self.channels >= 2 { self.pcm[base1 + 1] } else { a };
                (a, b)
            } else {
                (l0, r0)
            };

            let l = l0 + (l1 - l0) * frac;
            let r = r0 + (r1 - r0) * frac;
            self.prev_l = l;
            self.prev_r = r;

            out[f * 2] += l * left;
            out[f * 2 + 1] += r * right;
            self.frame_pos += step;
        }
        MIX_SAMPLES
    }
}

//持续声音与短音共用预解码的立体声采样。
struct PcmVoice {
    pcm: Arc<[f32]>,
    cursor: usize,
    end: usize,
    gain: [f32; 2],
}

impl PcmVoice {
    //声音开始后按音频采样率播放，游戏倍速不改变音高。
    fn new(pcm: Arc<[f32]>, gain: [f32; 2], duration: Option<f32>) -> Self {
        let samples = |seconds: f32| (seconds * MIX_RATE as f32).round() as usize * 2;
        let end = duration.map_or(pcm.len(), |s| pcm.len().min(samples(s)));
        Self { pcm, cursor: 0, end, gain }
    }

    //将短音效混入输出并在读完时交还声部。
    fn mix_into(&mut self, out: &mut [f32], master_gain: f32) -> bool {
        let left = self.gain[0] * master_gain;
        let right = self.gain[1] * master_gain;
        let frames = (out.len() / 2).min((self.end.saturating_sub(self.cursor)) / 2);
        for f in 0..frames {
            out[f * 2] += self.pcm[self.cursor + f * 2] * left;
            out[f * 2 + 1] += self.pcm[self.cursor + f * 2 + 1] * right;
        }
        self.cursor += frames * 2;
        self.cursor >= self.end
    }
}

// 一次性将短音效 Ogg 解码并重采样为 48kHz 交错立体声 PCM 缓存
fn decode_ogg_to_stereo_48k(bytes: &Arc<[u8]>) -> Result<Arc<[f32]>, String> {
    let mut voice = OggVoice::new(Arc::clone(bytes), false, [1.0, 1.0])?;
    let mut out = Vec::with_capacity(MIX_SAMPLES * 8);
    let mut chunk = [0.0f32; MIX_SAMPLES];
    while !voice.finished {
        chunk.fill(0.0);
        let len = voice.mix_into(&mut chunk, 1.0);
        out.extend_from_slice(&chunk[..len]);
    }
    if out.is_empty() {
        return Err("音效没有可解码的音频帧".to_owned());
    }
    Ok(Arc::from(out))
}

//压缩音频由主线程的媒体缓存持有，混音线程按同一地址共享解码结果。
fn cached_pcm(bytes: &Arc<[u8]>, cache: &mut HashMap<usize, Arc<[f32]>>) -> Option<Arc<[f32]>> {
    let key = Arc::as_ptr(bytes) as *const () as usize;
    if let Some(pcm) = cache.get(&key) {
        return Some(pcm.clone());
    }
    match decode_ogg_to_stereo_48k(bytes) {
        Ok(pcm) => {
            cache.insert(key, pcm.clone());
            Some(pcm)
        }
        Err(err) => {
            log::warn!("音效解码失败，原因是 {err}");
            None
        }
    }
}

//客户端提交曲表、场景声源和短音效，播放进度由混音线程维护。
enum MixerCmd {
    SetBgm(music::Playlist),
    SetAmbient(music::Playlist),
    SetSources(Vec<scene::Source>),
    AdvanceScene(f32),
    PauseSources,
    ClearSources,
    ReloadWorkSounds,
    PlaySfx(Shot),
    StopDoor(Option<u32>),
    PlayCombat(crate::combat_sound::CombatSound, [f32; 2]),
    SetVolumes {
        master: f32,
        music: f32,
        sfx: f32,
        muted: bool,
    },
    Shutdown,
}

#[cfg(windows)]
mod winmm {
    pub const WAVE_MAPPER: u32 = u32::MAX;
    pub const WAVE_FORMAT_PCM: u16 = 1;
    pub const CALLBACK_NULL: u32 = 0;
    pub const WHDR_DONE: u32 = 0x0000_0001;
    pub const MMSYSERR_NOERROR: u32 = 0;

    #[repr(C, packed)]
    pub struct WaveFormatEx {
        pub w_format_tag: u16,
        pub n_channels: u16,
        pub n_samples_per_sec: u32,
        pub n_avg_bytes_per_sec: u32,
        pub n_block_align: u16,
        pub w_bits_per_sample: u16,
        pub cb_size: u16,
    }

    #[repr(C)]
    pub struct WaveHdr {
        pub lp_data: *mut u8,
        pub dw_buffer_length: u32,
        pub dw_bytes_recorded: u32,
        pub dw_user: usize,
        pub dw_flags: u32,
        pub dw_loops: u32,
        pub lp_next: *mut WaveHdr,
        pub reserved: usize,
    }

    #[link(name = "winmm")]
    unsafe extern "system" {
        pub fn waveOutOpen(
            phwo: *mut isize,
            u_device_id: u32,
            pwfx: *const WaveFormatEx,
            dw_callback: usize,
            dw_instance: usize,
            fdw_open: u32,
        ) -> u32;
        pub fn waveOutPrepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutUnprepareHeader(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutWrite(hwo: isize, pwh: *mut WaveHdr, cbwh: u32) -> u32;
        pub fn waveOutReset(hwo: isize) -> u32;
        pub fn waveOutClose(hwo: isize) -> u32;
    }
}

#[cfg(windows)]
fn run_winmm_mixer_thread(
    rx: mpsc::Receiver<MixerCmd>,
    init_tx: mpsc::Sender<Result<(), String>>,
    frames_written: Arc<AtomicU64>,
    init_master: f32,
    init_music: f32,
    init_sfx: f32,
    init_muted: bool,
) {
    use winmm::*;

    let wfx = WaveFormatEx {
        w_format_tag: WAVE_FORMAT_PCM,
        n_channels: 2,
        n_samples_per_sec: MIX_RATE,
        n_avg_bytes_per_sec: MIX_RATE * 4,
        n_block_align: 4,
        w_bits_per_sample: 16,
        cb_size: 0,
    };

    let mut hwo: isize = 0;
    let open_res = unsafe { waveOutOpen(&mut hwo, WAVE_MAPPER, &wfx, 0, 0, CALLBACK_NULL) };
    if open_res != MMSYSERR_NOERROR {
        let _ = init_tx.send(Err(format!("WinMM waveOutOpen 失败 (错误码 {open_res})")));
        return;
    }

    // 分配 4 组固定堆地址的立体声 16-bit PCM 环形缓冲（~170ms 总缓冲，支持 100x 不爆音）
    let mut buffers: Vec<Box<[i16; MIX_SAMPLES]>> =
        (0..RING_BUFFERS).map(|_| Box::new([0i16; MIX_SAMPLES])).collect();
    let mut headers: Vec<Box<WaveHdr>> = buffers
        .iter_mut()
        .map(|buf| {
            Box::new(WaveHdr {
                lp_data: buf.as_mut_ptr() as *mut u8,
                dw_buffer_length: (MIX_SAMPLES * 2) as u32,
                dw_bytes_recorded: 0,
                dw_user: 0,
                dw_flags: 0,
                dw_loops: 0,
                lp_next: std::ptr::null_mut(),
                reserved: 0,
            })
        })
        .collect();

    let hdr_size = std::mem::size_of::<WaveHdr>() as u32;
    for hdr in &mut headers {
        let prep = unsafe { waveOutPrepareHeader(hwo, hdr.as_mut() as *mut WaveHdr, hdr_size) };
        if prep != MMSYSERR_NOERROR {
            unsafe {
                waveOutClose(hwo);
            }
            let _ = init_tx.send(Err(format!("WinMM waveOutPrepareHeader 失败 ({prep})")));
            return;
        }
    }
    let mut in_flight = [false; RING_BUFFERS];

    let _ = init_tx.send(Ok(()));

    let mut master = init_master;
    let mut music_vol = init_music;
    let mut sfx_vol = init_sfx;
    let mut muted = init_muted;
    let mut bgm = music::Channel::default();
    let mut ambient = music::Channel::default();
    let mut sources = scene::Sources::default();
    let mut pcm_cache: HashMap<usize, Arc<[f32]>> = HashMap::new();
    let mut sfx_voices = ShortSounds::default();
    let mut combat = crate::combat_sound::CombatBank::new(MIX_RATE);
    let mut mix_accum = [0.0f32; MIX_SAMPLES];
    'mixer: loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                MixerCmd::SetBgm(playlist) => bgm.switch(playlist),
                MixerCmd::SetAmbient(playlist) => ambient.switch(playlist),
                MixerCmd::SetSources(active) => sources.sync(active, &mut pcm_cache),
                MixerCmd::AdvanceScene(dt) => sfx_voices.advance(dt),
                MixerCmd::PauseSources => sources.pause(),
                MixerCmd::ClearSources => {
                    sources = scene::Sources::default();
                    sfx_voices.clear_world();
                    combat.clear();
                }
                MixerCmd::ReloadWorkSounds => {
                    sources.clear_work();
                    sfx_voices.clear_work();
                    //解码缓存使用压缩数据的地址，换包后旧地址可能被新音频复用。
                    pcm_cache.clear();
                }
                MixerCmd::PlayCombat(kind, gain) => combat.play(kind, gain, MAX_SFX_VOICES),
                MixerCmd::StopDoor(id) => sfx_voices.stop_door(id),
                MixerCmd::PlaySfx(shot) => sfx_voices.play(&mut pcm_cache, shot, sources.paused()),
                MixerCmd::SetVolumes {
                    master: m,
                    music: mu,
                    sfx: sf,
                    muted: mt,
                } => {
                    master = m;
                    music_vol = mu;
                    sfx_vol = sf;
                    muted = mt;
                }
                MixerCmd::Shutdown => break 'mixer,
            }
        }

        let mut wrote_any = false;
        for i in 0..RING_BUFFERS {
            if in_flight[i] {
                let flags = unsafe { std::ptr::read_volatile(&headers[i].dw_flags) };
                if (flags & WHDR_DONE) == 0 {
                    continue;
                }
                frames_written.fetch_add(MIX_FRAMES as u64, Ordering::Relaxed);
                in_flight[i] = false;
            }
            wrote_any = true;
            mix_accum.fill(0.0);

            //静音时继续推进播放位置，取消静音后不会重播已经过去的事件。
            let volume = if muted { 0.0 } else { master };
            let sv = volume * sfx_vol;
            bgm.mix(&mut mix_accum, volume * music_vol);
            ambient.mix(&mut mix_accum, sv);
            sources.mix(&mut mix_accum, sv);
            sfx_voices.mix(&mut mix_accum, sv, sources.paused());
            if !sources.paused() {
                combat.mix(&mut mix_accum, sv);
            }

            // 软限幅防削波失真并写入 16-bit 立体声 PCM
            let dst = buffers[i].as_mut();
            for (d, &s) in dst.iter_mut().zip(mix_accum.iter()) {
                let shaped = if s.abs() > 0.92 {
                    s.signum() * (0.92 + (s.abs() - 0.92).tanh() * 0.08)
                } else {
                    s
                };
                *d = (shaped.clamp(-1.0, 1.0) * 32767.0) as i16;
            }

            let wr = unsafe { waveOutWrite(hwo, headers[i].as_mut() as *mut WaveHdr, hdr_size) };
            if wr == MMSYSERR_NOERROR {
                in_flight[i] = true;
            }
        }

        if !wrote_any {
            thread::sleep(Duration::from_millis(5));
        }
    }

    unsafe {
        waveOutReset(hwo);
        for hdr in &mut headers {
            waveOutUnprepareHeader(hwo, hdr.as_mut() as *mut WaveHdr, hdr_size);
        }
        waveOutClose(hwo);
    }
}

//驱动连接期间单独保留应答与退出通道。
struct OpeningDevice {
    ready: mpsc::Receiver<Result<(), String>>,
    tx: mpsc::Sender<MixerCmd>,
    thread: JoinHandle<()>,
}

//设备就绪后才向混音线程提交场景和界面声音。
pub struct AudioEngine {
    opening: Option<OpeningDevice>,
    tx: Option<mpsc::Sender<MixerCmd>>,
    thread: Option<JoinHandle<()>>,
    frames_written: Arc<AtomicU64>,
    current_bgm: Option<BgmTrack>,
    current_ambient: Option<(&'static str, bool)>,
    pending_bgm: Option<music::PendingPlaylist>,
    pending_ambient: Option<music::PendingPlaylist>,
    festival_until: Option<Instant>,
    combat_ends_at: Option<Instant>,
    last_sync: Instant,
    last_hour: Option<u64>,
    pending_tier: Option<u8>,
    sound_constants: serde_json::Value,
    media: HashMap<String, Arc<[u8]>>,
    scene: scene::Scene,
    last_error: Option<String>,
    clips: HashMap<SfxKind, Vec<Arc<[u8]>>>,
    last_played: HashMap<(SfxKind, Option<(i32, i32)>), Instant>,
    pub muted: bool,
    pub master_volume: f32,
    pub music_volume: f32,
    pub sfx_volume: f32,
}

//同材质的铺墙、楼梯和铺地音效共用媒体数据。
fn load_build_sounds(assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
    clips: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>) {
    for mat in sh_assets::building_template::BuildMaterial::ALL {
        let kind = SfxKind::BuildSurface(mat);
        clips.remove(&kind);
        if let Some(path) = assets.resources.building_resource(mat).sound.as_deref()
            && let Some(clip) = read_clip(assets, media, path) {
            clips.insert(kind, vec![clip]);
        }
    }
}

impl AudioEngine {
    //施工和工坊共用新的媒体缓存，保留正在播放的音乐和环境声道。
    pub fn reload_work_sounds(&mut self, assets: &AssetDatabase) {
        let mut media = HashMap::new();
        load_build_sounds(assets, &mut media, &mut self.clips);
        self.scene.reload_work_tracks(assets, &mut media, &mut self.clips);
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::ReloadWorkSounds); }
    }
    //启动声音设备并建立本地资源索引。
    pub fn new(assets: &AssetDatabase, settings: &GameSettings) -> Self {
        let master = settings.master_volume.clamp(0.0, 1.0);
        let music = settings.music_volume.clamp(0.0, 1.0);
        let sfx = settings.sfx_volume.clamp(0.0, 1.0);
        let muted = settings.muted;
        let frames_written = Arc::new(AtomicU64::new(0));

        let mut opening = None;
        let mut last_error = None;

        #[cfg(windows)]
        {
            let (cmd_tx, cmd_rx) = mpsc::channel();
            let (init_tx, init_rx) = mpsc::channel();
            let fw = Arc::clone(&frames_written);
            match thread::Builder::new()
                .name("sh_audio_mixer".to_string())
                .spawn(move || {
                    run_winmm_mixer_thread(cmd_rx, init_tx, fw, master, music, sfx, muted);
                }) {
                Ok(handle) => opening = Some(OpeningDevice { ready: init_rx, tx: cmd_tx, thread: handle }),
                Err(err) => {
                    let msg = format!("创建音频混音线程失败: {err}");
                    log::error!("{msg}");
                    last_error = Some(msg);
                }
            }
        }

        let mut clips: HashMap<SfxKind, Vec<Arc<[u8]>>> = HashMap::new();
        let entries: &[(SfxKind, &[&str])] = &[
            (SfxKind::UiClick, &["stonehearth/data/sounds/ui/action/action_click.ogg"]),
            (SfxKind::UiHover, &["stonehearth:sounds:ui:action_hover"]),
            (SfxKind::BuildSelect, &["stonehearth:sounds:building_object_select"]),
            (SfxKind::BuildDrag, &["stonehearth:sounds:building_object_drag"]),
            (SfxKind::BuildRoad, &["stonehearth:sounds:building_road"]),
            (SfxKind::BuildRotate, &["stonehearth:sounds:building_rotate"]),
            (SfxKind::BuildHole, &["stonehearth:sounds:building_cut_hole"]),
            (SfxKind::BuildErase, &["stonehearth:sounds:building_erase"]),
            (SfxKind::BuildDecor, &["stonehearth:sounds:building_decor"]),
            (SfxKind::BuildWindow, &["stonehearth:sounds:building_window_door"]),
            (SfxKind::BuildMaterial, &["stonehearth:sounds:building_select_material"]),
            (SfxKind::BuildHistory, &["stonehearth:sounds:building_undo_redo"]),
            (SfxKind::BuildLevel, &["stonehearth:sounds:building_level_select"]),
            (SfxKind::BuildCost, &["stonehearth:sounds:building_cost_tab"]),
            (SfxKind::BuildButton, &["stonehearth:sounds:building_select_button"]),
            (SfxKind::BuildCheckbox, &["stonehearth:sounds:building_select_checkbox"]),
            (SfxKind::BuildMenu, &["stonehearth:sounds:building_select_menu"]),
            (SfxKind::BuildSave, &["stonehearth:sounds:building_select_save"]),
            (SfxKind::BuildSubmit, &["stonehearth:sounds:building_select_build"]),
            (SfxKind::BuildError, &["stonehearth:sounds:building_error_notify"]),
            (SfxKind::BuildPaint, &[
                "stonehearth:sounds:building_painting_01",
                "stonehearth:sounds:building_painting_02",
                "stonehearth:sounds:building_painting_03",
                "stonehearth:sounds:building_painting_04",
                "stonehearth:sounds:building_painting_05",
                "stonehearth:sounds:building_painting_06",
                "stonehearth:sounds:building_painting_07",
                "stonehearth:sounds:building_painting_08",
                "stonehearth:sounds:building_painting_09",
            ]),
            (SfxKind::WorkshopTrash, &["stonehearth:sounds:ui:carpenter_menu:trash"]),
            (SfxKind::WorkshopHighlight, &["stonehearth:sounds:ui:carpenter_menu:highlight"]),
            (SfxKind::WorkshopAdjust, &["stonehearth:sounds:ui:carpenter_menu:add_remove"]),
            (SfxKind::WorkshopPause, &["stonehearth:sounds:ui:carpenter_menu:closed"]),
            (SfxKind::WorkshopResume, &["stonehearth:sounds:ui:carpenter_menu:open"]),
            (SfxKind::UiSmallClick, &["stonehearth/data/sounds/ui/start_menu/ui_mm_small_click.ogg"]),
            (SfxKind::UiFocus, &["stonehearth/data/sounds/ui/start_menu/ui_focus.ogg"]),
            (SfxKind::UiMenuOpen, &["stonehearth/data/sounds/ui/start_menu/ui_wash_in.ogg"]),
            (SfxKind::UiMenuClose, &["stonehearth/data/sounds/ui/start_menu/ui_wash_out.ogg"]),
            (SfxKind::UiSubmenuSelect, &["stonehearth/data/sounds/ui/start_menu/ui_submenu_select.ogg"]),
            (SfxKind::UiPaperMenu, &["stonehearth/data/sounds/ui/start_menu/ui_paper_menu.ogg"]),
            (SfxKind::UiReroll, &["stonehearth/data/sounds/ui/start_menu/ui_reroll.ogg"]),
            (SfxKind::UiCancel, &["stonehearth/data/sounds/ui/start_menu/back_click.ogg"]),
            (SfxKind::UiConfirm, &["stonehearth:sounds:ui:carpenter_menu:confirm"]),
            (SfxKind::PlaceStructure, &["stonehearth:sounds:place_structure"]),
            (SfxKind::UiEmbark, &["stonehearth/data/sounds/ui/start_menu/ui_mm_embark.ogg"]),
            (SfxKind::UiPause, &["stonehearth/data/sounds/ui/start_menu/ui_mm_pause.ogg"]),
            (SfxKind::UiResume, &["stonehearth/data/sounds/ui/start_menu/ui_mm_resume.ogg"]),
            (SfxKind::StoryWriting1, &["stonehearth/data/sounds/ui/game_story_menu/ui_writing_01.ogg"]),
            (SfxKind::StoryWriting2, &["stonehearth/data/sounds/ui/game_story_menu/ui_writing_02.ogg"]),
            (SfxKind::StoryWriting3, &["stonehearth/data/sounds/ui/game_story_menu/ui_writing_03.ogg"]),
            (SfxKind::LoadingSuccess, &["stonehearth/data/sounds/ui/start_menu/ui_loading_screen_success.ogg"]),
            (SfxKind::Daybreak, &["stonehearth/data/music/daybreak_stinger_01.ogg"]),
            (SfxKind::Nightfall, &["stonehearth/data/music/nightfall_stinger_01.ogg"]),
            (
                SfxKind::Rooster,
                &[
                    "stonehearth/data/sounds/effects/sh_rooster_call_01.ogg",
                    "stonehearth/data/sounds/effects/sh_rooster_call_02.ogg",
                    "stonehearth/data/sounds/effects/sh_rooster_call_03.ogg",
                    "stonehearth/data/sounds/effects/sh_rooster_call_04.ogg",
                    "stonehearth/data/sounds/effects/sh_rooster_call_05.ogg",
                ],
            ),
            (SfxKind::Owl, &["stonehearth/data/sounds/effects/sh_owl_call.ogg"]),
            (SfxKind::CombatFinished, &["stonehearth/data/sounds/effects/sh_combat_finished.ogg"]),
            (
                SfxKind::Combat(crate::combat_sound::CombatSound::Swing),
                &[
                    "stonehearth/data/sounds/effects/sh_woodsword_forehand_01.ogg",
                    "stonehearth/data/sounds/effects/sh_woodsword_forehand_02.ogg",
                    "stonehearth/data/sounds/effects/sh_woodsword_backhand_01.ogg",
                    "stonehearth/data/sounds/effects/sh_woodsword_backhand_02.ogg",
                ],
            ),
            (
                SfxKind::Combat(crate::combat_sound::CombatSound::Heal),
                &[
                    "stonehearth/data/sounds/effects/sh_cleric_heal_01.ogg",
                    "stonehearth/data/sounds/effects/sh_cleric_heal_02.ogg",
                    "stonehearth/data/sounds/effects/sh_cleric_heal_03.ogg",
                ],
            ),
            (
                SfxKind::Combat(crate::combat_sound::CombatSound::Defeat),
                &["stonehearth/data/sounds/effects/sh_death_poof.ogg"],
            ),
            (
                SfxKind::Combat(crate::combat_sound::CombatSound::Cast),
                &[
                    "stonehearth/data/sounds/effects/sh_entling_mage_fire_01.ogg",
                    "stonehearth/data/sounds/effects/sh_entling_mage_fire_02.ogg",
                    "stonehearth/data/sounds/effects/sh_entling_mage_fire_03.ogg",
                ],
            ),
            (SfxKind::BannerGrab, &["stonehearth/data/sounds/effects/sh_banner_grab.ogg"]),
            (SfxKind::BannerBounce, &["stonehearth/data/sounds/effects/sh_banner_bounce_small.ogg"]),
            (SfxKind::JobsOpen, &["stonehearth/data/sounds/ui/start_menu/ui_jobs_open.ogg"]),
            (SfxKind::JobsClose, &["stonehearth/data/sounds/ui/start_menu/ui_jobs_close.ogg"]),
            (SfxKind::PromScrollOpen, &["stonehearth/data/sounds/ui/promotion_menu/ui_prom_scroll_open.ogg"]),
            (SfxKind::PromStamp, &["stonehearth/data/sounds/ui/promotion_menu/ui_prom_stamp.ogg"]),
            (SfxKind::PromSubmenu, &["stonehearth/data/sounds/ui/promotion_menu/ui_prom_submenu.ogg"]),
            (SfxKind::DefendOpen, &["stonehearth/data/sounds/ui/start_menu/ui_defend_open.ogg"]),
            (SfxKind::DefendClose, &["stonehearth/data/sounds/ui/start_menu/ui_defend_close.ogg"]),
            (
                SfxKind::MineHit,
                &[
                    "stonehearth/data/sounds/effects/sh_mine_01.ogg",
                    "stonehearth/data/sounds/effects/sh_mine_02.ogg",
                    "stonehearth/data/sounds/effects/sh_mine_03.ogg",
                ],
            ),
            (
                SfxKind::ScaffoldWood,
                &["stonehearth/data/sounds/effects/sfx_building_ladder_fence.ogg"],
            ),
            (SfxKind::Pickup, &["stonehearth/data/sounds/ui/start_menu/ui_harvest_pickup.ogg"]),
            (
                SfxKind::DropWood,
                &[
                    "stonehearth/data/sounds/effects/sh_drop_wood_01.ogg",
                    "stonehearth/data/sounds/effects/sh_drop_wood_02.ogg",
                ],
            ),
            (
                SfxKind::HealAura,
                &[
                    "stonehearth/data/sounds/effects/sh_cleric_heal_aura.ogg",
                    "stonehearth/data/sounds/effects/sh_cleric_heal_swirl.ogg",
                ],
            ),
            (SfxKind::TurretFire, &["stonehearth/data/sounds/effects/sh_turret_fire.ogg"]),
            (
                SfxKind::TrapTrigger,
                &[
                    "stonehearth/data/sounds/effects/sh_clamp_trap_trigger.ogg",
                    "stonehearth/data/sounds/effects/sh_clamp_trap_01.ogg",
                    "stonehearth/data/sounds/effects/sh_clamp_trap_02.ogg",
                ],
            ),
            (SfxKind::BulletinAlert, &["stonehearth/data/sounds/ui/scenarios/sh_ui_alert.ogg"]),
            (SfxKind::BulletinRedAlert, &["stonehearth/data/sounds/ui/scenarios/sh_ui_redalert.ogg"]),
            (SfxKind::BulletinRedAlertOff, &["stonehearth/data/sounds/ui/scenarios/sh_ui_redalert_off.ogg"]),
            (SfxKind::BulletinCaravan, &["stonehearth/data/sounds/ui/scenarios/sh_ui_caravan.ogg"]),
            (SfxKind::BulletinPopup, &["stonehearth/data/sounds/ui/start_menu/ui_popup_menu.ogg"]),
            (SfxKind::BulletinPageDown, &["stonehearth/data/sounds/ui/start_menu/ui_page_down.ogg"]),
            (SfxKind::BulletinPageUp, &["stonehearth/data/sounds/ui/start_menu/ui_page_up.ogg"]),
            (SfxKind::ImmigrationPositive, &["stonehearth/data/sounds/ui/immigration_menu/sh_ui_immigration_positive.ogg"]),
            (SfxKind::ImmigrationNegative, &["stonehearth/data/sounds/ui/immigration_menu/sh_ui_immigration_negative.ogg"]),
            (SfxKind::ImmigrationPass, &["stonehearth/data/sounds/ui/immigration_menu/sh_ui_immigration_pass.ogg"]),
            (SfxKind::ImmigrationFail, &["stonehearth/data/sounds/ui/immigration_menu/sh_ui_immigration_fail.ogg"]),
            (SfxKind::CityTierSuccess, &["stonehearth/data/sounds/ui/city_tier_menu/ui_city_tier_level_2_success.ogg"]),
            (SfxKind::ShopBuy, &["stonehearth/data/sounds/ui/start_menu/ui_shop_buy.ogg"]),
            (SfxKind::ShopSell, &["stonehearth/data/sounds/ui/start_menu/ui_shop_sell.ogg"]),
            (SfxKind::ShopNegative, &["stonehearth/data/sounds/ui/start_menu/ui_shop_negative.ogg"]),
            (
                SfxKind::CleaveSpin,
                &[
                    "stonehearth/data/sounds/effects/sh_woodsword_spin_01.ogg",
                    "stonehearth/data/sounds/effects/sh_woodsword_spin_02.ogg",
                ],
            ),
            (
                SfxKind::GoblinAttack,
                &[
                    "stonehearth/data/sounds/effects/sh_goblin_attack_01.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_02.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_03.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_04.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_05.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_06.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_07.ogg",
                    "stonehearth/data/sounds/effects/sh_goblin_attack_08.ogg",
                ],
            ),
            (
                SfxKind::SkeletonAttack,
                &[
                    "stonehearth/data/sounds/effects/sh_skeleton_attack_01.ogg",
                    "stonehearth/data/sounds/effects/sh_skeleton_attack_02.ogg",
                    "stonehearth/data/sounds/effects/sh_skeleton_attack_03.ogg",
                    "stonehearth/data/sounds/effects/sh_skeleton_attack_04.ogg",
                ],
            ),
            (
                SfxKind::ZombieAttack,
                &[
                    "stonehearth/data/sounds/effects/sh_zombie_attack_01.ogg",
                    "stonehearth/data/sounds/effects/sh_zombie_attack_02.ogg",
                    "stonehearth/data/sounds/effects/sh_zombie_boss_attack_01.ogg",
                    "stonehearth/data/sounds/effects/sh_zombie_boss_attack_02.ogg",
                ],
            ),
        ];

        let mut media = HashMap::new();
        load_build_sounds(assets, &mut media, &mut clips);
        for &(kind, paths) in entries {
            let variants = paths.iter().filter_map(|path| read_clip(assets, &mut media, path)).collect::<Vec<_>>();
            if !variants.is_empty() {
                clips.insert(kind, variants);
            }
        }
        let sound_constants = assets.registry.load_merged_json(&assets.vfs, "stonehearth:data:sound_constants")
            .unwrap_or_else(|err| {
                log::error!("无法加载原版声音配置，配乐和环境声不可用，原因是 {err}");
                serde_json::Value::Null
            });
        let scene = scene::Scene::new(assets, &mut media, &mut clips);

        let mut engine = Self {
            opening,
            tx: None,
            thread: None,
            frames_written,
            current_bgm: None,
            current_ambient: None,
            pending_bgm: None,
            pending_ambient: None,
            festival_until: None,
            combat_ends_at: None,
            last_sync: Instant::now() - Duration::from_secs(1),
            last_hour: None,
            pending_tier: None,
            sound_constants,
            media,
            scene,
            last_error,
            clips,
            last_played: HashMap::new(),
            muted,
            master_volume: master,
            music_volume: music,
            sfx_volume: sfx,
        };
        engine.poll_device(assets, false);
        engine
    }

    //等待驱动回报实际结果，连接较慢时仍允许菜单和世界正常加载。
    pub fn poll_device(&mut self, assets: &AssetDatabase, in_world: bool) {
        if self.pending_bgm.is_some() || self.pending_ambient.is_some() { self.poll_music(); }
        let Some(device) = self.opening.take() else { return };
        let result = match device.ready.try_recv() {
            Ok(result) => result,
            Err(mpsc::TryRecvError::Empty) => {
                self.opening = Some(device);
                return;
            }
            Err(mpsc::TryRecvError::Disconnected) => Err("混音线程在音频设备就绪前退出".to_string()),
        };
        if let Err(msg) = result {
            log::error!("{msg}");
            self.last_error = Some(msg);
            return;
        }
        self.tx = Some(device.tx);
        self.thread = Some(device.thread);
        self.push_volumes();
        if !in_world {
            self.set_bgm_track(BgmTrack::Title, assets);
        }
        log::info!("WinMM WAVE_MAPPER 48kHz 立体声音频混音线程已启动");
    }

    //把音量与静音设置一次同步到混音线程。
    pub fn apply_settings(&mut self, settings: &GameSettings) {
        self.muted = settings.muted;
        self.master_volume = settings.master_volume.clamp(0.0, 1.0);
        self.music_volume = settings.music_volume.clamp(0.0, 1.0);
        self.sfx_volume = settings.sfx_volume.clamp(0.0, 1.0);
        self.push_volumes();
    }

    //显示当前曲表及设备播放进度。
    pub fn current_bgm_label(&self) -> String {
        if self.opening.is_some() {
            return "正在连接音频设备".to_string();
        }
        if let Some(err) = &self.last_error {
            return format!("音频异常: {err}");
        }
        let secs = self.frames_written.load(Ordering::Relaxed) / MIX_RATE as u64;
        let name = self
            .current_bgm
            .map(|t| t.label())
            .unwrap_or_else(|| "静音".to_string());
        if self.muted {
            format!("{name} [已静音]")
        } else {
            format!("{name} · WinMM ({secs}s)")
        }
    }

    //将用户设置传给混音线程。
    fn push_volumes(&self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(MixerCmd::SetVolumes {
                master: self.master_volume,
                music: self.music_volume,
                sfx: self.sfx_volume,
                muted: self.muted,
            });
        }
    }

    //界面反馈不受镜头位置影响，逐条成就使用原版各分支共用的通过提示音。
    pub fn play_ui(&mut self, kind: SfxKind) {
        let cooldown = if matches!(kind, SfxKind::BuildPaint | SfxKind::BuildDrag) { 0.0 } else { 0.04 };
        self.play_internal(kind, [0.72; 2], cooldown, None, Scope::Ui);
    }

    //将单次模拟事件分发到界面或场景声道。
    pub fn handle_sim_event(&mut self, event: SimEvent, listener_pos: Vec3, listener_right: Vec3) {
        let (kind, pos, base_vol, cooldown) = match event {
            SimEvent::ModWorkFinished { .. } | SimEvent::HarvestHit { .. } => return,
            SimEvent::HarvestComplete { pos, kind, berry_sound } => {
                let cue = match kind {
                    HarvestKind::OakTree(_) | HarvestKind::Flora { tree: true, .. } => Cue::TreeFall,
                    HarvestKind::Boulder(_) | HarvestKind::EvilRoot | HarvestKind::Bramble(_) => return,
                    _ if berry_sound => Cue::HarvestBerry,
                    _ => Cue::HarvestPlant,
                };
                return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
            }
            SimEvent::ItemPickedUp { pos } => (SfxKind::Pickup, pos, 0.48, 0.14),
            SimEvent::ItemDelivered { animated: true, .. } => return,
            SimEvent::ItemDelivered { pos, .. } => (SfxKind::DropWood, pos, 0.56, 0.14),
            SimEvent::TerrainDug { pos } => (SfxKind::MineHit, pos, 0.80, 0.08),
            SimEvent::FarmHoeSwing { pos, race, .. } => {
                let cue = Cue::Hoe(crate::model_cache::CitizenRigKind::hoe_index(race));
                return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
            }
            //采收结算时沿用植物采摘声，清理枯株和中途取消都不会触发。
            SimEvent::FarmCropHarvested { pos, .. } => return self.scene.trigger(Cue::HarvestPlant, pos, 0.0, self.tx.as_ref()),
            SimEvent::BuildHammerHit { pos, at, .. } => return self.scene.hammer_hit(pos, at, self.tx.as_ref()),
            SimEvent::GoblinWork { pos, .. } => return self.scene.trigger(Cue::Animal("monster/goblins/goblin", "work"), pos, 0.0, self.tx.as_ref()),
            SimEvent::ScaffoldChanged { pos } => (SfxKind::ScaffoldWood, pos, 0.60, 0.11),
            SimEvent::FurnitureBuilt { pos, .. } | SimEvent::SummonStonePlaced { pos } =>
                return self.scene.trigger(Cue::PlaceItem, pos, 0.0, self.tx.as_ref()),
            SimEvent::BuildingCompleted { .. } | SimEvent::BuildingDebris { .. } | SimEvent::CitizenEmote { .. } | SimEvent::Teleported { .. } => return,
            SimEvent::BuildingCelebration { pos } => {
                self.scene.trigger(Cue::BuildingCelebration, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::BuildingDemolished { pos, .. } => {
                self.scene.trigger(Cue::BuildingDemolition, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::ShelfSale { pos } => {
                self.scene.trigger(Cue::ShelfSale, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::TravelerDeparted { .. } | SimEvent::GoblinDeparted { .. } => return,
            SimEvent::SupportRemoved { pos } | SimEvent::ObjectDestroyed { pos } => {
                self.scene.trigger(Cue::SupportRemoved, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::CitizenLevelUp { pos, .. } | SimEvent::CitizenPromoted { pos, .. } => {
                self.scene.trigger(Cue::LevelUp, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::GearEquipped { kind, pos, .. } => {
                if let Some(&cue) = self.scene.equip_cues.get(&kind) {
                    self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
                }
                return;
            }
            SimEvent::ItemCrafted { pos, .. } => return self.scene.trigger(Cue::ItemCreated, pos, 0.0, self.tx.as_ref()),
            SimEvent::GizmoAction { kind, pos, .. } => return self.scene.trigger(Cue::Gizmo(kind), pos, 0.0, self.tx.as_ref()),
            SimEvent::TrapperWork { pos, armed } => {
                if !armed { self.scene.trigger(Cue::Snared, pos, 0.0, self.tx.as_ref()); }
                return self.scene.trigger(Cue::TrapperWork(armed), pos, 0.0, self.tx.as_ref());
            }
            SimEvent::TrapHarvest { pos } => return self.scene.trigger(Cue::TrapHarvest, pos, 0.0, self.tx.as_ref()),
            SimEvent::TerrainPatchSpawn { .. } | SimEvent::AnimalRenewed { .. }
            | SimEvent::GolemUndeployed { .. } => return,
            SimEvent::TonicUsed { pos, .. } => (SfxKind::HealAura, pos, 0.85, 0.25),
            SimEvent::TownAlertToggled { active, .. } => {
                //对齐原版 stonehearth_client.js：城镇警报使用 scenarios:redalert / redalert_off。
                self.play_ui(if active {
                    SfxKind::BulletinRedAlert
                } else {
                    SfxKind::BulletinRedAlertOff
                });
                return;
            }
            SimEvent::DayPhaseChanged { .. } => return,
            SimEvent::CryptGuards { pos } => return self.scene.trigger(Cue::CryptGuards, pos, 0.0, self.tx.as_ref()),
            SimEvent::UndeadDissolve { .. } => return,
            SimEvent::DragonDeparture { pos } => return self.scene.trigger(Cue::DragonDeparture, pos, 0.0, self.tx.as_ref()),
            SimEvent::JackoTransformed { .. } | SimEvent::Waterfall { .. }
            | SimEvent::FlightStart { .. } | SimEvent::FlightTurn { .. } | SimEvent::FlightEnd { .. } => return,
            SimEvent::JackoSwipe { pos, sound } => return self.scene.trigger(Cue::MonsterMelee(sound), pos, 0.0, self.tx.as_ref()),
            SimEvent::StoryPetArrived { pos } => return self.scene.trigger(Cue::StoryPetArrived, pos, 0.0, self.tx.as_ref()),
            SimEvent::CitizenDispatch { pos } => {
                self.scene.trigger(Cue::Dispatch, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::HearthBlessed { pos } =>
                return self.scene.trigger(Cue::HearthBlessing, pos, 0.0, self.tx.as_ref()),
            SimEvent::TitanWardPulse { pos, kind, hit } =>
                return self.scene.trigger(Cue::Ward(kind, hit), pos, 0.0, self.tx.as_ref()),
            SimEvent::TentacleClose { pos } => return self.scene.trigger(Cue::TentacleClose, pos, 0.0, self.tx.as_ref()),
            SimEvent::TentacleDeath { pos, vanished } => {
                let cue = if vanished { Cue::TentacleVanish } else { Cue::TentacleDeath };
                return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
            }
            SimEvent::TitanRelic { pos, slayer } => return self.scene.trigger(Cue::TitanRelic(slayer), pos, 0.0, self.tx.as_ref()),
            SimEvent::VictoryFireworks { .. } | SimEvent::TitanDissolved { .. } => return,
            SimEvent::LightningStrike { pos, corrupted, alternate, .. } => {
                //雷声与同一束闪电共享触发事件。
                let cue = if corrupted { Cue::CorruptLightning(alternate) } else { Cue::Lightning };
                self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::MedicineUsed { .. } => return,
            //亡灵感染只有粒子轨道，受击声由本次命中的事件播放。
            SimEvent::UndeadInfection { .. } => return,
            SimEvent::ClericHealed { pos, aura, .. } => {
                let cue = if aura { Cue::ClericPulseTarget } else { Cue::ClericHealed };
                return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
            }
            SimEvent::EnemyHealed { pos, .. } => return self.scene.trigger(Cue::ClericHealed, pos, 0.0, self.tx.as_ref()),
            SimEvent::ClericPulse { pos } => return self.scene.trigger(Cue::ClericPulse, pos, 0.0, self.tx.as_ref()),
            SimEvent::Combat(effect) | SimEvent::FlightImpact { effect, .. } => {
                use crate::combat_sound::CombatSound::*;
                use sh_sim::CombatEffect;
                let (sfx, gain) = match effect {
                    CombatEffect::Attack { ranged: false, .. } => (SfxKind::Combat(Swing), 0.80),
                    //居民出手声随单发、速射与双发动作各自的音轨播放。
                    CombatEffect::Attack { ranged: true, .. } => return,
                    CombatEffect::MonsterAttack { kind, .. } => match kind {
                        MonsterKind::GoblinRaider
                        | MonsterKind::OgoSkullbonker
                        | MonsterKind::GoblinGuard
                        | MonsterKind::GoblinMarauder
                        | MonsterKind::GoblinWorker
                        | MonsterKind::GoblinThief
                        | MonsterKind::GoblinChieftain
                        | MonsterKind::GoblinWolfTrainer
                        | MonsterKind::GoblinNinjaThief
                        | MonsterKind::GoblinBannerman => (SfxKind::GoblinAttack, 0.82),
                        MonsterKind::Skeleton | MonsterKind::SkeletonGiant | MonsterKind::Wight => {
                            (SfxKind::SkeletonAttack, 0.80)
                        }
                        MonsterKind::Zombie => (SfxKind::ZombieAttack, 0.80),
                        //这些物种由动作音轨发声，无音轨的招式保持安静。
                        MonsterKind::Wolf | MonsterKind::GoblinWolf | MonsterKind::KoboldWolf
                        | MonsterKind::Cougar | MonsterKind::Jacko | MonsterKind::GoblinWarMammoth
                        | MonsterKind::Alligator | MonsterKind::AlligatorBonehide | MonsterKind::CorruptZilla
                        | MonsterKind::Boar | MonsterKind::Ostrich | MonsterKind::DuckDuck
                        | MonsterKind::Entling | MonsterKind::Ent | MonsterKind::StoneGolem | MonsterKind::MimicChest
                        | MonsterKind::CorruptBeetle | MonsterKind::CorruptWolf
                        | MonsterKind::Mountain | MonsterKind::OgreDestroyer | MonsterKind::OgreTank
                        | MonsterKind::LittleStoneGolem | MonsterKind::WolfSkeleton | MonsterKind::Zilla
                        | MonsterKind::CorruptHearthling
                        | MonsterKind::KoboldArcher
                        | MonsterKind::KoboldThief
                        | MonsterKind::Necromancer
                        | MonsterKind::EntlingMage => return,
                        MonsterKind::TitanGary => return self.scene.trigger(Cue::TitanCast, effect.origin(), 0.0, self.tx.as_ref()),
                        MonsterKind::BuildingTentacle | MonsterKind::SnaringTentacle => {
                            self.scene.trigger(Cue::TentacleSpawn, effect.origin(), 0.0, self.tx.as_ref());
                            if kind == MonsterKind::SnaringTentacle {
                                self.scene.trigger(Cue::TentacleSnare, effect.origin(), 0.0, self.tx.as_ref());
                            }
                            return;
                        }
                        MonsterKind::OrcBrute
                        | MonsterKind::OrcFootman | MonsterKind::OrcWorker
                        | MonsterKind::OrcKnight
                        | MonsterKind::OrcCleric
                        | MonsterKind::OrcThief
                        | MonsterKind::OrcWarchief => (SfxKind::Combat(Swing), 0.84),
                    },
                    CombatEffect::Cast { .. } => (SfxKind::Combat(Cast), 0.74),
                    CombatEffect::Impact { pos } | CombatEffect::SurfaceImpact { pos } | CombatEffect::SlowHit { pos } =>
                        return self.scene.trigger(Cue::HitSpark, pos, 0.0, self.tx.as_ref()),
                    //防御和战吼使用动作自带的音轨，接触帧不重复播放。
                    CombatEffect::Block { .. }
                    | CombatEffect::Parry { .. }
                    | CombatEffect::TauntShout { .. }
                    | CombatEffect::Dodge { .. } => return,
                    CombatEffect::Cleave { .. } => (SfxKind::CleaveSpin, 0.94),
                    CombatEffect::FireHit { pos } => {
                        //点燃是附着在目标上的额外效果，命中火花本身仍有声音。
                        self.scene.trigger(Cue::HitSpark, pos, 0.0, self.tx.as_ref());
                        return self.scene.trigger(Cue::FireHit, pos, 0.0, self.tx.as_ref());
                    }
                    CombatEffect::Heal { .. } => (SfxKind::Combat(Heal), 0.68),
                    CombatEffect::TurretFire { .. } => (SfxKind::TurretFire, 0.84),
                    CombatEffect::TrapTrigger { .. } => (SfxKind::TrapTrigger, 0.86),
                    CombatEffect::Defeat { pos, .. } => {
                        if let Some(cue) = self.scene.death_cue(pos) {
                            return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
                        }
                        (SfxKind::Combat(Defeat), 0.80)
                    }
                };
                (sfx, effect.origin(), gain, 0.04)
            }
            SimEvent::SignalPing { pos, .. } => (SfxKind::BannerGrab, pos, 0.85, 0.25),
            //升阶弹窗按成就展示顺序播放每一条提示及最后的号角。
            SimEvent::TownTierUp { .. } => return,
            SimEvent::BannerPlaced { .. } => {
                self.play_ui(SfxKind::BannerGrab);
                return;
            }
            SimEvent::QuestAccepted { .. } => {
                //原版接取委托由对话选项的 action_click 触发，不再额外叠放木工确认音。
                return;
            }
            SimEvent::QuestCompleted { is_epic, .. } => {
                if is_epic {
                    self.festival_until = Some(Instant::now() + Duration::from_secs(20));
                } else {
                    self.play_ui(SfxKind::ImmigrationPass);
                }
                return;
            }
            SimEvent::QuestFailed { .. } => {
                self.play_ui(SfxKind::BulletinAlert);
                return;
            }
            SimEvent::ShopTraded { bought, success, .. } => {
                self.play_ui(if !success { SfxKind::ShopNegative } else if bought { SfxKind::ShopBuy } else { SfxKind::ShopSell });
                return;
            }
            SimEvent::TitanSummoned { pos, slayer } => {
                self.scene.trigger(Cue::TitanSummon(slayer), pos, 0.0, self.tx.as_ref());
                return;
            }
            SimEvent::ChatReceived => {
                self.play_ui(SfxKind::UiSmallClick);
                return;
            }
            SimEvent::StockpileCreated { .. }
            | SimEvent::FarmCreated { .. }
            | SimEvent::FarmChangeRejected { .. }
            | SimEvent::CropSeedUsed { .. }
            | SimEvent::TownTonicResult { .. }
            | SimEvent::AnimalZoneCreated { .. }
            | SimEvent::FarmSoilTilled { .. }
            | SimEvent::FarmCropPlanted { .. }
            | SimEvent::FarmCropGrown { .. }
            | SimEvent::BuildingPlaced { .. }
            | SimEvent::SeasonChanged { .. }
            | SimEvent::WeatherChanged { .. } => return,
        };

        let dist = pos.distance(listener_pos);
        if dist > 110.0 {
            return;
        }
        let atten = (1.0 - (dist / 110.0)).powf(1.6).clamp(0.08, 1.0);
        let pan = 0.78 * ((pos - listener_pos).dot(listener_right) / dist.max(12.0)).clamp(-1.0, 1.0);
        let gain = base_vol * atten;
        let cell = ((pos.x / 4.0).floor() as i32, (pos.z / 4.0).floor() as i32);
        self.play_internal(kind, [gain * (1.0 - pan).sqrt(), gain * (1.0 + pan).sqrt()], cooldown, Some(cell), Scope::World);
    }

    //只对同一小片区域的重复事件限频，远处音效不占用近处动作的冷却。
    fn play_internal(&mut self, kind: SfxKind, gain: [f32; 2], cooldown_sec: f32, cell: Option<(i32, i32)>, scope: Scope) {
        if self.muted || self.master_volume <= 0.001 || self.sfx_volume <= 0.001 {
            return;
        }
        let Some(tx) = &self.tx else { return; };
        let now = Instant::now();
        if let Some(&prev) = self.last_played.get(&(kind, cell))
            && now.duration_since(prev).as_secs_f32() < cooldown_sec
        {
            return;
        }
        let sample = match kind {
            SfxKind::CityTierAchievement(_) => SfxKind::ImmigrationPass,
            _ => kind,
        };
        let cmd = if let Some(variants) = self.clips.get(&sample) {
            let index = choose_index(variants.len());
            //原版按正在播放的音轨计数，九个刷漆采样各自允许两路，拖动声只播一路。
            let limit = match kind {
                SfxKind::BuildPaint => Some((Cue::BuildPaint(index), 2)),
                SfxKind::BuildDrag => Some((Cue::BuildDrag, 1)),
                _ => None,
            };
            MixerCmd::PlaySfx(Shot {
                bytes: variants[index].clone(), gain, delay: 0.0, duration: None, limit, door: None, scope,
            })
        } else if let SfxKind::Combat(sound) = kind {
            MixerCmd::PlayCombat(sound, gain)
        } else {
            return;
        };
        let _ = tx.send(cmd);
        self.last_played.insert((kind, cell), now);
    }
}

impl Drop for AudioEngine {
    //仍在打开的驱动可能长时间不返回，预先排入退出命令。
    fn drop(&mut self) {
        if let Some(device) = self.opening.take() {
            let _ = device.tx.send(MixerCmd::Shutdown);
        }
        if let Some(tx) = self.tx.take() {
            let _ = tx.send(MixerCmd::Shutdown);
        }
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}
