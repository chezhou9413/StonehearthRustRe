use std::collections::HashMap;

use glam::{Quat, Vec3};
use serde::Deserialize;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vfs::ModVfs;

//原版骨骼动画和按帧触发的效果使用同一采样率。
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

// 解析后的逐帧刚体骨骼动画（已转换到 Y-up 右手渲染系）
#[derive(Debug, Clone)]
pub struct RigAnimation {
    pub name: String,
    pub fps: f32,
    pub frames: Vec<HashMap<String, BonePose>>,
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

// 加载逐帧动画 JSON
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

    let mut frames = Vec::with_capacity(raw.frames.len());
    for raw_frame in raw.frames {
        let mut bone_map = HashMap::with_capacity(raw_frame.len());
        for (bone_name, bf) in raw_frame {
            bone_map.insert(
                bone_name,
                BonePose {
                    pos: max_pos_to_world(bf.pos),
                    rot: max_quat_to_world(bf.rot),
                    scale: max_scale_to_world(bf.sca),
                },
            );
        }
        frames.push(bone_map);
    }

    Ok(RigAnimation {
        name: name.to_string(),
        fps: FRAMES_PER_SECOND,
        frames,
    })
}

impl RigAnimation {
    pub fn duration_sec(&self) -> f32 {
        if self.frames.len() <= 1 {
            0.0
        } else {
            (self.frames.len() - 1) as f32 / self.fps
        }
    }

    // 按时间采样骨骼姿态：原版动画首尾帧重合 (frames[0] == frames[last])，循环周期必须为 count - 1
    pub fn sample_bone_mode(&self, bone_name: &str, time_sec: f32, looping: bool) -> Option<BonePose> {
        let count = self.frames.len();
        if count == 0 {
            return None;
        }
        if count == 1 {
            return self.frames[0].get(bone_name).copied();
        }
        let span = (count - 1) as f32;
        let frame_f = if looping {
            (time_sec * self.fps).rem_euclid(span)
        } else {
            (time_sec * self.fps).clamp(0.0, span)
        };
        let idx0 = (frame_f.floor() as usize).min(count - 2);
        let idx1 = idx0 + 1;
        let frac = frame_f - idx0 as f32;

        let p0 = self.frames[idx0].get(bone_name)?;
        let p1 = self.frames[idx1].get(bone_name).unwrap_or(p0);
        Some(BonePose {
            pos: p0.pos.lerp(p1.pos, frac),
            rot: p0.rot.slerp(p1.rot, frac),
            scale: p0.scale.lerp(p1.scale, frac),
        })
    }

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
