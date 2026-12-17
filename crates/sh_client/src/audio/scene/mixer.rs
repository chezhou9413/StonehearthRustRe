use super::*;

//位置或状态改变时对当前增益做短渐变，避免硬切产生爆音。
struct Active {
    key: Key,
    voice: PcmVoice,
    target: [f32; 2],
    looped: bool,
}

//场景声部独立于一次性事件，按钮和采集音效不能挤掉持续的人物动作。
#[derive(Default)]
pub(in crate::audio) struct Sources {
    voices: Vec<Active>,
    paused: bool,
}

impl Sources {
    //短音和持续声源使用相同的暂停状态。
    pub(in crate::audio) fn paused(&self) -> bool {
        self.paused
    }

    //暂停期间冻结采样位置并归零增益，恢复时已结束的声源不再残留。
    pub(in crate::audio) fn pause(&mut self) {
        self.paused = true;
        for active in &mut self.voices {
            active.voice.gain = [0.0; 2];
        }
    }

    //同名动作或同编号设备可能已换成其他音轨。
    pub(in crate::audio) fn clear_work(&mut self) {
        self.voices.retain(|v| !v.key.cue.is_work());
    }

    //以实体、会话和轨道匹配相邻两次快照，动作中途不会重复开播。
    pub(in crate::audio) fn sync(&mut self, active: Vec<Source>, cache: &mut HashMap<usize, Arc<[f32]>>) {
        self.paused = false;
        for old in &mut self.voices {
            old.target = [0.0; 2];
        }
        let mut pending = Vec::new();
        for source in active {
            if let Some(old) = self.voices.iter_mut().find(|old| old.key == source.key) {
                old.target = source.gain;
            } else if source.clips.is_some() {
                pending.push(source);
            }
        }
        //暂停归零或尚未开始淡出的静默声部直接回收，避免多次同步间残留占位。
        self.voices.retain(|v| v.target != [0.0; 2] || v.voice.gain != [0.0; 2]);
        let loudness = |g: [f32; 2]| g[0] + g[1];
        let mut active_count = self.voices.iter().filter(|v| v.target != [0.0; 2]).count();
        for source in pending {
            let same_layer = self.voices.iter().filter(|v| {
                v.target != [0.0; 2] && v.key.cue == source.key.cue && v.key.layer == source.key.layer
            }).count();
            if same_layer >= source.limit { continue; }
            let replace = if active_count >= MAX_SFX_VOICES {
                let Some((idx, quiet)) = self.voices.iter().enumerate()
                    .filter(|(_, v)| v.target != [0.0; 2])
                    .min_by(|(_, a), (_, b)| loudness(a.target).total_cmp(&loudness(b.target)))
                else { break };
                if loudness(quiet.target) >= loudness(source.gain) { break; }
                Some(idx)
            } else {
                None
            };
            let Some(clips) = source.clips else { continue };
            let bytes = &clips[choose_index(clips.len())];
            if let Some(pcm) = cached_pcm(bytes, cache) {
                if let Some(idx) = replace {
                    self.voices[idx].target = [0.0; 2];
                } else {
                    active_count += 1;
                }
                self.voices.push(Active {
                    key: source.key,
                    voice: PcmVoice::new(pcm, [0.0; 2], source.duration),
                    target: source.gain,
                    looped: source.looped,
                });
            }
        }
    }

    //循环轨道在块内无缝回绕，非循环轨道到达片尾或时长上限立即回收。
    pub(in crate::audio) fn mix(&mut self, out: &mut [f32], volume: f32) {
        if self.paused { return; }
        self.voices.retain_mut(|active| {
            let voice = &mut active.voice;
            let mut delta = [0.0; 2];
            for (ch, step) in delta.iter_mut().enumerate() {
                *step = (active.target[ch] - voice.gain[ch]) / (out.len() / 2) as f32;
            }
            for frame in out.chunks_exact_mut(2) {
                if voice.cursor >= voice.end {
                    if !active.looped { break; }
                    voice.cursor = 0;
                }
                for ch in 0..2 {
                    voice.gain[ch] += delta[ch];
                    frame[ch] += voice.pcm[voice.cursor + ch] * voice.gain[ch] * volume;
                }
                voice.cursor += 2;
            }
            voice.gain = active.target;
            active.target != [0.0; 2] && (active.looped || voice.cursor < voice.end)
        });
    }
}
