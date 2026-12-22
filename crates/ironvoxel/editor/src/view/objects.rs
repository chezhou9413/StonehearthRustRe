use crate::map::{Level, objects::Shape};
use glam::{IVec3, Vec2, Vec3};
use ironvoxel::mesh::{FACES, quad_indices};
use ironvoxel_render::{GpuMesh, InstancedDraw, mesh::{InstanceRaw, MeshData, VoxelVertex}};
use std::{collections::{BTreeMap, HashSet}, sync::Arc};

//模型网格和拾取使用同一组实心体素，复制物体不会重复上传网格。
struct Asset {
    shape: Arc<Shape>,
    filled: HashSet<IVec3>,
    mesh: GpuMesh,
}

impl Asset {
    //略去内部面，按相邻体素计算顶点遮蔽。
    fn upload(device: &wgpu::Device, shape: &Arc<Shape>) -> Self {
        let filled: HashSet<_> = shape.cells.iter().map(|(p, _)| *p).collect();
        let mut data = MeshData::default();
        for &(p, rgb) in &shape.cells {
            let color = rgb.map(|v| (v as f32 / 255.0).powf(2.2));
            for face in &FACES {
                let adjacent = p + IVec3::from_array(face.normal);
                if filled.contains(&adjacent) { continue; }
                let ao = face.ao_levels(|d| filled.contains(&(adjacent + d))).map(|v| 1.0 - v as f32 * 0.15);
                let normal = face.normal.map(|n| n as f32);
                let corners = face.positions(p.as_vec3(), p.as_vec3() + Vec3::ONE);
                data.indices.extend(quad_indices(data.vertices.len() as u32, ao));
                data.vertices.extend(corners.into_iter().zip(ao).map(|(position, light)| {
                    VoxelVertex { position, normal, color, ao_spec: [light, 0.0] }
                }));
            }
        }
        Self { shape: shape.clone(), filled, mesh: GpuMesh::upload(device, &data, "场景物体") }
    }
}

#[derive(Default)]
pub(super) struct Models(BTreeMap<String, Asset>);

impl Models {
    //仅在切换场景或导入新模型时更新缓存。
    pub fn sync(&mut self, device: &wgpu::Device, level: &Level) {
        self.0.retain(|key, asset| level.objects.models.get(key).is_some_and(|m| Arc::ptr_eq(m, &asset.shape)));
        for (name, shape) in &level.objects.models {
            if !self.0.contains_key(name) { self.0.insert(name.clone(), Asset::upload(device, shape)); }
        }
    }

    //高亮选中实例，和地形共用深度、光照及阴影。
    pub fn append<'a>(&'a self, map: &Level, instances: &mut Vec<InstanceRaw>, draws: &mut Vec<InstancedDraw<'a>>) {
        for (i, item) in map.objects.items.iter().enumerate() {
            if (item.at - map.focus).abs().max_element() > 540.0 { continue; }
            let asset = &self.0[&item.model];
            let model = item.transform(&asset.shape, map.anchor()).to_cols_array_2d();
            let mut tint = Vec3::from_array(item.tint);
            if map.objects.selected == Some(i) { tint *= Vec3::new(1.6, 1.28, 0.55); }
            let start = instances.len() as u32;
            instances.push(InstanceRaw { model, tint: tint.extend(0.0).to_array() });
            draws.push(InstancedDraw::new(&asset.mesh, start..start + 1));
        }
    }
}

impl super::View {
    //先截断地形后面的射线，在物体局部空间只遍历包围盒内的体素。
    pub(crate) fn pick_object(&self, map: &Level, pixel: Vec2) -> Option<usize> {
        if self.options.size.contains(&0) { return None; }
        let size = Vec2::from_array(self.options.size.map(|n| n as f32));
        let (origin, direction) = ironvoxel_render::camera::screen_ray(self.camera(map).2, pixel, size);
        let anchor = map.anchor();
        let mut limit = ironvoxel::trace_cells(origin, direction, 540.0, |p| {
            map.stream.loaded().cell(p + anchor).is_some_and(|m| m != 0)
        }).map_or(540.0, |hit| hit.distance);
        let mut selected = None;
        for (i, obj) in map.objects.items.iter().enumerate() {
            let Some(asset) = self.objects.0.get(&obj.model) else { continue };
            let inverse = obj.transform(&asset.shape, anchor).inverse();
            let start = inverse.transform_point3(origin);
            let ray = inverse.transform_vector3(direction);
            let (mut near, mut far) = (0.0_f32, limit);
            for k in 0..3 {
                let end = asset.shape.size[k] as f32;
                if ray[k].abs() < 1e-6 {
                    if !(0.0..end).contains(&start[k]) { far = -1.0; break; }
                } else {
                    let a = -start[k] / ray[k];
                    let b = (end - start[k]) / ray[k];
                    near = near.max(a.min(b));
                    far = far.min(a.max(b));
                }
            }
            if near >= far { continue; }
            let from = start + ray * near;
            if let Some(hit) = ironvoxel::trace_cells(from, ray, (far - near) * ray.length(),
                |p| asset.filled.contains(&p)) {
                limit = near + hit.distance / ray.length();
                selected = Some(i);
            }
        }
        selected
    }
}
