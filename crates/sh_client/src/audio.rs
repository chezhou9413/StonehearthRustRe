use sh_assets::i18n as lang;
use std::collections::{HashMap, hash_map::RandomState};
use std::hash::BuildHasher;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, mpsc};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use glam::Vec3;
use sh_assets::AssetDatabase;
use sh_sim::{HarvestKind, JobId, MonsterKind, SimEvent};

use crate::settings::GameSettings;
use self::effects::Cue;
use self::ogg::OggVoice;
use self::oneshots::{Origin, Scope, ShortSounds, Shot};

mod effects;
mod music;
mod ogg;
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
//短音首尾保留短包络，单位为交错立体声样本。
const ATTACK: usize = MIX_RATE as usize * 2 / 1000;
const RELEASE: usize = ATTACK * 5;

//按资源别名解析原版和模组媒体，多个声部共用压缩数据。
fn read_clip(
    assets: &AssetDatabase,
    media: &mut HashMap<String, Arc<[u8]>>,
    uri: &str,
) -> Option<Arc<[u8]>> {
    let path = match assets.registry.resolve_uri(uri, "") {
        Ok(path) => path,
        Err(err) => {
            log::warn!("{}", lang::trf("client.audio.could_parse_audio_s_because", &[format_args!("{uri}"), format_args!("{err}")]));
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
            log::warn!("{}", lang::trf("client.audio.could_read_audio_s_because", &[format_args!("{path}"), format_args!("{err}")]));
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
    Mount(u8, u8),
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
    BannerGrab,
    BannerBounce,
    JobsOpen,
    JobsClose,
    PromScrollOpen,
    PromStamp,
    PromSubmenu,
    DefendOpen,
    DefendClose,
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

    //保留已响起的尾音，未开播的声音可以立即撤销。
    fn release(&mut self) {
        self.end = self.end.min(self.cursor + RELEASE);
    }

    //循环音在末尾与开头短暂重叠，短音即使被动作时长截短也平滑收尾。
    fn mix_into(&mut self, out: &mut [f32], target: [f32; 2], looped: bool) -> bool {
        let delta = [0, 1].map(|ch| (target[ch] - self.gain[ch]) / (out.len() / 2) as f32);
        let overlap = if looped { RELEASE.min(self.end / 4 * 2) } else { 0 };
        for frame in out.chunks_exact_mut(2) {
            if self.cursor >= self.end {
                if !looped || self.end == 0 { return true; }
                self.cursor = overlap;
            }
            let left = self.end - self.cursor;
            let attack = self.cursor.min(ATTACK) as f32 / ATTACK as f32;
            let release = if looped { 1.0 } else { (left - 2).min(RELEASE) as f32 / RELEASE as f32 };
            for ch in 0..2 {
                let mut sample = self.pcm[self.cursor + ch];
                if left <= overlap {
                    let next = self.pcm[overlap - left + ch];
                    sample += (next - sample) * ((overlap - left) as f32 / overlap as f32);
                }
                self.gain[ch] += delta[ch];
                frame[ch] += sample * self.gain[ch] * attack.min(release);
            }
            self.cursor += 2;
        }
        self.gain = target;
        !looped && self.cursor >= self.end
    }
}

//按实际帧数缓存短音，不在末尾补齐混音块。
fn decode_ogg_to_stereo_48k(bytes: &Arc<[u8]>) -> Result<Arc<[f32]>, String> {
    let mut voice = OggVoice::new(Arc::clone(bytes))?;
    let mut out = Vec::with_capacity(MIX_SAMPLES * 8);
    let mut chunk = [0.0f32; MIX_SAMPLES];
    loop {
        let frames = voice.read(&mut chunk);
        out.extend_from_slice(&chunk[..frames * 2]);
        if frames < MIX_FRAMES { break; }
    }
    if out.is_empty() {
        return Err(lang::tr("client.audio.sound_decodeable_audio_frame").to_owned());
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
            log::warn!("{}", lang::trf("client.audio.sound_decoding_failed_because", &[format_args!("{err}")]));
            None
        }
    }
}

//客户端提交曲表、场景声源和短音效，播放进度由混音线程维护。
enum MixerCmd {
    SetBgm(music::Playlist),
    SetAmbient(music::Playlist),
    SetSources(Vec<scene::Source>),
    Listener(Vec3, Vec3),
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
        sfx: [f32; 2],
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
    init_sfx: [f32; 2],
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
        let _ = init_tx.send(Err(lang::trf("client.audio.winmm_waveoutopen_failed_microcode", &[format_args!("{open_res}")])));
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
            let _ = init_tx.send(Err(lang::trf("client.audio.winmm_wave_outprepareheader_failed", &[format_args!("{prep}")])));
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
    let mut music_buf = [0.0; MIX_SAMPLES];
    let mut ui_buf = [0.0; MIX_SAMPLES];
    let mut ambient_buf = [0.0; MIX_SAMPLES];
    let mut world_buf = [0.0; MIX_SAMPLES];
    let mut levels = [0.0f32; 4];
    'mixer: loop {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                MixerCmd::SetBgm(playlist) => bgm.switch(playlist),
                MixerCmd::SetAmbient(playlist) => ambient.switch(playlist),
                MixerCmd::SetSources(active) => sources.sync(active, &mut pcm_cache),
                MixerCmd::Listener(pos, right) => {
                    sfx_voices.set_listener(pos, right);
                    sources.set_listener(pos, right);
                }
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
            music_buf.fill(0.0);
            ui_buf.fill(0.0);
            ambient_buf.fill(0.0);
            world_buf.fill(0.0);

            //暂停只淡出场景，静音时仍按原速推进所有未暂停的音轨。
            let volume = if muted { 0.0 } else { master };
            //环境底声跟随地图音量，暂停时保留环境与界面反馈。
            let [ui, world] = sfx_vol.map(|v| volume * v);
            let target = [volume * music_vol, ui, if sources.paused() { 0.0 } else { world }, world];
            let run_world = !sources.paused() || levels[2] > 0.0;
            bgm.mix(&mut music_buf);
            ambient.mix(&mut ambient_buf);
            sfx_voices.mix(&mut ui_buf, &mut world_buf, run_world);
            if run_world {
                sources.mix(&mut world_buf);
                combat.mix(&mut world_buf, 1.0);
            }

            //音量和暂停切换在一个混音块内渐变，合并声道后统一软限幅。
            let dst = buffers[i].as_mut();
            let delta = [0, 1, 2, 3].map(|bus| (target[bus] - levels[bus]) / MIX_FRAMES as f32);
            for (f, frame) in dst.chunks_exact_mut(2).enumerate() {
                for bus in 0..levels.len() { levels[bus] += delta[bus]; }
                for ch in 0..2 {
                    let j = f * 2 + ch;
                    let s = music_buf[j] * levels[0] + ui_buf[j] * levels[1]
                        + world_buf[j] * levels[2] + ambient_buf[j] * levels[3];
                    let shaped = if s.abs() > 0.92 {
                        s.signum() * (0.92 + (s.abs() - 0.92).tanh() * 0.08)
                    } else { s };
                    frame[ch] = (shaped.clamp(-1.0, 1.0) * 32767.0) as i16;
                }
            }
            levels = target;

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
    soundtrack: crate::settings::Soundtrack,
    current_ambient: Option<(String, bool)>,
    pending_bgm: Option<music::PendingPlaylist>,
    pending_ambient: Option<music::PendingPlaylist>,
    combat_ends_at: Option<Instant>,
    last_sync: Instant,
    last_hour: Option<u64>,
    pending_tier: Option<u8>,
    sound_constants: serde_json::Value,
    stingers: score::Stingers,
    media: HashMap<String, Arc<[u8]>>,
    scene: scene::Scene,
    last_error: Option<String>,
    clips: HashMap<SfxKind, Vec<Arc<[u8]>>>,
    last_played: HashMap<(SfxKind, Option<(i32, i32)>), Instant>,
    pub muted: bool,
    pub master_volume: f32,
    pub music_volume: f32,
    sfx_volume: [f32; 2],
}

//启动、预览和恢复设置时共用界面与地图两路音效增益。
fn effect_levels(settings: &GameSettings) -> [f32; 2] {
    let total = settings.sfx_volume.clamp(0.0, 1.0);
    [settings.ui_volume, settings.world_volume].map(|v| total * v.clamp(0.0, 1.0))
}

//同材质的铺墙、楼梯和铺地音效共用媒体数据。
fn load_build_sounds(assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
    clips: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>) {
    for mat in assets.resources.building_materials() {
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
        let sfx = effect_levels(settings);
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
                    let msg = lang::trf("client.audio.failed_create_audio_mixer_thread", &[format_args!("{err}")]);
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
        for b in &assets.resources.biomes {
            if let Some(m) = &b.mount {
                for (i, path) in m.sounds.iter().enumerate() {
                    if let Some(bytes) = read_clip(assets,&mut media,path) {
                        clips.insert(SfxKind::Mount(b.kind.slot,i as u8),vec![bytes]);
                    }
                }
            }
        }
        let mut sound_constants = assets.registry.load_merged_json(&assets.vfs, "stonehearth:data:sound_constants")
            .unwrap_or_else(|err| {
                log::error!("{}", lang::trf("client.audio.could_load_original_sound_configuration", &[format_args!("{err}")]));
                serde_json::Value::Null
            });
        let options = &assets.resources.encounters.alterations.options;
        if options.iter().any(|a| a.music.is_some()) {
            sound_constants["music"]["instruments"] = serde_json::Value::Array(options.iter().map(|a| {
                a.music.as_ref().map_or(serde_json::Value::Null, |m| serde_json::json!({"track":m.tracks, "volume":m.volume}))
            }).collect());
        }
        let stingers = score::Stingers::load(assets, &mut media, &sound_constants);
        let scene = scene::Scene::new(assets, &mut media, &mut clips);

        let mut engine = Self {
            opening,
            tx: None,
            thread: None,
            frames_written,
            current_bgm: None,
            soundtrack: settings.soundtrack_override,
            current_ambient: None,
            pending_bgm: None,
            pending_ambient: None,
            combat_ends_at: None,
            last_sync: Instant::now() - Duration::from_secs(1),
            last_hour: None,
            pending_tier: None,
            sound_constants,
            stingers,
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
            Err(mpsc::TryRecvError::Disconnected) => Err(lang::tr("client.audio.mixer_thread_exits_before_audio").to_string()),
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
        log::info!("{}", lang::tr("client.audio.winmm_wave_maper_khz_stereo"));
    }

    //把音量与静音设置一次同步到混音线程。
    pub fn apply_settings(&mut self, settings: &GameSettings) {
        self.soundtrack = settings.soundtrack_override;
        self.muted = settings.muted;
        self.master_volume = settings.master_volume.clamp(0.0, 1.0);
        self.music_volume = settings.music_volume.clamp(0.0, 1.0);
        self.sfx_volume = effect_levels(settings);
        self.push_volumes();
    }

    //显示当前曲表及设备播放进度。
    pub fn current_bgm_label(&self) -> String {
        if self.opening.is_some() {
            return lang::tr("client.audio.connecting_audio_devices").to_string();
        }
        if let Some(err) = &self.last_error {
            return lang::trf("client.audio.audio_abnormal", &[format_args!("{err}")]);
        }
        let secs = self.frames_written.load(Ordering::Relaxed) / MIX_RATE as u64;
        let name = self
            .current_bgm
            .map(|t| t.label())
            .unwrap_or_else(|| lang::tr("client.audio.mute").to_string());
        if self.muted {
            lang::trf("client.audio.muted", &[format_args!("{name}")])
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

    //界面反馈不受镜头位置影响，逐条成就使用各分支共用的通过提示音。
    pub fn play_ui(&mut self, kind: SfxKind) {
        let cooldown = if matches!(kind, SfxKind::BuildPaint | SfxKind::BuildDrag) { 0.0 } else { 0.04 };
        self.play_internal(kind, 0.72, cooldown, None, Scope::Ui);
    }

    //骑手近耳声随漫步时间推进，风声以短包络重叠衔接。
    pub(crate) fn play_mount(&mut self, biome: u8, cue: u8, volume: f32) {
        self.play_internal(SfxKind::Mount(biome,cue),volume,if cue == 2 { 0.72 } else { 0.25 },None,Scope::World);
    }

    //将单次模拟事件分发到界面或场景声道。
    pub fn handle_sim_event(&mut self, event: SimEvent) {
        let (kind, pos, base_vol, cooldown) = match event {
            SimEvent::ModWorkFinished { .. } | SimEvent::HarvestHit { .. } => return,
            SimEvent::HarvestComplete { pos, kind, berry_sound, .. } => {
                let cue = match kind {
                    HarvestKind::OakTree(_) | HarvestKind::Flora { tree: true, .. } => Cue::TreeFall,
                    HarvestKind::Boulder { .. } | HarvestKind::EvilRoot | HarvestKind::Bramble(_) => return,
                    _ if berry_sound => Cue::HarvestBerry,
                    _ => Cue::HarvestPlant,
                };
                return self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
            }
            SimEvent::ItemPickedUp { pos } => (SfxKind::Pickup, pos, 0.48, 0.14),
            SimEvent::ItemDelivered { animated: true, .. } => return,
            SimEvent::ItemDelivered { pos, .. } => (SfxKind::DropWood, pos, 0.56, 0.14),
            SimEvent::TerrainDug { .. } => return,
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
            SimEvent::ConditionEffect { pos, effect } =>
                return self.scene.trigger(Cue::Symptom(effect), pos, 0.0, self.tx.as_ref()),
            SimEvent::TonicUsed { pos, kind } if kind == sh_assets::vanilla::tonics::TonicKind::Purify as u8 =>
                return self.scene.trigger(Cue::Purify, pos, 0.0, self.tx.as_ref()),
            SimEvent::TonicUsed { pos, .. } => (SfxKind::HealAura, pos, 0.85, 0.25),
            SimEvent::TownAlertToggled { active, .. } => {
                //城镇警报的开启和解除分别播放不同音效。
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
            SimEvent::StoryArrival { pos } => return self.scene.trigger(Cue::StoryArrival, pos, 0.0, self.tx.as_ref()),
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
            SimEvent::TownUpgradeEffect { pos, effect } =>
                return self.scene.trigger(Cue::TownUpgrade(effect), pos, 0.0, self.tx.as_ref()),
            SimEvent::MarketStall { pos, effect } =>
                return self.scene.trigger(Cue::MarketStall(effect), pos, 0.0, self.tx.as_ref()),
            SimEvent::AlterEffect { pos, effect } =>
                return self.scene.trigger(Cue::Alter(effect), pos, 0.0, self.tx.as_ref()),
            SimEvent::BannerPlaced { .. } => {
                self.play_ui(SfxKind::BannerGrab);
                return;
            }
            SimEvent::QuestAccepted { .. } => {
                //接取委托由对话选项的 action_click 触发，不再额外叠放木工确认音。
                return;
            }
            SimEvent::QuestCompleted { is_epic, .. } => {
                if !is_epic {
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
            | SimEvent::FarmWaterChanged { .. }
            | SimEvent::FarmCropGrown { .. }
            | SimEvent::BuildingPlaced { .. }
            | SimEvent::SeasonChanged { .. }
            | SimEvent::WeatherChanged { .. } => return,
        };

        self.play_internal(kind, base_vol, cooldown, Some(pos), Scope::World);
    }

    //只对同一小片区域的重复事件限频，远处音效不占用近处动作的冷却。
    fn play_internal(&mut self, kind: SfxKind, volume: f32, cooldown_sec: f32, pos: Option<Vec3>, scope: Scope) {
        if self.muted || self.master_volume <= 0.001 || self.sfx_volume[usize::from(scope != Scope::Ui)] <= 0.001 {
            return;
        }
        let Some(tx) = &self.tx else { return; };
        let origin = pos.map(|pos| Origin::Event { pos, volume });
        let gain = origin.map_or([volume; 2], |origin| self.scene.gain(origin));
        if gain[0].max(gain[1]) < 0.01 { return; }
        let cell = pos.map(|p| ((p.x / 4.0).floor() as i32, (p.z / 4.0).floor() as i32));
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
            //按正在播放的音轨计数，九个刷漆采样各自允许两路，拖动声只播一路。
            let limit = match kind {
                SfxKind::BuildPaint => Some((Cue::BuildPaint(index), 2)),
                SfxKind::BuildDrag => Some((Cue::BuildDrag, 1)),
                _ => None,
            };
            MixerCmd::PlaySfx(Shot {
                bytes: variants[index].clone(), gain, origin, delay: 0.0, duration: None, limit, door: None, scope,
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
