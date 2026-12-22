use super::{Terrain, Views, solid::mesh_with_border};
use crate::{InstancedDraw, camera::Frustum, mesh::InstanceRaw};
use glam::{IVec3, Mat4, Vec3};
use ironvoxel::{physics::Bounds, Chunk, CHUNK_SIZE, stream::REGION_SIZE};
use ironvoxel::stream::{RegionKey, Stream};
use std::collections::BTreeMap;

//一张地图的驻留区域对应独立网格缓存，切图和移出范围时释放显存。
#[derive(Default)]
pub struct PagedTerrain {
    regions: BTreeMap<RegionKey, (Terrain, bool)>,
    occluders: Vec<Bounds>,
    eye: Vec3,
    camera: Option<Frustum>,
    shadow: Option<Frustum>,
}

impl PagedTerrain {
    //相机矩阵已相对锚点重建，网格保持区域局部坐标。重设锚点只改变实例平移。
    pub fn sync<T: Copy + Eq + Send + Sync + 'static>(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        stream: &mut Stream<T>,
        anchor: IVec3,
        eye: Vec3,
        camera: Mat4,
        shadow: Option<Mat4>,
        air: T,
        color: impl Fn(T) -> [f32; 3] + Sync,
    ) {
        self.eye = eye;
        self.camera = Some(Frustum::from_view_proj(camera));
        self.shadow = shadow.map(Frustum::from_view_proj);
        self.occluders.clear();
        let loaded = stream.loaded();
        self.regions.retain(|key, _| loaded.contains(*key));
        let mut budget = super::UploadBudget::new();
        for (key, world) in loaded.iter() {
            let origin = key.origin();
            let model = Mat4::from_translation((origin.as_dvec3() - anchor.as_dvec3()).as_vec3());
            let scene = Frustum::from_view_proj(camera * model);
            let light = shadow.map(|vp| Frustum::from_view_proj(vp * model));
            let offset = model.w_axis.truncate();
            let distance = (offset + Vec3::splat(REGION_SIZE as f32 * 0.5)).distance(eye);
            let (terrain, distant) = self.regions.entry(key).or_default();
            //两个切换距离形成滞回带，避免镜头在阈值附近反复重建。
            let far = distance > if *distant { 144.0 } else { 176.0 };
            if far != *distant {
                *distant = far;
                *terrain = Terrain::default();
            }
            if distance < 112.0 {
                for (i, chunk) in world.chunks().iter().enumerate() {
                    if matches!(chunk, Chunk::Uniform(value) if *value != air) {
                        let min = offset + Vec3::from_array(world.grid().coords(i).map(|n| (n * CHUNK_SIZE) as f32));
                        self.occluders.push(Bounds { min, max: min + Vec3::splat(CHUNK_SIZE as f32) });
                    }
                }
            }
            terrain.invalidate(world);
            terrain.sync_batch(
                device,
                queue,
                world,
                Views { scene: &scene, shadow: light.as_ref(), mirror: false, focus: eye - offset, preload_radius: 0.0 },
                |chunk| !matches!(chunk, Chunk::Uniform(value) if *value == air),
                |i, _| {
                    let solid = mesh_with_border(world, i, air, &color, far, |p| {
                        loaded.cell(IVec3::new(
                            origin.x.checked_add(p.x)?,
                            origin.y.checked_add(p.y)?,
                            origin.z.checked_add(p.z)?,
                        ))
                    });
                    (solid, Default::default())
                },
                |_| {},
                &mut budget,
            );
        }
        //仅以最近的完整实心块为遮挡体。阴影另行裁剪。
        if self.occluders.len() > 12 {
            self.occluders.select_nth_unstable_by(12, |a,b| {
                let dist = |v: &Bounds| ((v.max + v.min) * 0.5).distance_squared(eye);
                dist(a).total_cmp(&dist(b))
            });
            self.occluders.truncate(12);
        }
        stream.finish_sync();
    }

    //按需重绘的窗口在所有分区上传完成后才可以休眠。
    pub fn has_pending(&self) -> bool {
        self.regions.values().any(|(terrain, _)| terrain.has_pending())
    }

    //一个区域内的所有区块共用一条实例数据，切换锚点不会重新上传顶点。
    pub fn draws<'a>(&'a self, anchor: IVec3, instances: &mut Vec<InstanceRaw>,
        shadows: &mut Vec<InstancedDraw<'a>>) -> Vec<InstancedDraw<'a>> {
        let mut draws = Vec::new();
        for (key, (terrain, _)) in &self.regions {
            if terrain.solids().is_empty() {
                continue;
            }
            let i = instances.len() as u32;
            instances.push(InstanceRaw {
                model: Mat4::from_translation((key.origin().as_dvec3() - anchor.as_dvec3()).as_vec3())
                    .to_cols_array_2d(),
                tint: [1.0, 1.0, 1.0, 0.0],
            });
            let offset = (key.origin().as_dvec3() - anchor.as_dvec3()).as_vec3();
            for mesh in terrain.solids().values() {
                let bounds = Bounds { min: mesh.model_min + offset, max: mesh.model_max + offset };
                if self.camera.as_ref().is_some_and(|f| f.intersects_aabb(bounds.min, bounds.max))
                    && !self.occluders.iter().any(|block| block.hides(self.eye, bounds)) {
                    draws.push(InstancedDraw::new(mesh, i..i + 1));
                }
                if self.shadow.as_ref().is_some_and(|f| f.intersects_aabb(bounds.min, bounds.max)) {
                    shadows.push(InstancedDraw::new(mesh, i..i + 1));
                }
            }
        }
        draws
    }
}
