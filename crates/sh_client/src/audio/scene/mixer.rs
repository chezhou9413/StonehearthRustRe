use super::*;

//位置或状态改变时对当前增益做短渐变，避免硬切产生爆音。
struct Active {
    key: Key,
    voice: PcmVoice,
    target: [f32; 2],
    origin: Origin,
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

    //场景总线淡出后冻结进度，保留各个声源的声像。
    pub(in crate::audio) fn pause(&mut self) {
        self.paused = true;
    }

    //同名动作或同编号设备可能已换成其他音轨。
    pub(in crate::audio) fn clear_work(&mut self) {
        self.voices.retain(|v| !v.key.cue.is_work());
    }

    //动作结束后的短暂尾音留在最后一个位置，移动镜头仍能更新声像。
    pub(in crate::audio) fn set_listener(&mut self, pos: Vec3, right: Vec3) {
        for voice in &mut self.voices {
            if voice.target != [0.0; 2] { voice.target = voice.origin.gain(pos, right); }
        }
    }

    //以实体、会话和轨道匹配相邻两次快照，动作中途不会重复开播。
    pub(in crate::audio) fn sync(&mut self, active: Vec<Source>, cache: &mut HashMap<usize, Arc<[f32]>>) {
        self.paused = false;
        for old in &mut self.voices {
            //脚步、织机等循环随动作停止，落锤、研磨、放件等单次采样自然收尾。
            if old.looped { old.target = [0.0; 2]; }
        }
        let mut pending = Vec::new();
        for source in active {
            //同一个混音块内再次触发时，旧声部可能仍在淡出，只更新最新的一次。
            if let Some(old) = self.voices.iter_mut().rev().find(|old| old.key == source.key) {
                if source.looped || source.clips.is_none() {
                    old.origin = source.origin;
                    old.target = source.gain;
                    continue;
                }
                old.target = [0.0; 2];
            }
            if source.clips.is_some() {
                pending.push(source);
            }
        }
        //尚未开始播放的静默声部直接回收，避免多次同步间残留占位。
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
                    origin: source.origin,
                    looped: source.looped,
                });
            }
        }
    }

    //位置更新后用一个混音块过渡到目标声像。
    pub(in crate::audio) fn mix(&mut self, out: &mut [f32]) {
        self.voices.retain_mut(|active| {
            !active.voice.mix_into(out, active.target, active.looped) && active.target != [0.0; 2]
        });
    }
}
