use sh_assets::i18n as lang;
use super::{GpuMesh, MeshData, append_mesh, build_qb_matrix_mesh};
use glam::{Mat3, Quat, Vec3};
use sh_assets::AssetDatabase;
use std::collections::HashMap;
use std::sync::Arc;

//保留实体自身的枢轴与挂点，不将飞行模型按落地家具居中。
#[derive(Default)]
pub(crate) struct Visual {
    pub mesh: Option<String>,
    pub shot: Option<sh_assets::rig::RigAnimation>,
    pub effect: Option<String>,
    pub attachment: Vec3,
    //模型沿局部正 Z（飞行方向）从枢轴伸出的长度，插地时用来把箭身回拉到地面之上。
    pub reach: f32,
}

//模型导入已反转一次 Z 轴。让局部正 Z 指向运动方向，避免反向时绕长轴翻滚。
pub(crate) fn rotation(direction: Vec3) -> Quat {
    let Some(forward) = direction.try_normalize() else { return Quat::IDENTITY };
    let right = Vec3::Y.cross(forward).try_normalize().unwrap_or(Vec3::X);
    let up = forward.cross(right);
    Quat::from_mat3(&Mat3::from_cols(right, up, forward))
}

//启动和切换内容包时一次读取各类飞行实体。纯粒子实体不按同名文件猜测模型。
pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, uri: &str,
    meshes: &mut HashMap<String, Option<Arc<GpuMesh>>>) -> Visual {
    let doc = match assets.registry.load_merged_json(&assets.vfs, uri) {
        Ok(doc) => doc,
        Err(e) => { log::error!("{}", lang::trf("client.model_cache.could_read_flight_entity", &[format_args!("{uri}"), format_args!("{e}")])); return Visual::default(); }
    };
    let data = &doc["components"];
    let mut visual = Visual {
        effect: data["effect_list"]["default"].as_str().map(str::to_owned),
        ..Default::default()
    };
    let Some(paths) = data["model_variants"]["default"]["models"].as_array() else { return visual };
    let scale = data["render_info"]["scale"].as_f64().unwrap_or(0.1) as f32;
    let xyz = |axis: &str| data["mob"]["model_origin"][axis].as_f64().unwrap_or(0.0) as f32;
    let origin = Vec3::new(xyz("x"), xyz("y"), xyz("z"));
    let mut mesh = MeshData::default();
    let mut reach: f32 = 0.0;
    for path in paths.iter().filter_map(|p| p.as_str()) {
        let model = match assets.load_qb(path) {
            Ok(model) => model,
            Err(e) => { log::error!("{}", lang::trf("client.model_cache.could_read_flight_model", &[format_args!("{path}"), format_args!("{e}")])); continue; }
        };
        for matrix in &model.matrices {
            if matrix.name == "attPoint" {
                //空矩阵用起始格标记挂点，不能把整条空轴的包围盒算入模型。
                let center = matrix.pos.as_vec3() + Vec3::splat(0.5);
                visual.attachment = center * Vec3::new(scale, scale, -scale) + origin;
                continue;
            }
            let mut part = build_qb_matrix_mesh(matrix, Vec3::ZERO);
            for vertex in &mut part.vertices {
                vertex.position = (Vec3::from_array(vertex.position) * scale + origin).to_array();
                reach = reach.max(vertex.position[2]);
            }
            append_mesh(&mut mesh, &part);
        }
    }
    visual.reach = reach;
    if !mesh.vertices.is_empty() {
        meshes.insert(uri.to_owned(), Some(Arc::new(GpuMesh::upload(device, &mesh, uri))));
        visual.mesh = Some(uri.to_owned());
    }
    visual
}
