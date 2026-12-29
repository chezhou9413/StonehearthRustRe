use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{GpuMesh, RiggedPart, fixture::{animation_path, animation_track, parts}};
use glam::{Mat4, Vec3};
use sh_assets::AssetDatabase;
use sh_assets::catalog::CatalogEntry;
use sh_assets::rig::{RigAnimation, RigSkeleton};

//设备独立播放工作轨，工匠离开后回到待机轨。
pub(crate) struct WorkshopModel {
    pub parts: Vec<RiggedPart>,
    origin: Vec3,
    //部分移植骨架的动画记录绝对部件位置，此时不再减去家具原点。
    absolute: bool,
    idle: RigAnimation,
    work: Option<RigAnimation>,
}

impl WorkshopModel {
    //只有工作轨与待机轨不同时才重置动作时间。
    pub fn transform(&self, bone: &str, work_time: Option<f32>, time: f32) -> Mat4 {
        let (clip, t) = match (&self.work, work_time) {
            (Some(work), Some(t)) => (work, t),
            _ => (&self.idle, time),
        };
        let pose = clip.sample_bone(bone, t).expect_text("client.model_cache.lack_animated_attitude_part_workspace");
        let offset = if self.absolute { pose.pos } else { pose.pos - self.origin };
        Mat4::from_scale_rotation_translation(pose.scale, pose.rot, offset)
    }

    //只有静止帧的设备待机时直接使用合并网格。
    pub fn moving(&self, active: bool) -> bool {
        self.idle.frame_count > 2 || (active && self.work.is_some())
    }
}

//从合并后的骨架表路径找到所在目录，磨坊和陶轮可以共用同一套动作。
fn load_rig(
    assets: &AssetDatabase, origin: Vec3, path: &str, idle_effect: Option<&str>, work_effect: Option<&str>,
) -> Result<(RigSkeleton, WorkshopModel), String> {
    let rig = assets.load_rig(path).map_err(|e| e.to_string())?;
    let (folder, _) = path.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.s_directory_skeletal_skeletons", &[format_args!("{path}")]))?;
    let idle_path = animation_path(assets, idle_effect
        .ok_or_else(|| lang::trf("client.model_cache.workspace_skeleton_missing_standby_effect", &[format_args!("{path}")]))?, folder)?;
    let idle = assets.load_animation("idle", &idle_path).map_err(|e| e.to_string())?;
    let work = work_effect.map(|uri| animation_track(assets, uri, folder)).transpose()?.flatten()
        .filter(|uri| *uri != idle_path)
        .map(|uri| assets.load_animation("work", &uri)).transpose().map_err(|e| e.to_string())?;
    Ok((rig, WorkshopModel { parts: Vec::new(), origin, absolute: false, idle, work }))
}

//预览网格采用待机首帧，施工、旋转与实际工作时不会因模型重新居中而错位。
pub(super) fn load(
    device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry,
    rig_path: Option<&str>, idle: Option<&str>, work: Option<&str>,
) -> Result<(GpuMesh, Option<GpuMesh>, Option<WorkshopModel>), String> {
    let Some(path) = rig_path else {
        return parts(device, assets, entry, None, &[]).map(|(mesh, clear, _, _)| (mesh, clear, None));
    };
    let (rig, mut model) = load_rig(assets, entry.model_origin / entry.scale, path, idle, work)?;
    let clips: Vec<_> = std::iter::once(&model.idle).chain(&model.work).collect();
    let (mesh, clear, bodies, absolute) = parts(device, assets, entry, Some(&rig), &clips)?;
    model.parts = bodies;
    model.absolute = absolute;
    Ok((mesh, clear, Some(model)))
}
