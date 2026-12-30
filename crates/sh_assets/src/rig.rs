use std::collections::HashMap;

use glam::{Quat, Vec3};
pub use ironvoxel::animation::{BonePose, RigAnimation, RigSkeleton, normalize_bone_name};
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

#[derive(Debug, Deserialize)]
struct RawRigFile {
    skeleton: HashMap<String, [f32; 3]>,
}

#[derive(Debug, Deserialize)]
struct RawAnimFile {
    #[serde(default)]
    sample_fps: Option<f32>,
    frames: Vec<HashMap<String, RawBoneFrame>>,
}

//动画和模拟帧号使用同一个采样率，未指定时沿用原始资源的帧率。
pub(crate) fn sample_rate(rate: Option<f32>, path: &str) -> Result<f32> {
    let fps = rate.unwrap_or(FRAMES_PER_SECOND);
    if !fps.is_finite() || fps <= 0.0 {
        return Err(AssetError::Definition(format!("{path} 的 sample_fps 必须是正数")));
    }
    Ok(fps)
}

#[derive(Debug, Deserialize)]
struct RawBoneFrame {
    pos: [f32; 3],
    rot: [f32; 4],
    #[serde(default = "default_scale")]
    sca: [f32; 3],
}

//未指定缩放时保留原有尺寸。
fn default_scale() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

//将 3ds Max 右手 Z-up 坐标绕 X 轴旋转 -90° 转换到 Y-up 右手渲染系
#[inline]
fn max_pos_to_world(p: [f32; 3]) -> Vec3 {
    Vec3::new(p[0], p[2], -p[1])
}

//将 3ds Max 导出的 [w, x, y, z] 四元数旋转到 Y-up 右手渲染系
#[inline]
fn max_quat_to_world(q: [f32; 4]) -> Quat {
    Quat::from_xyzw(q[1], q[3], -q[2], q[0]).normalize()
}

//将 3ds Max 轴向缩放转换到 Y-up 轴向
#[inline]
fn max_scale_to_world(s: [f32; 3]) -> Vec3 {
    Vec3::new(s[0], s[2], s[1])
}

//加载骨骼 rig JSON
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

    let frames = raw.frames.into_iter().map(|frame| {
        frame.into_iter().map(|(name, bf)| {
            let pose = BonePose {
                pos: max_pos_to_world(bf.pos),
                rot: max_quat_to_world(bf.rot),
                scale: max_scale_to_world(bf.sca),
            };
            (name, pose)
        })
    });
    Ok(RigAnimation::from_frames(name.to_owned(), sample_rate(raw.sample_fps, uri)?, frames))
}
