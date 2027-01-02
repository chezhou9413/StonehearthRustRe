use sh_assets::i18n as lang;
use std::collections::BTreeMap;

use egui::{ColorImage, Context, TextureHandle, TextureOptions};
use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, building_template::CompiledBlueprint};

use crate::mesh::{MeshData, build_template_mesh};
use super::{FaceBasis, PORTRAIT_H, PORTRAIT_W, PortraitRenderer, rasterize_face};

impl PortraitRenderer {
    //与地图预览共用建筑外表面和配件模型，同类家具在一张模板内只解析一次。
    pub fn render_blueprint(&mut self, ctx: &Context, assets: &AssetDatabase, bp: &CompiledBlueprint) -> Option<TextureHandle> {
        if bp.voxels.is_empty() && bp.fixtures.is_empty() { return None; }
        let (mut min, mut max) = (Vec3::ZERO, bp.size.as_vec3());
        let mut placements = BTreeMap::new();
        for f in &bp.fixtures {
            let Some(entry) = assets.catalog.get(&f.uri) else {
                log::warn!("{}", lang::trf("client.portrait_renderer.templates_parts_were_included_directory", &[format_args!("{}", bp.display_name), format_args!("{}", f.uri)]));
                continue;
            };
            if let Some(spec) = entry.resource_id.and_then(|id| assets.resources.get(id).meta.furniture.as_ref()) {
                let (lo, hi) = spec.exact_bounds(f.rotation_deg);
                min = min.min(f.local_pos.as_vec3() + lo);
                max = max.max(f.local_pos.as_vec3() + hi);
            }
            let yaw = (f.rotation_deg as f32).to_radians();
            let center = f.local_pos.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let pos = assets.resources.fixture_position(&f.uri, center, yaw);
            let transform = crate::model_cache::fixture_transform(Some(entry), pos, yaw);
            let (_, instances) = placements.entry(&f.uri).or_insert_with(|| (entry, Vec::new()));
            instances.push(transform);
        }
        let view = projection(min, max);
        self.rgba_buf.fill(0);
        self.z_buf.fill(f32::NEG_INFINITY);
        if !bp.voxels.is_empty() {
            self.blueprint_faces(&build_template_mesh(bp, crate::terrain_vision::BuildingVision::Normal).0, view);
        }
        for (uri, (entry, instances)) in placements {
            match crate::model_cache::preview_mesh(assets, entry) {
                Ok(mesh) => {
                    for model in instances { self.blueprint_faces(&mesh, view * model); }
                }
                Err(e) => log::warn!("{}", lang::trf("client.portrait_renderer.could_preview_fixture_template", &[format_args!("{}", bp.display_name), format_args!("{uri}"), format_args!("{e}")])),
            }
        }
        let image = ColorImage::from_rgba_unmultiplied([PORTRAIT_W, PORTRAIT_H], &self.rgba_buf);
        Some(ctx.load_texture(format!("blueprint:{}", bp.id), image, TextureOptions::LINEAR))
    }

    //每四个连续顶点表示一个体素表面。墙体、门框和家具共用深度缓冲，室内物件不会穿墙。
    fn blueprint_faces(&mut self, mesh: &MeshData, transform: Mat4) {
        for face in mesh.vertices.chunks_exact(4) {
            let normal = transform.transform_vector3(face[0].normal.into());
            if normal.z <= 0.0 { continue; }
            let start = transform.transform_point3(face[0].position.into());
            let u = transform.transform_point3(face[1].position.into()) - start;
            let v = transform.transform_point3(face[3].position.into()) - start;
            if (u.x * v.y - u.y * v.x).abs() < f32::EPSILON { continue; }
            let center = start + 0.5 * (u + v);
            let light = if normal.y < 0.0 { [1.10, 1.08, 1.05] }
                else if normal.x > 0.0 { [0.85, 0.85, 0.88] } else { [1.02, 1.01, 1.00] };
            let basis = FaceBasis::new((0.0, 0.0, 0.0), (u.x, u.y), (v.x, v.y), u.z, v.z, light);
            let color = face[0].color.map(egui::ecolor::gamma_u8_from_linear_f32);
            let ao = face.iter().map(|v| v.ao_spec[0]).sum::<f32>() * 0.25;
            rasterize_face(&mut self.rgba_buf, &mut self.z_buf, center.x, center.y, center.z, color, ao, &basis);
        }
    }
}

//配件向墙外凸出或高于楼板时，按整体投影范围缩放并居中。
fn projection(min: Vec3, max: Vec3) -> Mat4 {
    let (sy, cy) = 0.65_f32.sin_cos();
    let (sp, cp) = 0.52_f32.sin_cos();
    let size = max - min;
    let width = size.x * cy + size.z * sy;
    let height = size.y * cp + (size.x * sy + size.z * cy) * sp;
    let s = 0.90 * (PORTRAIT_W as f32 / width).min(PORTRAIT_H as f32 / height);
    let view = Mat4::from_cols(
        Vec3::new(s * cy, s * sp * sy, cp * sy).extend(0.0),
        Vec3::new(0.0, -s * cp, sp).extend(0.0),
        Vec3::new(-s * sy, s * sp * cy, cp * cy).extend(0.0),
        Vec3::new(PORTRAIT_W as f32 * 0.5, PORTRAIT_H as f32 * 0.5, 0.0).extend(1.0),
    );
    view * Mat4::from_translation(-0.5 * (max + min))
}
