use glam::{Mat4, Vec2, Vec3};
use wgpu::util::DeviceExt;

//一条绘制指令共享一个方块几何体，预览与主场景的相机和深度互相独立。
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Block {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub color: [u8; 4],
}

//给定目标、可见宽度和俯仰方向构造正交视图。
pub fn camera(focus: Vec3, width: f32, aspect: f32, yaw: f32, pitch: f32) -> Mat4 {
    let (s, c) = yaw.sin_cos();
    let (rise, forward) = pitch.sin_cos();
    let eye = focus + Vec3::new(forward * s, rise, forward * c) * width * 2.0;
    let half = width * 0.5;
    Mat4::orthographic_rh(-half, half, -half / aspect, half / aspect, 0.0, width * 4.0)
        * Mat4::look_at_rh(eye, focus, Vec3::Y)
}

//拾取沿用实际投影。逐轴收窄射线在方块内的区间，平行边界不参与除法。
pub fn pick(matrix: Mat4, cursor: Vec2, size: Vec2, blocks: &[Block]) -> Option<usize> {
    let (origin, dir) = crate::camera::screen_ray(matrix, cursor, size);
    let mut distance = f32::INFINITY;
    let mut best = None;
    'blocks: for (i, block) in blocks.iter().enumerate() {
        let delta = Vec3::from_array(block.center) - origin;
        let half = Vec3::from_array(block.size) * 0.5;
        let mut near = 0.0_f32;
        let mut far = distance;
        for axis in 0..3 {
            if dir[axis].abs() < 1e-7 {
                if delta[axis].abs() > half[axis] { continue 'blocks; }
                continue;
            }
            let a = (delta[axis] - half[axis]) / dir[axis];
            let b = (delta[axis] + half[axis]) / dir[axis];
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near > far { continue 'blocks; }
        }
        if near < distance {
            distance = near;
            best = Some(i);
        }
    }
    best
}

//窗口只在尺寸变化时重建目标，方块缓冲按实际峰值扩容。
pub struct Viewport {
    pipeline: wgpu::RenderPipeline,
    camera: wgpu::Buffer,
    bindings: wgpu::BindGroup,
    instances: wgpu::Buffer,
    size: [u32; 2],
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
}

impl Viewport {
    //按窗口的物理像素分配颜色与深度附件。
    fn targets(device: &wgpu::Device, [width, height]: [u32; 2]) -> (wgpu::TextureView, wgpu::TextureView) {
        let make = |format, usage| device.create_texture(&wgpu::TextureDescriptor {
            label: Some("IronVoxel viewport"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: 1, sample_count: 1, dimension: wgpu::TextureDimension::D2,
            format, usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage, view_formats: &[],
        }).create_view(&Default::default());
        (make(wgpu::TextureFormat::Rgba8Unorm, wgpu::TextureUsages::TEXTURE_BINDING),
         make(wgpu::TextureFormat::Depth32Float, wgpu::TextureUsages::empty()))
    }

    //独立视口不要求主场景、后处理或游戏资源。
    pub fn new(device: &wgpu::Device, size: [u32; 2]) -> Self {
        let shader = device.create_shader_module(wgpu::include_wgsl!("viewport.wgsl"));
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("IronVoxel viewport"), layout: None,
            vertex: wgpu::VertexState {
                module: &shader, entry_point: Some("vs"), compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: size_of::<Block>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Unorm8x4],
                }],
            },
            primitive: Default::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float, depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(), bias: Default::default(),
            }),
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader, entry_point: Some("fs"), compilation_options: Default::default(),
                targets: &[Some(wgpu::TextureFormat::Rgba8Unorm.into())],
            }),
            multiview: None, cache: None,
        });
        let camera = device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: 64, mapped_at_creation: false,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let bindings = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None, layout: &pipeline.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: camera.as_entire_binding() }],
        });
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: None, size: 0, mapped_at_creation: false,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        });
        let (color, depth) = Self::targets(device, size);
        Self { pipeline, camera, bindings, instances, size, color, depth }
    }

    //上传方块和视图矩阵，把离屏绘制加入宿主已有的命令编码器。
    pub fn draw(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder,
        size: [u32; 2], view: Mat4, blocks: &[Block]) -> &wgpu::TextureView {
        if self.size != size {
            (self.color, self.depth) = Self::targets(device, size);
            self.size = size;
        }
        queue.write_buffer(&self.camera, 0, bytemuck::cast_slice(&view.to_cols_array()));
        let data = bytemuck::cast_slice(blocks);
        if self.instances.size() < data.len() as u64 {
            self.instances = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("viewport blocks"), contents: data,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
        } else if !data.is_empty() {
            queue.write_buffer(&self.instances, 0, data);
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("voxel preview"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.color, resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color { r: 0.062, g: 0.078, b: 0.129, a: 1.0 }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.depth, stencil_ops: None,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Discard }),
            }),
            timestamp_writes: None, occlusion_query_set: None,
        });
        if !blocks.is_empty() {
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bindings, &[]);
            pass.set_vertex_buffer(0, self.instances.slice(..));
            pass.draw(0..36, 0..blocks.len() as u32);
        }
        &self.color
    }
}
