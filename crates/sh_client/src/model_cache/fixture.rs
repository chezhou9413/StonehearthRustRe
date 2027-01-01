use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Mat4, Vec3};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, qb::{QbMatrix, QbModel}, rig::{RigAnimation, RigSkeleton, normalize_bone_name}};
use sh_assets::vanilla::fixtures::DoorSpec;
use sh_assets::vanilla::items::StorageDisplay;

use super::{GpuMesh, MeshData, RiggedPart, append_mesh, upload_translucent};
use crate::mesh::{build_qb_matrix_mesh_material, merge_translucent_as_opaque};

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
pub(crate) fn front_correction(entry: Option<&CatalogEntry>) -> f32 {
    entry.map_or(0.0, |e| e.model_yaw)
}

//预览、安装和选中框共用摆放朝向，美术原点已在局部坐标中扣除。
pub(crate) fn fixture_transform(entry: Option<&CatalogEntry>, pos: Vec3, yaw: f32) -> Mat4 {
    let scale = entry.map_or(0.1, |e| e.scale);
    let yaw = yaw + front_correction(entry);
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
) -> Result<(GpuMesh, Option<GpuMesh>, Vec<RiggedPart>, bool), String> {
    let mut parts = Vec::new();
    let (preview, clear, absolute) = combine(assets, entry, rig, clips, |bone, part, translucent| {
        if part.indices.is_empty() && translucent.indices.is_empty() {
            return;
        }
        parts.push(RiggedPart {
            mesh: GpuMesh::upload(device, part, bone),
            translucent: upload_translucent(device, translucent, bone),
            bone_name: bone.to_owned(),
        });
    })?;
    let mesh = GpuMesh::upload(device, &preview, &entry.uri);
    let translucent = upload_translucent(device, &clear, &entry.uri);
    Ok((mesh, translucent, parts, absolute))
}

//先合并同一坐标系下的模型层，再统一定位，避免把汤面单独对齐地面。
fn fixture_model(assets: &AssetDatabase, entry: &CatalogEntry) -> Result<sh_assets::qb::QbModel, String> {
    let mut model = assets.load_qb(&entry.qb_path).map_err(|e| e.to_string())?;
    if let Some(spec) = entry.resource_id.and_then(|id| assets.resources.get(id).meta.furniture.as_ref()) {
        for path in &spec.placed_layers {
            model.matrices.extend(assets.load_qb(path).map_err(|e| e.to_string())?.matrices);
        }
    }
    Ok(model)
}

//模板卡片只读取关门姿态和工位待机首帧，不上传独立的动画网格。
pub(crate) fn preview_mesh(assets: &AssetDatabase, entry: &CatalogEntry) -> Result<MeshData, String> {
    let (mut mesh, clear) = preview_mesh_split(assets, entry)?;
    //蓝图缩略图只走不透明绘制，透明面并回主网格避免水族箱和玻璃缺块。
    merge_translucent_as_opaque(&mut mesh, &clear);
    Ok(mesh)
}

//安装与静态展示把透明面拆到独立网格，交给透明管线混合。
pub(crate) fn preview_mesh_split(assets: &AssetDatabase, entry: &CatalogEntry) -> Result<(MeshData, MeshData), String> {
    let (mut mesh, mut clear) = fixture_geometry(assets, entry)?;
    //只限制单格灯罩的宽度。雕像、喷泉等带光源的大型摆件保留模型原比例。
    if entry.resource_id.is_some_and(|id| {
        let meta = &assets.resources.get(id).meta;
        meta.lamp.as_ref().is_some_and(|l| !l.is_firepit)
            && meta.furniture.as_ref().is_some_and(|s| s.footprint.x == 1 && s.footprint.z == 1)
    }) {
        let mut radius = 0.0_f32;
        for v in mesh.vertices.iter().chain(&clear.vertices) {
            radius = radius.max(v.position[0].abs()).max(v.position[2].abs());
        }
        if radius * entry.scale > 0.49 {
            let factor = 0.49 / (radius * entry.scale);
            for v in mesh.vertices.iter_mut().chain(&mut clear.vertices) {
                v.position[0] *= factor;
                v.position[2] *= factor;
            }
        }
    }
    Ok((mesh, clear))
}

//根据家具的挂点和骨架生成与安装姿态一致的网格。
fn fixture_geometry(assets: &AssetDatabase, entry: &CatalogEntry) -> Result<(MeshData, MeshData), String> {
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
        return static_mesh(assets, entry, spec.static_pivot).map(|(mesh, clear, _)| (mesh, clear));
    } else if spec.is_portal || spec.workshop.is_some() {
        return combine(assets, entry, None, &[], |_, _, _| {}).map(|(mesh, clear, _)| (mesh, clear));
    } else {
        let (mesh, clear, _) = super::centered_model_geometry_material(&fixture_model(assets, entry)?, entry.material_remap.as_ref());
        return Ok((mesh, clear));
    };
    let folder = rig_path.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.fitting_skeleton_path_missing_directory", &[format_args!("{rig_path}")]))?.0;
    let rig = assets.load_rig(rig_path).map_err(|e| e.to_string())?;
    let path = animation_path(assets, &effect, folder)?;
    let clip = assets.load_animation("preview", &path).map_err(|e| e.to_string())?;
    combine(assets, entry, Some(&rig), &[&clip], |_, _, _| {}).map(|(mesh, clear, _)| (mesh, clear))
}

//静态家具的顶点、法线和货位共用同一局部变换。无挂点的箱柜按占地中心摆放。
pub(super) fn static_mesh(assets: &AssetDatabase, entry: &CatalogEntry, anchored: bool) -> Result<(MeshData, MeshData, Mat4), String> {
    let (mut mesh, mut clear, center) = super::centered_model_geometry_material(&fixture_model(assets, entry)?, entry.material_remap.as_ref());
    let axes = Vec3::new(-1.0, 1.0, -1.0);
    let local = if anchored {
        let offset = center * axes * entry.scale - entry.model_origin;
        fixture_transform(Some(entry), Vec3::ZERO, 0.0).inverse().transform_vector3(offset)
    } else { Vec3::ZERO };
    let meta = entry.resource_id.map(|id| &assets.resources.get(id).meta);
    //无挂点的箱柜沿用模型原始朝向，锁扣、内部货位与摆放箭头共用这一变换。
    let basis = if entry.is_chair || entry.category == sh_assets::catalog::CatalogCategory::Bed
        || !anchored && meta.is_some_and(|m| m.storage.is_some()) { Vec3::ONE } else { axes };
    let mut local = local;
    if meta.and_then(|m| m.furniture.as_ref()).is_some_and(|s| s.wall_sign) {
        //招牌以靠墙的托架末端为准，牌面从墙体向外伸，避免模型居中后半截埋墙。
        let back = mesh.vertices.iter().chain(&clear.vertices).map(|v| v.position[2] * basis.z).fold(f32::NEG_INFINITY, f32::max);
        if back.is_finite() { local.z = 0.5 / entry.scale - back; }
    }
    for v in mesh.vertices.iter_mut().chain(&mut clear.vertices) {
        v.position = (Vec3::from(v.position) * basis + local).to_array();
        v.normal = (Vec3::from(v.normal) * basis).to_array();
    }
    let slots = Mat4::from_scale_rotation_translation(basis, glam::Quat::IDENTITY, local - center * basis);
    Ok((mesh, clear, slots))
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

//单个矩阵填充体素的包围盒（渲染坐标，未减枢轴），空矩阵返回 None。
fn matrix_bounds(matrix: &QbMatrix) -> Option<(Vec3, Vec3)> {
    let [sx, sy, sz] = matrix.size;
    let (mut lo, mut hi) = (IVec3::splat(i32::MAX), IVec3::splat(i32::MIN));
    let mut any = false;
    for qz in 0..sz as i32 {
        for qy in 0..sy as i32 {
            for qx in 0..sx as i32 {
                if matrix.get(qx as u32, qy as u32, qz as u32)[3] == 0 { continue; }
                let cell = IVec3::new(matrix.pos.x + qx, matrix.pos.y + qy, -(matrix.pos.z + qz + 1));
                lo = lo.min(cell);
                hi = hi.max(cell);
                any = true;
            }
        }
    }
    any.then(|| (lo.as_vec3(), hi.as_vec3()))
}

//部分移植家具（如 cm 的推拉门）动画帧记录的是部件中心的绝对位置，
//而原版约定为相对骨架原点的位移；这里按首帧偏差与摆放包围盒识别这类骨架。
fn absolute_rig(entry: &CatalogEntry, rig: &RigSkeleton, clip: &RigAnimation, qb: &QbModel) -> bool {
    let root = rig.root_pivot;
    let root_anim = clip.sample_bone_mode("root", 0.0, false).map(|p| p.pos).unwrap_or(Vec3::ZERO);
    let mut dev = 0.0f32;
    for (bone, &skel) in &rig.bones {
        if bone == "root" { continue; }
        let Some(pose) = clip.sample_bone_mode(bone, 0.0, false) else { continue };
        let expect = skel - root + root_anim;
        dev = dev.max((pose.pos - expect).abs().max_element());
    }
    if dev <= 1.0 { return false; }
    let origin = entry.model_origin / entry.scale;
    let mut old = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    let mut abs = old;
    let mut any = false;
    for matrix in &qb.matrices {
        let bone = normalize_bone_name(&matrix.name);
        let Some(pose) = clip.sample_bone_mode(bone, 0.0, false) else { continue };
        let Some(&skel) = rig.bones.get(bone) else { continue };
        let Some((lo, hi)) = matrix_bounds(matrix) else { continue };
        any = true;
        let anim = pose.pos;
        old.0 = old.0.min(lo + anim - skel - origin);
        old.1 = old.1.max(hi + anim - skel - origin);
        let center = (lo + hi + Vec3::ONE) * 0.5;
        abs.0 = abs.0.min(lo + anim - center);
        abs.1 = abs.1.max(hi + anim - center);
    }
    if !any { return false; }
    let scale = entry.scale;
    let y0 = abs.0.y * scale;
    if !(-0.05..=0.25).contains(&y0) { return false; }
    let abs_center = Vec3::new((abs.0.x + abs.1.x) * 0.5, 0.0, (abs.0.z + abs.1.z) * 0.5) * scale;
    let old_center = Vec3::new((old.0.x + old.1.x) * 0.5, 0.0, (old.0.z + old.1.z) * 0.5) * scale;
    abs_center.length() < old_center.length()
}

//先取出各部件的局部网格，再按原始枢轴组合为静止模型。
fn combine(
    assets: &AssetDatabase, entry: &CatalogEntry, rig: Option<&RigSkeleton>, clips: &[&RigAnimation],
    mut part_ready: impl FnMut(&str, &MeshData, &MeshData),
) -> Result<(MeshData, MeshData, bool), String> {
    let qb = fixture_model(assets, entry)?;
    let remap = entry.material_remap.as_ref();
    let origin = entry.model_origin / entry.scale;
    let absolute = match (rig, clips.first()) {
        (Some(rig), Some(clip)) => absolute_rig(entry, rig, clip, &qb),
        _ => false,
    };
    let mut preview = MeshData::default();
    let mut translucent = MeshData::default();
    for matrix in &qb.matrices {
        let Some(rig) = rig else {
            let (part, clear) = build_qb_matrix_mesh_material(matrix, origin, remap);
            append_mesh(&mut preview, &part);
            append_mesh(&mut translucent, &clear);
            continue;
        };
        let bone = normalize_bone_name(&matrix.name);
        let pivot = if absolute {
            let Some((lo, hi)) = matrix_bounds(matrix) else { continue };
            (lo + hi + Vec3::ONE) * 0.5
        } else {
            *rig.bones.get(bone).ok_or_else(|| lang::trf("client.model_cache.widget_lack_parts_bones", &[format_args!("{}", matrix.name)]))?
        };
        let (mut part, mut clear) = build_qb_matrix_mesh_material(matrix, pivot, remap);
        if part.indices.is_empty() && clear.indices.is_empty() { continue; }
        if clips.iter().any(|clip| !clip.has_complete_track(bone)) {
            return Err(lang::trf("client.model_cache.animation_parts_accessories_missing_key", &[format_args!("{bone}")]));
        }
        part_ready(bone, &part, &clear);
        let pose = clips[0].sample_bone(bone, 0.0).expect_text("client.model_cache.momentum_tracks_accessories_verified");
        let offset = if absolute { pose.pos } else { pose.pos - origin };
        let first = Mat4::from_scale_rotation_translation(pose.scale, pose.rot, offset);
        for v in part.vertices.iter_mut().chain(clear.vertices.iter_mut()) {
            v.position = first.transform_point3(v.position.into()).to_array();
            v.normal = first.transform_vector3(v.normal.into()).normalize().to_array();
        }
        append_mesh(&mut preview, &part);
        append_mesh(&mut translucent, &clear);
    }
    Ok((preview, translucent, absolute))
}

//同一款门共用门框、各扇门板和开关动画，实例只保存动作起点。
pub(crate) struct DoorModel {
    pub parts: Vec<RiggedPart>,
    origin: Vec3,
    absolute: bool,
    open: RigAnimation,
    close: RigAnimation,
}

impl DoorModel {
    //待安装模型使用关门姿态，开关动作各自读取帧数。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry, spec: &DoorSpec)
        -> Result<(GpuMesh, Option<GpuMesh>, Self), String> {
        let rig = assets.load_rig(&spec.rig).map_err(|e| e.to_string())?;
        let folder = spec.rig.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.door_skeleton_path_missing_directory", &[format_args!("{}", spec.rig)]))?.0;
        let load = |action: &str| {
            let path = animation_path(assets, &spec.effect(action), folder)?;
            assets.load_animation(action, &path).map_err(|e| e.to_string())
        };
        let closed = load("closed")?;
        let open = load("open")?;
        let close = load("close")?;
        let (mesh, translucent, parts, absolute) = parts(device, assets, entry, Some(&rig), &[&closed, &open, &close])?;
        Ok((mesh, translucent, Self { parts, origin: entry.model_origin / entry.scale, absolute, open, close }))
    }

    //打开后保持末帧，关闭动作结束后重新使用合并的静态网格。
    pub fn pose(&self, open: bool, elapsed: f32) -> Option<impl Fn(&str) -> Mat4 + '_> {
        if !open && elapsed >= self.close.duration_sec() { return None; }
        let clip = if open { &self.open } else { &self.close };
        Some(move |bone: &str| {
            let pose = clip.sample_bone_mode(bone, elapsed, false).expect_text("client.model_cache.door_animation_missing_verified_widgets");
            let offset = if self.absolute { pose.pos } else { pose.pos - self.origin };
            Mat4::from_scale_rotation_translation(pose.scale, pose.rot, offset)
        })
    }
}
