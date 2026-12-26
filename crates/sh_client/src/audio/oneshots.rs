use std::collections::HashMap;
use std::sync::Arc;

use glam::Vec3;
use super::{Cue, MAX_SFX_VOICES, PcmVoice, cached_pcm};

//短音所属的界面或场景作用域。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Scope {
    Ui,
    Mount,
    World,
    Work,
}

//短音保留世界坐标，转动镜头或推迟播放时按最新听点确定左右声道。
#[derive(Clone, Copy)]
pub(super) enum Origin {
    Effect { pos: Vec3, volume: f32, radius: f32, falloff: f32 },
    Event { pos: Vec3, volume: f32 },
}

impl Origin {
    //效果沿用各音层的距离参数，普通事件在听距外静音。
    pub(super) fn gain(self, listener: Vec3, right: Vec3) -> [f32; 2] {
        let pos = match self { Self::Effect { pos, .. } | Self::Event { pos, .. } => pos };
        let delta = pos - listener;
        let d = delta.length();
        let gain = match self {
            Self::Effect { volume, radius, falloff, .. } => volume * radius / (radius + falloff * (d - radius).max(0.0)),
            Self::Event { volume, .. } => volume * (1.0 - d / 110.0).max(0.0).powf(1.6),
        };
        let pan = 0.78 * (delta.dot(right) / d.max(12.0)).clamp(-1.0, 1.0);
        [gain * (1.0 - pan).sqrt(), gain * (1.0 + pan).sqrt()]
    }
}

//一次性声音的采样、播放时点和并发限制。
pub(super) struct Shot {
    pub bytes: Arc<[u8]>,
    pub gain: [f32; 2],
    pub origin: Option<Origin>,
    pub delay: f32,
    pub duration: Option<f32>,
    pub limit: Option<(Cue, usize)>,
    pub door: Option<u32>,
    pub scope: Scope,
}

//只有短音需要记录门和同类并发数。
struct ScopedVoice {
    scope: Scope,
    voice: PcmVoice,
    origin: Option<Origin>,
    target: [f32; 2],
    delay: f32,
    cue: Option<Cue>,
    door: Option<u32>,
}

//WinMM混音线程使用的短音播放器。
#[derive(Default)]
pub(super) struct ShortSounds {
    voices: Vec<ScopedVoice>,
    tails: Vec<ScopedVoice>,
}

//正在播放的短音退出并发计数后，保留最后几毫秒的淡出。
fn release(tails: &mut Vec<ScopedVoice>, mut entry: ScopedVoice) {
    if entry.voice.started() {
        entry.voice.release();
        tails.push(entry);
    }
}

impl ShortSounds {
    //按限流与声道预算加入新的短音。
    pub(super) fn play(
        &mut self,
        cache: &mut HashMap<usize, Arc<[f32]>>,
        shot: Shot,
        paused: bool,
    ) {
        let Shot { bytes, gain, origin, delay, duration, limit, door, scope } = shot;
        if let Some((cue, cap)) = limit
            && self.voices.iter().filter(|v| v.cue == Some(cue)).count() >= cap {
            return;
        }

        //暂停时界面与场景使用独立预算，正常播放时共用总声道上限。
        let in_budget = |entry: &ScopedVoice| !paused || (entry.scope == Scope::Ui) == (scope == Scope::Ui);
        let replace_index = if self.voices.len() >= MAX_SFX_VOICES
            && (!paused || self.voices.iter().filter(|v| in_budget(v)).count() >= MAX_SFX_VOICES) {
            //过载时优先舍弃最轻的声音，同音量下替换最早的一路。
            let level = |g: [f32; 2]| g[0].max(g[1]);
            let Some((quietest, entry)) = self
                .voices
                .iter()
                .enumerate()
                .filter(|(_, v)| in_budget(v))
                .min_by(|(_, a), (_, b)| level(a.target).total_cmp(&level(b.target)))
            else {
                return;
            };
            if level(entry.target) > level(gain) {
                return;
            }
            Some(quietest)
        } else {
            None
        };

        let Some(pcm) = cached_pcm(&bytes, cache) else {
            return;
        };
        if let Some(index) = replace_index {
            release(&mut self.tails, self.voices.remove(index));
        }

        let voice = PcmVoice::new(pcm, gain, duration);
        self.voices.push(ScopedVoice { scope, voice, origin, target: gain, delay, cue: limit.map(|(cue, _)| cue), door });
    }

    //已开播的短音由混音器平滑过渡，尚未开播的直接取最新声像。
    pub(super) fn set_listener(&mut self, pos: Vec3, right: Vec3) {
        for entry in &mut self.voices {
            if let Some(origin) = entry.origin {
                entry.target = origin.gain(pos, right);
                if !entry.voice.started() { entry.voice.gain = entry.target; }
            }
        }
    }

    //只用画面实际推进的模拟秒数扣除开播前的延迟。
    pub(super) fn advance(&mut self, dt: f32) {
        for entry in &mut self.voices {
            if entry.delay > 0.0 {
                entry.delay -= dt;
            }
        }
    }

    //骑乘和界面由实时输入驱动，暂停模拟期间也要消费声音。
    pub(super) fn mix(&mut self, ui: &mut [f32], world: &mut [f32], ambient: &mut [f32], run_world: bool) {
        for voices in [&mut self.voices, &mut self.tails] {
            voices.retain_mut(|entry| {
                if entry.delay > 1e-4 { return true; }
                let out = match entry.scope {
                    Scope::Ui => &mut *ui,
                    Scope::Mount => &mut *ambient,
                    _ if run_world => &mut *world,
                    _ => return true,
                };
                !entry.voice.mix_into(out, entry.target, false)
            });
        }
    }

    //停止指定门或全部门的短音。
    pub(super) fn stop_door(&mut self, id: Option<u32>) {
        for entry in self.voices.extract_if(.., |e| e.door.is_some() && (id.is_none() || e.door == id)) {
            release(&mut self.tails, entry);
        }
    }

    //清空场景短音并仅保留界面短音。
    pub(super) fn clear_world(&mut self) {
        self.voices.retain(|entry| entry.scope == Scope::Ui);
        self.tails.retain(|entry| entry.scope == Scope::Ui);
    }

    //换包时清掉依赖工地、工作台和门定义的旧声轨。
    pub(super) fn clear_work(&mut self) {
        for entry in self.voices.extract_if(.., |e| e.scope == Scope::Work) {
            release(&mut self.tails, entry);
        }
    }
}
