use super::{GpuMesh, InstancedDraw, post::SCENE_FORMAT};
use crate::camera::Frustum;
use glam::{Mat4, Vec3};
use wgpu as gpu;

//倒影使用独立的颜色和深度，不参与主画面的拾取和深度测试。
pub(super) struct Mirror {
    pub(super) color: gpu::TextureView,
    depth: gpu::TextureView,
    levels: Vec<(f32, f32)>,
    height: f32,
    weight: f32,
}

impl Mirror {
    //常规分辨率保持逐像素精度，4K 下镜像按 1440 行绘制。
    pub(super) fn new(device: &gpu::Device, width: u32, height: u32) -> Self {
        let h = height.min(1440);
        let w = (width * h).div_ceil(height);
        let make = |label, format, usage| {
            device
                .create_texture(&gpu::TextureDescriptor {
                    label: Some(label),
                    size: gpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format,
                    usage: gpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            color: make("mirror_color", SCENE_FORMAT, gpu::TextureUsages::TEXTURE_BINDING),
            depth: make("mirror_depth", gpu::TextureFormat::Depth32Float, gpu::TextureUsages::empty()),
            levels: Vec::new(),
            height: -1.0,
            weight: 0.0,
        }
    }

    //同水位的区块合并计分，另一片水域明显占优时才切换，避免跨区块反复跳动。
    pub(super) fn surface<'a>(&mut self, water: impl Iterator<Item = &'a GpuMesh>, eye: Vec3, dt: f32) -> (f32, f32) {
        self.levels.clear();
        for mesh in water {
            let h = mesh.model_max.y;
            if h >= eye.y {
                continue;
            }
            let size = mesh.model_max - mesh.model_min;
            let center = (mesh.model_min + mesh.model_max) * 0.5;
            let area = size.x * size.z / eye.distance_squared(center).max(1.0);
            if area == 0.0 {
                continue;
            }
            if let Some((_, score)) = self.levels.iter_mut().find(|(level, _)| *level == h) {
                *score += area;
            } else {
                self.levels.push((h, area));
            }
        }
        let mut next = -1.0;
        let mut best = 0.0;
        for &(h, area) in &self.levels {
            let score = if h == self.height { area * 1.35 } else { area };
            if score > best {
                next = h;
                best = score;
            }
        }
        //切换前先淡回屏幕空间反射。直接插值高度会让倒影悬离岸线。
        let step = (dt * 7.0).min(1.0);
        if next < 0.0 || self.height >= eye.y {
            self.height = -1.0;
            self.weight = 0.0;
        } else if self.height < 0.0 || self.height == next {
            self.height = next;
            self.weight = (self.weight + step).min(1.0);
        } else {
            self.weight = (self.weight - step).max(0.0);
            if self.weight == 0.0 {
                self.height = next;
            }
        }
        (self.height, self.weight)
    }

    //只反射实体，剔除水下区块和镜像视锥外的地形。透明区域由水面着色器填入天空。
    pub(super) fn draw(
        &self,
        encoder: &mut gpu::CommandEncoder,
        pipeline: &gpu::RenderPipeline,
        frame: &gpu::BindGroup,
        instances: &gpu::Buffer,
        draws: &[InstancedDraw<'_>],
        vp: Mat4,
        height: f32,
    ) -> usize {
        let mirror = Mat4::from_translation(Vec3::Y * (2.0 * height)) * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0));
        let frustum = Frustum::from_view_proj(vp * mirror);
        let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
            label: Some("water_mirror"),
            color_attachments: &[Some(gpu::RenderPassColorAttachment {
                view: &self.color,
                resolve_target: None,
                ops: gpu::Operations { load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT), store: gpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(gpu::RenderPassDepthStencilAttachment {
                view: &self.depth,
                depth_ops: Some(gpu::Operations { load: gpu::LoadOp::Clear(1.0), store: gpu::StoreOp::Discard }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, frame, &[]);
        pass.set_vertex_buffer(1, instances.slice(..));
        let mut count = 0;
        for draw in draws {
            let mesh = draw.mesh;
            if draw.instances.start == 0
                && (mesh.model_max.y <= height || !frustum.intersects_aabb(mesh.model_min, mesh.model_max))
            {
                continue;
            }
            pass.set_vertex_buffer(0, mesh.vertex_buffer.slice(..));
            pass.set_index_buffer(mesh.index_buffer.slice(..), gpu::IndexFormat::Uint32);
            pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            count += 1;
        }
        count
    }
}
