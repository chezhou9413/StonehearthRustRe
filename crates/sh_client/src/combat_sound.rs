use std::f32::consts::TAU;

//战斗采样独立于工作与界面音效。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CombatSound { Swing, Shot, Heal, Defeat, Cast }

//音频线程初始化时合成短采样，播放时只读取缓存。
pub struct CombatBank {
    clips: [Vec<f32>; 5],
    playing: Vec<(CombatSound, usize, [f32; 2])>,
}

impl CombatBank {
    //按混音器采样率生成破风、弓弦、治疗、倒地及施法声。
    pub fn new(rate: u32) -> Self {
        use CombatSound::*;
        let clips = [Swing, Shot, Heal, Defeat, Cast].map(|sound| {
            let duration = match sound { Swing => 0.18, Shot => 0.21, Heal => 0.38, Defeat => 0.32, Cast => 0.27 };
            let len = (rate as f32 * duration) as usize;
            let mut rng = 137_u32;
            let mut low = 0.0;
            (0..len).map(|i| {
                let t = i as f32 / rate as f32;
                let u = t / duration;
                rng = rng.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (rng >> 8) as f32 / 8388608.0 - 1.0;
                low += (noise - low) * (0.04 + 0.28 * (1.0 - u));
                let tone = |freq: f32| (t * TAU * freq).sin();
                let sample = match sound {
                    Swing => low * (std::f32::consts::PI * u).sin() * 1.7,
                    Shot => (0.6 * tone(430.0 - 130.0*u) + 0.25 * tone(890.0) + 0.5*low) * (-5.0*u).exp(),
                    Heal => (0.45*tone(528.0) + 0.32*tone(792.0)) * (std::f32::consts::PI*u).sin(),
                    Defeat => (0.55*tone(118.0 - 58.0*u) + 0.65*low) * (-4.0*u).exp(),
                    Cast => (0.45*tone(265.0 + 370.0*u) + 0.22*tone(590.0 + 190.0*u)) * (1.0-u),
                };
                sample * (t / 0.003).min(1.0) * ((duration - t) / 0.015).min(1.0)
            }).collect()
        });
        Self { clips, playing: Vec::new() }
    }

    //切换世界时丢弃旧事件，保留已生成的采样。
    pub fn clear(&mut self) {
        self.playing.clear();
    }

    //当场景拥挤时以新反馈替换最老的声音。
    pub fn play(&mut self, kind: CombatSound, gain: [f32; 2], limit: usize) {
        if self.playing.len() == limit { self.playing.remove(0); }
        self.playing.push((kind, 0, gain));
    }

    //混入现有立体声通道并释放播完的声音。
    pub fn mix(&mut self, stereo: &mut [f32], volume: f32) {
        self.playing.retain_mut(|(kind, index, gain)| {
            let clip = &self.clips[*kind as usize];
            let [left, right] = gain.map(|g| g * volume);
            for (pair, sample) in stereo.chunks_exact_mut(2).zip(&clip[*index..]) {
                pair[0] += sample * left;
                pair[1] += sample * right;
                *index += 1;
            }
            *index < clip.len()
        });
    }
}
