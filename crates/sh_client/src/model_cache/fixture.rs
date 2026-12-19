use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, rig::{RigAnimation, RigSkeleton, normalize_bone_name}};
use sh_assets::vanilla::fixtures::DoorSpec;

use super::{GpuMesh, MeshData, RiggedPart, append_mesh, build_qb_matrix_mesh};

//床架、被褥和预览共用模型朝向，床位偏移仍按摆放角度计算。
pub(crate) fn fixture_transform(entry: Option<&CatalogEntry>, pos: Vec3, yaw: f32) -> Mat4 {
    let scale = entry.map_or(0.1, |e| e.scale);
    let yaw = if entry.is_some_and(|e| e.category == sh_assets::catalog::CatalogCategory::Bed) {
        crate::motion::bed_yaw(yaw)
    } else { yaw };
    Mat4::from_scale_rotation_translation(Vec3::splat(scale), glam::Quat::from_rotation_y(yaw), pos)
}

//家具的骨架目录决定动作文件位置，动作名由效果轨指定。
pub(super) fn animation_path(assets: &AssetDatabase, effect: &str, folder: &str) -> Result<String, String> {
    let doc = assets.registry.load_merged_json(&assets.vfs, effect).map_err(|e| e.to_string())?;
    let name = doc.pointer("/tracks/animation/animation").and_then(|v| v.as_str())
        .ok_or_else(|| format!("配件效果 {effect} 缺少动画轨道"))?;
    Ok(format!("{folder}/animations/{name}"))
}

//门窗和工位使用原始矩阵枢轴，预览则合并为静止姿态，避免替换网格时跳位。
pub(super) fn parts(
    device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry,
    rig: Option<&RigSkeleton>, clips: &[&RigAnimation],
) -> Result<(GpuMesh, Vec<RiggedPart>), String> {
    let mut parts = Vec::new();
    let preview = combine(assets, entry, rig, clips, |bone, part| {
        parts.push(RiggedPart { mesh: GpuMesh::upload(device, part, bone), bone_name: bone.to_owned() });
    })?;
    Ok((GpuMesh::upload(device, &preview, &entry.uri), parts))
}

//模板卡片只读取关门姿态和工位待机首帧，不上传独立的动画网格。
pub(crate) fn preview_mesh(assets: &AssetDatabase, entry: &CatalogEntry) -> Result<MeshData, String> {
    let spec = entry.resource_id.and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
        .ok_or_else(|| format!("缺少配件定义 {}", entry.uri))?;
    let invasion = &assets.vanilla.tribute.aftermath.invasion;
    let (rig_path, effect) = if entry.uri == invasion.chime {
        (&invasion.chime_rig, invasion.chime_effect.clone())
    } else if let Some(g) = entry.resource_id.and_then(|id| assets.resources.get(id).meta.siege_gizmo.as_ref()) {
        (&g.rig, g.idle.clone())
    } else if let Some(door) = &spec.door {
        (&door.rig, door.effect("closed"))
    } else if let Some(bench) = &spec.workshop && let Some(path) = &bench.animation_table {
        (path, bench.idle_effect.clone().ok_or_else(|| format!("工位骨架 {path} 缺少待机效果"))?)
    } else if spec.is_portal || spec.workshop.is_some() {
        return combine(assets, entry, None, &[], |_, _| {});
    } else {
        return super::centered_qb_data(assets, &entry.qb_path);
    };
    let folder = rig_path.rsplit_once('/').ok_or_else(|| format!("配件骨架路径缺少目录 {rig_path}"))?.0;
    let rig = assets.load_rig(rig_path).map_err(|e| e.to_string())?;
    let path = animation_path(assets, &effect, folder)?;
    let clip = assets.load_animation("preview", &path).map_err(|e| e.to_string())?;
    combine(assets, entry, Some(&rig), &[&clip], |_, _| {})
}

//先取出各部件的局部网格，再按原始枢轴组合为静止模型。
fn combine(
    assets: &AssetDatabase, entry: &CatalogEntry, rig: Option<&RigSkeleton>, clips: &[&RigAnimation],
    mut part_ready: impl FnMut(&str, &MeshData),
) -> Result<MeshData, String> {
    let qb = assets.load_qb(&entry.qb_path).map_err(|e| e.to_string())?;
    let origin = entry.model_origin / entry.scale;
    let mut preview = MeshData::default();
    for matrix in &qb.matrices {
        let Some(rig) = rig else {
            append_mesh(&mut preview, &build_qb_matrix_mesh(matrix, origin));
            continue;
        };
        let bone = normalize_bone_name(&matrix.name);
        let pivot = rig.bones.get(bone).ok_or_else(|| format!("部件 {} 缺少配件骨骼", matrix.name))?;
        let mut part = build_qb_matrix_mesh(matrix, *pivot);
        if part.indices.is_empty() { continue; }
        if clips.iter().any(|clip| !clip.has_complete_track(bone)) {
            return Err(format!("配件动画缺少部件 {bone} 的关键帧"));
        }
        part_ready(bone, &part);
        let pose = clips[0].sample_bone(bone, 0.0).expect("已校验配件骨骼轨道");
        let first = Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pose.pos - origin);
        for v in &mut part.vertices {
            v.position = first.transform_point3(v.position.into()).to_array();
            v.normal = first.transform_vector3(v.normal.into()).normalize().to_array();
        }
        append_mesh(&mut preview, &part);
    }
    Ok(preview)
}

//同一款门共用门框、各扇门板和开关动画，实例只保存动作起点。
pub(crate) struct DoorModel {
    pub parts: Vec<RiggedPart>,
    origin: Vec3,
    open: RigAnimation,
    close: RigAnimation,
}

impl DoorModel {
    //按原版关门姿态制作待安装模型，开、关两个动作分别读取自己的帧数。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry, spec: &DoorSpec)
        -> Result<(GpuMesh, Self), String> {
        let rig = assets.load_rig(&spec.rig).map_err(|e| e.to_string())?;
        let folder = spec.rig.rsplit_once('/').ok_or_else(|| format!("门骨架路径缺少目录 {}", spec.rig))?.0;
        let load = |action: &str| {
            let path = animation_path(assets, &spec.effect(action), folder)?;
            assets.load_animation(action, &path).map_err(|e| e.to_string())
        };
        let closed = load("closed")?;
        let open = load("open")?;
        let close = load("close")?;
        let (mesh, parts) = parts(device, assets, entry, Some(&rig), &[&closed, &open, &close])?;
        Ok((mesh, Self { parts, origin: entry.model_origin / entry.scale, open, close }))
    }

    //打开后保持末帧，关闭动作结束后重新使用合并的静态网格。
    pub fn pose(&self, open: bool, elapsed: f32) -> Option<impl Fn(&str) -> Mat4 + '_> {
        if !open && elapsed >= self.close.duration_sec() { return None; }
        let clip = if open { &self.open } else { &self.close };
        Some(move |bone: &str| {
            let pose = clip.sample_bone_mode(bone, elapsed, false).expect("门动画缺少已校验的部件");
            Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pose.pos - self.origin)
        })
    }
}
