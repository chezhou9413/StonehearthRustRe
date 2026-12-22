//! 音频解码、重采样与混音，音源选择和分组由应用决定。
use std::sync::Arc;

mod ogg;
pub use ogg::{DecodeError, OggVoice};
#[cfg(windows)]
pub mod output;
#[cfg(not(windows))]
#[path = "desktop.rs"]
pub mod output;

pub const MIX_RATE: u32 = 48_000;
pub const MIX_FRAMES: usize = 512;
pub const MIX_SAMPLES: usize = MIX_FRAMES * 2;
const ATTACK: usize = MIX_RATE as usize * 2 / 1000;
const RELEASE: usize = ATTACK * 5;

//持续声音与短音共用预解码的立体声采样。
pub struct PcmVoice {
    pcm: Arc<[f32]>,
    cursor: usize,
    end: usize,
    pub gain: [f32; 2],
}

impl PcmVoice {
    //声音开始后按音频采样率播放，游戏倍速不改变音高。
    pub fn new(pcm: Arc<[f32]>, gain: [f32; 2], duration: Option<f32>) -> Self {
        assert!(pcm.len().is_multiple_of(2), "立体声音频需要成对的采样");
        let samples = |seconds: f32| (seconds * MIX_RATE as f32).round() as usize * 2;
        let end = duration.map_or(pcm.len(), |s| pcm.len().min(samples(s)));
        Self { pcm, cursor: 0, end, gain }
    }

    //播放进度用于取消尚未起声的动作。
    pub fn started(&self) -> bool {
        self.cursor != 0
    }

    //保留已响起的尾音，未开播的声音可以立即撤销。
    pub fn release(&mut self) {
        self.end = self.end.min(self.cursor + RELEASE);
    }

    //循环音在末尾与开头短暂重叠，短音即使被动作时长截短也平滑收尾。
    pub fn mix_into(&mut self, out: &mut [f32], target: [f32; 2], looped: bool) -> bool {
        let delta = [0, 1].map(|ch| (target[ch] - self.gain[ch]) / (out.len() / 2) as f32);
        let overlap = if looped { RELEASE.min(self.end / 4 * 2) } else { 0 };
        for frame in out.chunks_exact_mut(2) {
            if self.cursor >= self.end {
                if !looped || self.end == 0 {
                    return true;
                }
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

//一个混音块内平滑过渡各总线音量，合并后软限幅并输出有符号立体声。
pub fn mix_buses<const N: usize>(
    dst: &mut [i16; MIX_SAMPLES],
    buses: [&[f32; MIX_SAMPLES]; N],
    levels: &mut [f32; N],
    target: [f32; N],
) {
    let delta: [f32; N] = std::array::from_fn(|bus| (target[bus] - levels[bus]) / MIX_FRAMES as f32);
    for (f, frame) in dst.chunks_exact_mut(2).enumerate() {
        for bus in 0..N {
            levels[bus] += delta[bus];
        }
        for ch in 0..2 {
            let j = f * 2 + ch;
            let mut s = 0.0;
            for bus in 0..N {
                s += buses[bus][j] * levels[bus];
            }
            let shaped = if s.abs() > 0.92 { s.signum() * (0.92 + (s.abs() - 0.92).tanh() * 0.08) } else { s };
            frame[ch] = (shaped.clamp(-1.0, 1.0) * 32767.0) as i16;
        }
    }
    *levels = target;
}
