use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, rig::{RigAnimation, RigSkeleton, normalize_bone_name}};
use sh_assets::vanilla::fixtures::DoorSpec;
use sh_assets::vanilla::items::StorageDisplay;

use super::{GpuMesh, MeshData, RiggedPart, append_mesh, build_qb_matrix_mesh};

//灯罩色板和体素用同一套线性颜色转换，生成网格时区分透光玻璃与灯架。
pub(super) fn lamp_glass(assets: &AssetDatabase) -> Result<Vec<([f32; 3], f32)>, String> {
    use sh_assets::color_map::{parse_hex_rgb, srgb_to_linear};
    let light = assets.registry.load_merged_json(&assets.vfs, "sh_core:lantern_light")
        .map_err(|e| e.to_string())?;
    let palette = light["glass"].as_object().ok_or(lang::tr("client.model_cache.light_definition_missing_light_panel"))?;
    palette.iter().map(|(hex, value)| {
        let color = parse_hex_rgb(hex).map_err(|e| e.to_string())?;
        let power = value.as_f64().filter(|&v| v >= 0.0 && v <= f32::MAX as f64)
            .ok_or_else(|| lang::trf("client.model_cache.lantern_colour_luminous_strength_light", &[format_args!("{hex}")]))?;
        Ok((srgb_to_linear(color), power as f32))
    }).collect()
}

//蓝图、预览与落地共用模型朝向。床椅还要和乘坐者的方向一致。
pub(crate) fn fixture_transform(entry: Option<&CatalogEntry>, pos: Vec3, yaw: f32) -> Mat4 {
    let scale = entry.map_or(0.1, |e| e.scale);
    let yaw = yaw + entry.map_or(0.0, |e| e.model_yaw);
    let yaw = if entry.is_some_and(|e| e.is_chair || e.category == sh_assets::catalog::CatalogCategory::Bed) {
        crate::motion::mounted_yaw(yaw)
    } else { yaw };
    Mat4::from_scale_rotation_translation(Vec3::splat(scale), glam::Quat::from_rotation_y(yaw), pos)
}

//工位工作效果可以只播放火星和声音，只有声明了骨骼动作才读取动画文件。
pub(super) fn animation_track(assets: &AssetDatabase, effect: &str, folder: &str) -> Result<Option<String>, String> {
    let doc = assets.registry.load_merged_json(&assets.vfs, effect).map_err(|e| e.to_string())?;
    let Some(track) = doc.pointer("/tracks/animation") else { return Ok(None) };
    let name = track["animation"].as_str()
        .ok_or_else(|| lang::trf("client.model_cache.appliance_effects_missing_animated_tracks", &[format_args!("{effect}")]))?;
    Ok(Some(format!("{folder}/animations/{name}")))
}

//门、机关和工位的初始姿态必须有明确的骨骼动作。
pub(super) fn animation_path(assets: &AssetDatabase, effect: &str, folder: &str) -> Result<String, String> {
    animation_track(assets, effect, folder)?
        .ok_or_else(|| lang::trf("client.model_cache.appliance_effects_missing_animated_tracks", &[format_args!("{effect}")]))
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
        .ok_or_else(|| lang::trf("client.model_cache.lack_definition_accessories", &[format_args!("{}", entry.uri)]))?;
    let invasion = &assets.vanilla.tribute.aftermath.invasion;
    let (rig_path, effect) = if entry.uri == invasion.chime {
        (&invasion.chime_rig, invasion.chime_effect.clone())
    } else if let Some(g) = entry.resource_id.and_then(|id| assets.resources.get(id).meta.siege_gizmo.as_ref()) {
        (&g.rig, g.idle.clone())
    } else if let Some(door) = &spec.door {
        (&door.rig, door.effect("closed"))
    } else if let Some(bench) = &spec.workshop && let Some(path) = &bench.animation_table {
        (path, bench.idle_effect.clone().ok_or_else(|| lang::trf("client.model_cache.workspace_skeleton_missing_standby_effect", &[format_args!("{path}")]))?)
    } else if spec.static_pivot || entry.resource_id.is_some_and(|id| assets.resources.get(id).meta.storage.is_some()) {
        return static_mesh(assets, entry, spec.static_pivot).map(|(mesh, _)| mesh);
    } else if spec.is_portal || spec.workshop.is_some() {
        return combine(assets, entry, None, &[], |_, _| {});
    } else {
        return super::centered_qb_data(assets, &entry.qb_path);
    };
    let folder = rig_path.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.fitting_skeleton_path_missing_directory", &[format_args!("{rig_path}")]))?.0;
    let rig = assets.load_rig(rig_path).map_err(|e| e.to_string())?;
    let path = animation_path(assets, &effect, folder)?;
    let clip = assets.load_animation("preview", &path).map_err(|e| e.to_string())?;
    combine(assets, entry, Some(&rig), &[&clip], |_, _| {})
}

//静态家具的顶点、法线和货位共用同一局部变换。无挂点的箱柜按占地中心摆放。
pub(super) fn static_mesh(assets: &AssetDatabase, entry: &CatalogEntry, anchored: bool) -> Result<(MeshData, Mat4), String> {
    let (mut mesh, center) = super::centered_geometry(assets, &entry.qb_path)?;
    let axes = Vec3::new(-1.0, 1.0, -1.0);
    let local = if anchored {
        let offset = center * axes * entry.scale - entry.model_origin;
        fixture_transform(Some(entry), Vec3::ZERO, 0.0).inverse().transform_vector3(offset)
    } else { Vec3::ZERO };
    //床椅在乘坐变换中已转换到实体坐标。
    let basis = if entry.is_chair || entry.category == sh_assets::catalog::CatalogCategory::Bed { Vec3::ONE } else { axes };
    for v in &mut mesh.vertices {
        v.position = (Vec3::from(v.position) * basis + local).to_array();
        v.normal = (Vec3::from(v.normal) * basis).to_array();
    }
    let slots = Mat4::from_scale_rotation_translation(basis, glam::Quat::IDENTITY, local - center * basis);
    Ok((mesh, slots))
}

//按挂点编号读取待机首帧，货位的位置、旋转和比例只在加载家具时计算一次。
pub(super) fn storage_slots(assets: &AssetDatabase, display: &StorageDisplay, local: Mat4)
    -> Result<Vec<Mat4>, String> {
    let folder = display.rig.rsplit_once('/').ok_or_else(|| format!("骨架缺少目录 {}", display.rig))?.0;
    let rig = assets.load_rig(&display.rig).map_err(|e| e.to_string())?;
    let path = animation_path(assets, &display.idle, folder)?;
    let clip = assets.load_animation("storage", &path).map_err(|e| e.to_string())?;
    let mut slots = Vec::new();
    for name in rig.bones.keys() {
        let Some(i) = name.strip_prefix("ATTITEM").and_then(|s| s.parse::<usize>().ok()) else { continue };
        let pose = clip.sample_bone(name, 0.0).ok_or_else(|| format!("{path} 缺少货位 {name}"))?;
        let pos = pose.pos + rig.root_pivot;
        slots.push((i, local * Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pos)));
    }
    slots.sort_unstable_by_key(|&(i, _)| i);
    Ok(slots.into_iter().map(|(_, mat)| mat).collect())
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
        let pivot = rig.bones.get(bone).ok_or_else(|| lang::trf("client.model_cache.widget_lack_parts_bones", &[format_args!("{}", matrix.name)]))?;
        let mut part = build_qb_matrix_mesh(matrix, *pivot);
        if part.indices.is_empty() { continue; }
        if clips.iter().any(|clip| !clip.has_complete_track(bone)) {
            return Err(lang::trf("client.model_cache.animation_parts_accessories_missing_key", &[format_args!("{bone}")]));
        }
        part_ready(bone, &part);
        let pose = clips[0].sample_bone(bone, 0.0).expect_text("client.model_cache.momentum_tracks_accessories_verified");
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
    //待安装模型使用关门姿态，开关动作各自读取帧数。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry, spec: &DoorSpec)
        -> Result<(GpuMesh, Self), String> {
        let rig = assets.load_rig(&spec.rig).map_err(|e| e.to_string())?;
        let folder = spec.rig.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.door_skeleton_path_missing_directory", &[format_args!("{}", spec.rig)]))?.0;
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
            let pose = clip.sample_bone_mode(bone, elapsed, false).expect_text("client.model_cache.door_animation_missing_verified_widgets");
            Mat4::from_scale_rotation_translation(pose.scale, pose.rot, pose.pos - self.origin)
        })
    }
}
