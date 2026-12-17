use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use serde_json::Value;
use sh_assets::AssetDatabase;

use super::{MIX_FRAMES, MIX_RATE, MIX_SAMPLES, OggVoice, choose_index, read_clip};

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
    //原版用空曲名配合淡入时长表示将当前声道渐弱到静音。
    pub(super) fn silence(fade_ms: u64) -> Self {
        Self { tracks: VecDeque::new(), fade_ms }
    }

    //解析声音配置中的普通曲表和战斗开场队列。
    pub(super) fn load(
        assets: &AssetDatabase,
        media: &mut HashMap<String, Arc<[u8]>>,
        info: &Value,
        default_fade_ms: u64,
    ) -> Result<Self, String> {
        let entries = info["playlist"].as_array().map(Vec::as_slice)
            .unwrap_or_else(|| std::slice::from_ref(info));
        let mut tracks = VecDeque::new();
        for entry in entries {
            let fade_ms = entry["fade_in"].as_u64().unwrap_or(default_fade_ms);
            let looped = entry["loop"].as_bool().unwrap_or(false);
            let track = &entry["track"];
            let uris = match track {
                Value::String(uri) if uri.is_empty() => return Ok(Self::silence(fade_ms)),
                Value::String(uri) => vec![uri.as_str()],
                Value::Array(list) => list.iter().filter_map(Value::as_str).collect(),
                _ => return Err("曲表缺少有效的 track 字段".to_owned()),
            };
            if uris.is_empty() {
                return Err("曲表没有可选曲目".to_owned());
            }
            //循环主题只用一首，避免同时解压其余数个天气或战斗音轨。
            let clips: Vec<_> = if looped {
                let uri = uris[choose_index(uris.len())];
                read_clip(assets, media, uri).into_iter().collect()
            } else {
                uris.iter().filter_map(|uri| read_clip(assets, media, uri)).collect()
            };
            if clips.is_empty() {
                return Err(format!("无法读取曲表 {uris:?}"));
            }
            tracks.push_back(Track {
                clips,
                repeat_list: track.is_array() && !looped,
                looped,
                volume: entry["volume"].as_f64().unwrap_or(100.0) as f32 * 0.01,
                fade_ms,
                previous: None,
            });
        }
        let fade_ms = tracks.front().ok_or("播放队列为空")?.fade_ms;
        Ok(Self { tracks, fade_ms })
    }
}

//保留切换前的实际音量，短时间连续切换时也能从当前位置淡出。
struct Playing {
    voice: OggVoice,
    fade: f32,
    step: f32,
}

//将原版的毫秒时长换算为每个混音块需要推进的比例。
fn fade_step(ms: u64) -> f32 {
    (MIX_FRAMES as f32 * 1000.0 / (MIX_RATE as f32 * ms.max(1) as f32)).min(1.0)
}

//在混音线程中跟踪当前与淡出中的音轨，不依赖游戏帧率。
#[derive(Default)]
pub(super) struct Channel {
    playlist: Playlist,
    current: Option<Playing>,
    fading: Option<Playing>,
}

impl Channel {
    //进入新的场景时撤销旧队列，避免脱战后接着播放战斗主题。
    pub(super) fn switch(&mut self, playlist: Playlist) {
        if let Some(mut old) = self.current.take() {
            old.step = fade_step(playlist.fade_ms);
            self.fading = Some(old);
        }
        self.playlist = playlist;
        self.start_next();
    }

    //单曲按队列顺序播完，城镇列表每次结束重新选取，尽量避开上一首。
    fn start_next(&mut self) {
        let Some(track) = self.playlist.tracks.front_mut() else { return };
        let n = track.clips.len();
        let index = match track.previous {
            Some(last) if n > 1 => (last + 1 + choose_index(n - 1)) % n,
            _ => choose_index(n),
        };
        track.previous = Some(index);
        let clip = track.clips[index].clone();
        match OggVoice::new(clip, track.looped, [track.volume; 2]) {
            Ok(voice) => {
                self.current = Some(Playing { voice, fade: 0.0, step: fade_step(track.fade_ms) });
                if !track.repeat_list {
                    self.playlist.tracks.pop_front();
                }
            }
            Err(err) => {
                log::error!("配乐或环境声解码失败，原因是 {err}");
                self.playlist.tracks.clear();
            }
        }
    }

    //按每段独立音量做等功率交叉淡化，开场自然结束后再启动循环段。
    pub(super) fn mix(&mut self, out: &mut [f32; MIX_SAMPLES], volume: f32) {
        if let Some(old) = &mut self.fading {
            old.fade = (old.fade - old.step).max(0.0);
            old.voice.mix_into(out, volume * old.fade.sqrt());
            if old.fade == 0.0 || old.voice.finished {
                self.fading = None;
            }
        }
        if let Some(now) = &mut self.current {
            now.fade = (now.fade + now.step).min(1.0);
            now.voice.mix_into(out, volume * now.fade.sqrt());
            if now.voice.finished {
                self.current = None;
                self.start_next();
            }
        }
    }
}
