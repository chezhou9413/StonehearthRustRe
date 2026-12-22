use std::collections::HashMap;

use glam::{Quat, Vec3};

//单个骨骼节点的枢轴与位置（已转换到 Y-up 右手渲染系，单位为体素格）
#[derive(Debug, Clone)]
pub struct RigSkeleton {
    pub root_pivot: Vec3,
    pub bones: HashMap<String, Vec3>,
}

//单个骨骼在某一关键帧中的姿态
#[derive(Debug, Clone, Copy)]
pub struct BonePose {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

impl Default for BonePose {
    fn default() -> Self {
        Self { pos: Vec3::ZERO, rot: Quat::IDENTITY, scale: Vec3::ONE }
    }
}

//每根骨骼连续存放整条轨道，缺帧与静止姿态分开表示。
#[derive(Debug, Clone)]
pub struct RigAnimation {
    pub name: String,
    pub fps: f32,
    pub frame_count: usize,
    tracks: HashMap<String, Box<[Option<BonePose>]>>,
}

impl RigAnimation {
    //按骨骼整理逐帧数据，采样时只查一次骨骼名。
    pub fn from_frames<F: IntoIterator<Item = (String, BonePose)>>(
        name: String,
        fps: f32,
        frames: impl ExactSizeIterator<Item = F>,
    ) -> Self {
        assert!(fps.is_finite() && fps > 0.0);
        let frame_count = frames.len();
        let mut tracks = HashMap::new();
        for (index, frame) in frames.enumerate() {
            for (bone, pose) in frame {
                let track = tracks.entry(bone).or_insert_with(|| vec![None; frame_count].into_boxed_slice());
                track[index] = Some(pose);
            }
        }
        Self { name, fps, frame_count, tracks }
    }

    //校正重复烘焙的骨架原点，保留动作自身的位移。
    pub fn prepare_clip(&mut self, rig: &RigSkeleton, looping: bool) {
        if rig.root_pivot != Vec3::ZERO
            && let Some(Some(root)) = self.tracks.get("root").and_then(|track| track.first())
            && root.pos.abs_diff_eq(rig.root_pivot * 2.0, 0.001)
        {
            let offset = root.pos - rig.root_pivot;
            for track in self.tracks.values_mut() {
                for frame in track.iter_mut().flatten() {
                    frame.pos -= offset;
                }
            }
        }
        if !looping || self.frame_count < 3 {
            return;
        }
        //把首尾姿态的差值平摊到末尾四帧，保留步幅和帧数，避免循环时手脚突然回弹。
        let end = self.frame_count - 1;
        let span = end.min(4);
        for track in self.tracks.values_mut() {
            let (Some(first), Some(last)) = (track[0], track[end]) else { continue };
            let offset = first.pos - last.pos;
            let rotation = first.rot * last.rot.inverse();
            if offset.length_squared() < 1e-6 && rotation.w.abs() > 0.999999 {
                continue;
            }
            for i in 1..span {
                let Some(pose) = &mut track[end - span + i] else { continue };
                let t = i as f32 / span as f32;
                let weight = t * t * (3.0 - 2.0 * t);
                pose.pos += offset * weight;
                pose.rot = Quat::IDENTITY.slerp(rotation, weight) * pose.rot;
            }
            track[end] = Some(first);
        }
    }

    //循环动画的尾帧和首帧重合。
    pub fn duration_sec(&self) -> f32 {
        if self.frame_count <= 1 { 0.0 } else { (self.frame_count - 1) as f32 / self.fps }
    }

    //配件模型要求骨骼在每一帧都有姿态。
    pub fn has_complete_track(&self, bone: &str) -> bool {
        self.tracks.get(bone).is_some_and(|track| track.iter().all(Option::is_some))
    }

    //整副骨架共用相邻关键帧和插值进度，只在确定显示时间时算一次循环位置。
    pub fn sample_frame(&self, time_sec: f32, looping: bool) -> impl Fn(&str) -> Option<BonePose> + '_ {
        let (index, fraction) = if self.frame_count <= 1 {
            (0, 0.0)
        } else {
            let span = (self.frame_count - 1) as f32;
            let frame = time_sec * self.fps;
            let frame = if looping { frame.rem_euclid(span) } else { frame.clamp(0.0, span) };
            let index = (frame.floor() as usize).min(self.frame_count - 2);
            (index, frame - index as f32)
        };
        move |bone_name| {
            let track = self.tracks.get(bone_name)?;
            let p0 = track[index]?;
            if fraction == 0.0 {
                return Some(p0);
            }
            let p1 = track[index + 1].unwrap_or(p0);
            Some(BonePose {
                pos: p0.pos.lerp(p1.pos, fraction),
                rot: p0.rot.slerp(p1.rot, fraction),
                scale: p0.scale.lerp(p1.scale, fraction),
            })
        }
    }

    //单独查询挂点时沿用完整骨架的插值规则。
    #[inline]
    pub fn sample_bone_mode(&self, bone_name: &str, time_sec: f32, looping: bool) -> Option<BonePose> {
        self.sample_frame(time_sec, looping)(bone_name)
    }

    //循环采样工位和角色部件。
    pub fn sample_bone(&self, bone_name: &str, time_sec: f32) -> Option<BonePose> {
        self.sample_bone_mode(bone_name, time_sec, true)
    }
}

//规范化矩阵部件名到骨骼名（如 "leftShoulder_0" -> "leftShoulder"）
pub fn normalize_bone_name(matrix_name: &str) -> &str {
    if let Some((prefix, suffix)) = matrix_name.rsplit_once('_')
        && !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return prefix;
    }
    matrix_name
}
