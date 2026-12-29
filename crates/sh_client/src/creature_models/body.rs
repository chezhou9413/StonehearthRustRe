use sh_assets::i18n as lang;
use std::collections::HashMap;
use std::ops::Range;
use sh_assets::{AssetDatabase, qb::QbMatrix, rig::{RigSkeleton, normalize_bone_name}};
use crate::mesh::{MeshData, build_qb_matrix_mesh};
use crate::model_cache::RiggedPart;
use crate::renderer::GpuMesh;

//基础身体与每个可选部件按同一骨架拆分，返回它们在共享网格中的范围。
pub(super) fn append(device: &wgpu::Device, assets: &AssetDatabase, rig: &RigSkeleton,
    path: &str, parts: &mut Vec<RiggedPart>) -> Option<Range<usize>> {
    let model = match assets.load_qb(path) {
        Ok(model) => model,
        Err(err) => {
            log::warn!("{}", lang::trf("client.creature_models.read_biological_models_failed", &[format_args!("{path}"), format_args!("{err}")]));
            return None;
        }
    };
    //优先匹配完整骨名。象鼻的 trunk_0 到 trunk_4 各自有独立关节。
    let lower_map: HashMap<String, String> = rig
        .bones
        .keys()
        .map(|k| (k.to_ascii_lowercase(), k.clone()))
        .collect();

    let mut grouped: HashMap<String, Vec<QbMatrix>> = HashMap::new();
    for m in model.matrices {
        let raw = m.name.as_str();
        let stripped = normalize_bone_name(raw);
        let norm = if rig.bones.contains_key(raw) {
            raw
        } else if rig.bones.contains_key(stripped) {
            stripped
        } else {
            normalize_bone_name(stripped)
        };
        let fallback_alias = match norm {
            "hat" | "helmet" | "hood" | "rightEar" | "leftEar" | "jaw" => "head",
            "tail" => "pelvis",
            "chest" => "torso",
            other => other,
        };
        let bone = if rig.bones.contains_key(norm) {
            norm.to_string()
        } else if let Some(exact) = lower_map.get(&norm.to_ascii_lowercase()) {
            exact.clone()
        } else if rig.bones.contains_key(fallback_alias) {
            fallback_alias.to_string()
        } else if let Some(exact) = lower_map.get(&fallback_alias.to_ascii_lowercase()) {
            exact.clone()
        } else {
            "root".to_string()
        };
        grouped.entry(bone).or_default().push(m);
    }

    let start = parts.len();
    for (bone_name, matrices) in grouped {
        let pivot = rig
            .bones
            .get(&bone_name)
            .copied()
            .unwrap_or(rig.root_pivot);
        let mut combined = MeshData::default();
        for m in &matrices {
            let sub = build_qb_matrix_mesh(m, pivot);
            let base = combined.vertices.len() as u32;
            combined.vertices.extend_from_slice(&sub.vertices);
            combined.indices.extend(sub.indices.iter().map(|i| i + base));
        }
        if !combined.indices.is_empty() {
            let mesh = GpuMesh::upload(device, &combined, &format!("creature_{bone_name}"));
            parts.push(RiggedPart { bone_name, mesh, translucent: None });
        }
    }
    if parts.len() == start {
        log::warn!("{}", lang::trf("client.creature_models.biomodels_drawable_grid", &[format_args!("{path}")]));
        return None;
    }
    Some(start..parts.len())
}
