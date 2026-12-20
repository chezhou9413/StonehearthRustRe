use std::collections::HashMap;

use glam::{Quat, Vec3};
use serde::Deserialize;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//骨骼动画和按帧触发的效果使用同一采样率。
pub const FRAMES_PER_SECOND: f32 = 30.0;

//让模拟、声轨和粒子使用完全相同的动作时间点，资源里的单位是毫秒。
pub fn effect_start_seconds(track: &serde_json::Value) -> f32 {
    track["start_time"].as_f64().unwrap_or(0.0) as f32 / 1000.0
}

// 单个骨骼节点的枢轴与位置（已转换到 Y-up 右手渲染系，单位为体素格）
#[derive(Debug, Clone)]
pub struct RigSkeleton {
    pub root_pivot: Vec3,
    pub bones: HashMap<String, Vec3>,
}

// 单个骨骼在某一关键帧中的姿态
#[derive(Debug, Clone, Copy)]
pub struct BonePose {
    pub pos: Vec3,
    pub rot: Quat,
    pub scale: Vec3,
}

impl Default for BonePose {
    fn default() -> Self {
        Self {
            pos: Vec3::ZERO,
            rot: Quat::IDENTITY,
            scale: Vec3::ONE,
        }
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

#[derive(Debug, Deserialize)]
struct RawRigFile {
    skeleton: HashMap<String, [f32; 3]>,
}

#[derive(Debug, Deserialize)]
struct RawAnimFile {
    frames: Vec<HashMap<String, RawBoneFrame>>,
}

#[derive(Debug, Deserialize)]
struct RawBoneFrame {
    pos: [f32; 3],
    rot: [f32; 4],
    #[serde(default = "default_scale")]
    sca: [f32; 3],
}

fn default_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

// 将 3ds Max 右手 Z-up 坐标绕 X 轴旋转 -90° 转换到 Y-up 右手渲染系
#[inline]
fn max_pos_to_world(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[0], p[2], -p[1])
}

// 将 3ds Max 导出的 [w, x, y, z] 四元数旋转到 Y-up 右手渲染系
#[inline]
fn max_quat_to_world(q: [f32; 4]) -> Quat {
    Quat::from_xyzw(q[1], q[3], -q[2], q[0]).normalize()
}

// 将 3ds Max 轴向缩放转换到 Y-up 轴向
#[inline]
fn max_scale_to_world(s: [f32; 3]) -> Vec3 {
    Vec3::new(s[0], s[2], s[1])
}

// 加载骨骼 rig JSON
pub fn load_rig(vfs: &ModVfs, registry: &ModRegistry, uri: &str) -> Result<RigSkeleton> {
    let vfs_path = registry.resolve_uri(uri, "")?;
    let text = vfs.read_string(&vfs_path)?;
    let raw: RawRigFile = serde_json::from_str(&text).map_err(|source| AssetError::Json {
        uri: vfs_path,
        source,
    })?;

    let mut bones = HashMap::with_capacity(raw.skeleton.len());
    for (name, p) in raw.skeleton {
        bones.insert(name, max_pos_to_world(p));
    }
    let root_pivot = bones.get("root").copied().unwrap_or(Vec3::ZERO);

    Ok(RigSkeleton { root_pivot, bones })
}

//加载时把逐帧数据转为骨骼轨道，采样相邻关键帧只查一次骨骼名。
pub fn load_animation(
    vfs: &ModVfs,
    registry: &ModRegistry,
    name: &str,
    uri: &str,
) -> Result<RigAnimation> {
    let vfs_path = registry.resolve_uri(uri, "")?;
    let text = vfs.read_string(&vfs_path)?;
    let raw: RawAnimFile = serde_json::from_str(&text).map_err(|source| AssetError::Json {
        uri: vfs_path,
        source,
    })?;

    let frame_count = raw.frames.len();
    let mut tracks = HashMap::new();
    for (index, raw_frame) in raw.frames.into_iter().enumerate() {
        for (bone_name, bf) in raw_frame {
            let track = tracks.entry(bone_name).or_insert_with(|| vec![None; frame_count].into_boxed_slice());
            track[index] = Some(BonePose {
                pos: max_pos_to_world(bf.pos),
                rot: max_quat_to_world(bf.rot),
                scale: max_scale_to_world(bf.sca),
            });
        }
    }

    Ok(RigAnimation {
        name: name.to_string(),
        fps: FRAMES_PER_SECOND,
        frame_count,
        tracks,
    })
}

impl RigAnimation {
    //部分居民动作重复烘焙了骨架原点。按实际骨架识别，保留攀爬、睡眠等动作自身的位移。
    pub fn prepare_citizen(&mut self, rig: &RigSkeleton, looping: bool) {
        if rig.root_pivot != Vec3::ZERO
            && let Some(Some(root)) = self.tracks.get("root").and_then(|track| track.first())
            && root.pos.abs_diff_eq(rig.root_pivot * 2.0, 0.001)
        {
            let offset = root.pos - rig.root_pivot;
            for track in self.tracks.values_mut() {
                for frame in track.iter_mut().flatten() { frame.pos -= offset; }
            }
        }
        if !looping || self.frame_count < 3 { return; }
        //把首尾姿态的差值平摊到末尾四帧，保留步幅和帧数，避免循环时手脚突然回弹。
        let end = self.frame_count - 1;
        let span = end.min(4);
        for track in self.tracks.values_mut() {
            let (Some(first), Some(last)) = (track[0], track[end]) else { continue };
            let offset = first.pos - last.pos;
            let rotation = first.rot * last.rot.inverse();
            if offset.length_squared() < 1e-6 && rotation.w.abs() > 0.999999 { continue; }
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
        if self.frame_count <= 1 {
            0.0
        } else {
            (self.frame_count - 1) as f32 / self.fps
        }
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
            if fraction == 0.0 { return Some(p0); }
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

// 规范化矩阵部件名到骨骼名（如 "leftShoulder_0" -> "leftShoulder"）
pub fn normalize_bone_name(matrix_name: &str) -> &str {
    if let Some((prefix, suffix)) = matrix_name.rsplit_once('_')
        && !suffix.is_empty()
        && suffix.chars().all(|c| c.is_ascii_digit())
    {
        return prefix;
    }
    matrix_name
}
