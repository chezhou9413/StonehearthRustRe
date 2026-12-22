use sh_assets::i18n as lang;
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, mpsc};

use serde_json::Value;
use sh_assets::AssetDatabase;

use super::{MIX_RATE, MIX_SAMPLES, OggVoice, choose_index};

//曲表的一段可以是单独的开场、循环主题或播完后重新选曲的候选列表。
struct Track {
    clips: Vec<Arc<[u8]>>,
    repeat_list: bool,
    looped: bool,
    volume: f32,
    fade_ms: u64,
    previous: Option<usize>,
}

//音乐与天气环境声各有一个播放队列。
#[derive(Default)]
pub(super) struct Playlist {
    tracks: VecDeque<Track>,
    fade_ms: u64,
}

impl Playlist {
    //用空曲名配合淡入时长表示将当前声道渐弱到静音。
    pub(super) fn silence(fade_ms: u64) -> Self {
        Self { tracks: VecDeque::new(), fade_ms }
    }
}

//保持曲目原序。切换场景时丢弃旧接收端，迟到的曲目不会覆盖新曲表。
pub(super) struct PendingPlaylist {
    tracks: Vec<(Track, Vec<String>)>,
    loading: Option<mpsc::Receiver<Vec<(String, Arc<[u8]>)>>>,
    fade_ms: u64,
}

impl PendingPlaylist {
    //主线程只选曲和解析模组覆盖，首次遇到的压缩音轨在后台读取。
    pub(super) fn prepare(
        assets: &AssetDatabase,
        media: &HashMap<String, Arc<[u8]>>,
        info: &Value,
        default_fade_ms: u64,
    ) -> Result<Self, String> {
        let entries = info["playlist"].as_array().map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(info));
        let mut tracks = Vec::new();
        let mut missing = Vec::new();
        for entry in entries {
            let fade_ms = entry["fade_in"].as_u64().unwrap_or(default_fade_ms);
            let looped = entry["loop"].as_bool().unwrap_or(false);
            let track = &entry["track"];
            let uris = match track {
                Value::String(uri) if uri.is_empty() => return Ok(Self { tracks: Vec::new(), loading: None, fade_ms }),
                Value::String(uri) => vec![uri.as_str()],
                Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
                _ => return Err(lang::tr("client.audio.track_field_missing").to_owned()),
            };
            if uris.is_empty() {
                return Err(lang::tr("client.audio.optional_tracks_list").to_owned());
            }
            //循环主题只用一首，避免同时解压其余数个天气或战斗音轨。
            let chosen = if looped { std::slice::from_ref(&uris[choose_index(uris.len())]) } else { &uris[..] };
            let mut paths = Vec::with_capacity(chosen.len());
            for uri in chosen {
                match assets.registry.resolve_uri(uri, "") {
                    Ok(path) => {
                        if !media.contains_key(&path) && !missing.contains(&path) { missing.push(path.clone()); }
                        paths.push(path);
                    }
                    Err(err) => log::warn!("{}", lang::trf("client.audio.could_parse_audio_s_because", &[format_args!("{uri}"), format_args!("{err}")])),
                }
            }
            if paths.is_empty() { return Err(lang::trf("client.audio.unable_parse_chart", &[format_args!("{uris:?}")])); }
            tracks.push((Track {
                clips: Vec::with_capacity(paths.len()),
                repeat_list: track.is_array() && !looped,
                looped,
                volume: entry["volume"].as_f64().unwrap_or(100.0) as f32 * 0.01,
                fade_ms,
                previous: None,
            }, paths));
        }
        let fade_ms = tracks.first().ok_or(lang::tr("client.audio.playlist_empty"))?.0.fade_ms;
        let loading = if missing.is_empty() { None } else {
            let (tx, rx) = mpsc::channel();
            let vfs = Arc::clone(&assets.vfs);
            rayon::spawn(move || {
                let clips = missing.into_iter().filter_map(|path| match vfs.read_bytes(&path) {
                    Ok(bytes) => Some((path, Arc::from(bytes))),
                    Err(err) => {
                        log::warn!("{}", lang::trf("client.audio.could_read_audio_s_because", &[format_args!("{path}"), format_args!("{err}")]));
                        None
                    }
                }).collect();
                let _ = tx.send(clips);
            });
            Some(rx)
        };
        Ok(Self { tracks, loading, fade_ms })
    }

    //全数就绪后一次性切换，读盘期间混音线程继续播放原曲。
    pub(super) fn poll(&mut self, media: &mut HashMap<String, Arc<[u8]>>) -> Option<Result<Playlist, String>> {
        if let Some(rx) = &self.loading {
            match rx.try_recv() {
                Ok(clips) => media.extend(clips),
                Err(mpsc::TryRecvError::Empty) => return None,
                Err(mpsc::TryRecvError::Disconnected) => return Some(Err(lang::tr("client.audio.track_read_thread_exited").into())),
            }
        }
        let mut playlist = Playlist::silence(self.fade_ms);
        for (mut track, paths) in self.tracks.drain(..) {
            track.clips.extend(paths.iter().filter_map(|path| media.get(path).cloned()));
            if track.clips.is_empty() { return Some(Err(lang::trf("client.audio.unable_read_track", &[format_args!("{paths:?}")]))); }
            playlist.tracks.push_back(track);
        }
        Some(Ok(playlist))
    }
}

//以输出采样帧为单位计时，切换曲表时从当前功率开始淡出。
struct Playing {
    voice: OggVoice,
    volume: f32,
    looped: bool,
    elapsed: u64,
    power: f64,
    step: f64,
    fade_left: u64,
}

//配置以毫秒为单位，允许作者指定立即切换。
fn fade_frames(ms: u64) -> u64 {
    ms.saturating_mul(u64::from(MIX_RATE)) / 1000
}

impl Playing {
    //每个立体声帧共用同一增益，避免按混音块调整音量产生阶梯。
    fn mix(&mut self, out: &mut [f32]) -> usize {
        let mut buffer = [0.0; MIX_SAMPLES];
        let frames = self.voice.read(&mut buffer[..out.len()]);
        for (frame, pair) in out.chunks_exact_mut(2).take(frames).zip(buffer.chunks_exact(2)) {
            if self.fade_left > 0 {
                self.power = (self.power + self.step).clamp(0.0, 1.0);
                self.fade_left -= 1;
            }
            let gain = self.volume * (self.power as f32).sqrt();
            frame[0] += pair[0] * gain;
            frame[1] += pair[1] * gain;
        }
        self.elapsed += frames as u64;
        frames
    }
}

//频繁切换天气或进出战斗时，尚未淡完的声音各自保留到静音。
#[derive(Default)]
pub(super) struct Channel {
    playlist: Playlist,
    current: Option<Playing>,
    fading: Vec<Playing>,
}

impl Channel {
    //替换后续曲目，正在播放的音轨交给新曲表的过渡时长处理。
    pub(super) fn switch(&mut self, playlist: Playlist) {
        let frames = fade_frames(playlist.fade_ms);
        if frames == 0 { self.fading.clear(); }
        self.playlist = playlist;
        self.transition(frames);
    }

    //先准备下一段，解码失败时让当前音轨自然播完。
    fn transition(&mut self, frames: u64) {
        let next = if let Some(track) = self.playlist.tracks.front_mut() {
            let n = track.clips.len();
            let index = match track.previous {
                Some(last) if n > 1 => (last + 1 + choose_index(n - 1)) % n,
                _ => choose_index(n),
            };
            track.previous = Some(index);
            let voice = match super::ogg::open(track.clips[index].clone()) {
                Ok(voice) => voice,
                Err(err) => {
                    log::error!("{}", lang::trf("client.audio.playplay_environmental_acoustic_decode_failed", &[format_args!("{err}")]));
                    self.playlist.tracks.clear();
                    return;
                }
            };
            let playing = Playing {
                voice, volume: track.volume, looped: track.looped, elapsed: 0,
                power: if frames == 0 { 1.0 } else { 0.0 },
                step: 1.0 / frames.max(1) as f64, fade_left: frames,
            };
            if !track.looped && !track.repeat_list {
                self.playlist.tracks.pop_front();
            }
            Some(playing)
        } else { None };

        if frames > 0 {
            for old in &mut self.fading {
                old.fade_left = old.fade_left.min(frames);
                old.step = -old.power / old.fade_left as f64;
            }
            if let Some(mut old) = self.current.take().filter(|v| v.power > 0.0) {
                old.fade_left = frames;
                old.step = -old.power / frames as f64;
                self.fading.push(old);
            }
        }
        self.current = next;
    }

    //城镇换曲和战斗前奏按下一段的淡入时间交接，同一段循环只平滑首尾几毫秒。
    fn overlap(&self) -> Option<(u64, u64)> {
        let now = self.current.as_ref()?;
        let total = now.voice.frames?;
        let next = self.playlist.tracks.front()?;
        let duration = if now.looped { 5 } else { next.fade_ms };
        let overlap = fade_frames(duration).min(total / 2);
        (overlap > 0).then_some(((total - overlap).saturating_sub(now.elapsed), overlap))
    }

    //在同一块内按交接点切片，未标注长度的音轨也能从最后一个有效采样紧接下一段。
    pub(super) fn mix(&mut self, out: &mut [f32; MIX_SAMPLES]) {
        let mut samples = &mut out[..];
        while !samples.is_empty() {
            let mut count = samples.len() / 2;
            if let Some((until, overlap)) = self.overlap() {
                if until == 0 {
                    self.transition(overlap);
                    continue;
                }
                count = count.min(until as usize);
            }
            let written = self.current.as_mut().map_or(count, |v| v.mix(&mut samples[..count * 2]));
            let (mixed, rest) = samples.split_at_mut(written * 2);
            self.fading.retain_mut(|old| {
                let n = written.min(old.fade_left as usize);
                old.mix(&mut mixed[..n * 2]) == n && old.fade_left > 0
            });
            if written < count {
                self.current = None;
                self.transition(0);
            }
            samples = rest;
        }
    }
}
