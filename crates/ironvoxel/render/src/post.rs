use wgpu::{self as gpu, TextureFormat as Format, TextureUsages as Usage, util::DeviceExt};

pub const SCENE_FORMAT: Format = Format::Rgba16Float;

//后处理随当前视角重建观察空间坐标，近裁面和视场角取自主场景投影。
#[repr(C)]
#[derive(Clone, Copy, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
struct Options {
    flags: [u32; 4],
    projection: [f32; 4],
    output: [f32; 4],
}

//宿主提供原始 SMAA 表。只用普通后处理时可以不加载任何外部资源。
pub type TableLoader<'a> = dyn Fn(&str, usize) -> Result<Vec<u8>, String> + 'a;

//场景、亮区和抗锯齿中间结果随窗口一同重建。
struct Targets {
    color: gpu::TextureView,
    particle_glow: gpu::TextureView,
    bright: gpu::TextureView,
    blur: gpu::TextureView,
    composed: gpu::TextureView,
    edges: gpu::TextureView,
    weights: gpu::TextureView,
    groups: [gpu::BindGroup; 5],
    weight_group: Option<gpu::BindGroup>,
}

//渲染管线和显示选项跨帧保留，切换分辨率时只更换中间纹理。
pub struct Post {
    pipelines: [gpu::RenderPipeline; 6],
    tables: Option<[gpu::TextureView; 2]>,
    sampler: gpu::Sampler,
    settings: gpu::Buffer,
    options: Options,
    targets: Targets,
}

//按渲染分辨率创建单层纹理。
fn texture(name: &str, width: u32, height: u32, format: Format, usage: Usage) -> gpu::TextureDescriptor<'_> {
    gpu::TextureDescriptor {
        label: Some(name),
        size: gpu::Extent3d { width, height, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: gpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    }
}

//SMAA 查找表是无文件头的单通道和双通道原始数据。
fn table(
    device: &gpu::Device,
    queue: &gpu::Queue,
    load: &TableLoader<'_>,
    name: &str,
    w: u32,
    h: u32,
    fmt: Format,
) -> Result<gpu::TextureView, String> {
    let bytes_per_pixel = if fmt == Format::Rg8Unorm { 2 } else { 1 };
    let bytes = load(name, (w * h * bytes_per_pixel) as usize)?;
    let desc = texture(name, w, h, fmt, Usage::TEXTURE_BINDING);
    Ok(device
        .create_texture_with_data(queue, &desc, gpu::util::TextureDataOrder::LayerMajor, &bytes)
        .create_view(&Default::default()))
}

impl Post {
    //每个阶段只绑定当前读取的贴图，避免与正在绘制的目标冲突。
    pub fn new(
        device: &gpu::Device,
        queue: &gpu::Queue,
        load: Option<&TableLoader<'_>>,
        output: Format,
        depth: &gpu::Texture,
        depth_view: &gpu::TextureView,
    ) -> Result<Self, String> {
        let shader = device.create_shader_module(gpu::ShaderModuleDescriptor {
            label: Some("scene_post"),
            source: gpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });
        let pipelines = [
            ("bright_fs", SCENE_FORMAT),
            ("blur_fs", SCENE_FORMAT),
            ("compose_fs", Format::Rgba8UnormSrgb),
            ("edge_fs", Format::Rg8Unorm),
            ("weight_fs", Format::Rgba8Unorm),
            ("present_fs", output),
        ]
        .map(|(name, format)| {
            device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: None,
                vertex: gpu::VertexState {
                    module: &shader,
                    entry_point: Some("screen_vs"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(gpu::FragmentState {
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    targets: &[Some(format.into())],
                }),
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                multiview: None,
                cache: None,
            })
        });
        let tables = if let Some(load) = load {
            Some([
                table(device, queue, load, "area", 160, 560, Format::Rg8Unorm)?,
                table(device, queue, load, "search", 66, 33, Format::R8Unorm)?,
            ])
        } else {
            None
        };
        let sampler = device.create_sampler(&gpu::SamplerDescriptor {
            mag_filter: gpu::FilterMode::Linear,
            min_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });
        let options =
            Options { flags: [1, 1, 1, u32::from(!output.is_srgb())], projection: [0.0; 4], output: [0.0; 4] };
        let settings = device.create_buffer_init(&gpu::util::BufferInitDescriptor {
            label: Some("post_options"),
            contents: bytemuck::bytes_of(&options),
            usage: gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST,
        });
        let targets = Targets::new(device, depth, depth_view, &pipelines, tables.as_ref(), &sampler, &settings);
        Ok(Self { pipelines, tables, sampler, settings, options, targets })
    }

    //保留管线和查询表，只更新窗口相关的贴图。
    pub fn resize(&mut self, device: &gpu::Device, depth: &gpu::Texture, view: &gpu::TextureView) {
        self.targets =
            Targets::new(device, depth, view, &self.pipelines, self.tables.as_ref(), &self.sampler, &self.settings);
    }

    //返回主场景绘制使用的颜色附件。
    pub fn color(&self) -> &gpu::TextureView {
        &self.targets.color
    }

    //仅接收材质声明的泛光，和场景颜色共用深度及分辨率。
    pub fn particle_glow(&self) -> &gpu::TextureView {
        &self.targets.particle_glow
    }

    //所有后处理都在游戏界面之前完成，文字与按钮不参与边缘检测和泛光。
    pub fn draw(
        &mut self,
        queue: &gpu::Queue,
        encoder: &mut gpu::CommandEncoder,
        output: &gpu::TextureView,
        graphics: crate::Effects,
        projection: glam::Mat4,
        size: [u32; 2],
    ) {
        let (ao, glow, aa) = (graphics.ssao, graphics.bloom, graphics.smaa);
        let options = Options {
            flags: [ao as u32, glow as u32, aa as u32, self.options.flags[3]],
            projection: [projection.w_axis.z, projection.z_axis.z, 2.0 / projection.y_axis.y, 0.0],
            output: [size[0] as f32, size[1] as f32, graphics.sharpness.clamp(0.0, 1.0), 0.0],
        };
        if self.options != options {
            self.options = options;
            queue.write_buffer(&self.settings, 0, bytemuck::bytes_of(&options));
        }
        let t = &self.targets;
        let views = [&t.bright, &t.blur, &t.composed, &t.edges, &t.weights, output];
        for (i, view) in views.into_iter().enumerate() {
            if (i < 2 && !glow) || ((i == 3 || i == 4) && !aa) {
                continue;
            }
            self.draw_pass(encoder, i, view);
        }
    }

    //用最后一次合成的场景缩放输出，不绘制窗口界面。
    pub fn thumbnail(&mut self, queue: &gpu::Queue, encoder: &mut gpu::CommandEncoder, output: &gpu::Texture) {
        self.options.output = [output.width() as f32, output.height() as f32, 0.0, 0.0];
        queue.write_buffer(&self.settings, 0, bytemuck::bytes_of(&self.options));
        self.draw_pass(encoder, 5, &output.create_view(&Default::default()));
    }

    //全屏和缩略图共用同一条后处理管线。
    fn draw_pass(&self, encoder: &mut gpu::CommandEncoder, i: usize, view: &gpu::TextureView) {
        let t = &self.targets;
        let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
            label: Some("scene_post"),
            color_attachments: &[Some(gpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                ops: gpu::Operations { load: gpu::LoadOp::Clear(gpu::Color::BLACK), store: gpu::StoreOp::Store },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipelines[i]);
        let group = match i {
            4 => t.weight_group.as_ref().expect("开启 SMAA 需要在创建场景时提供查找表"),
            5 => &t.groups[4],
            _ => &t.groups[i],
        };
        pass.set_bind_group(0, group, &[]);
        pass.draw(0..3, 0..1);
    }
}

//把实际采样的附件和对应的着色器槽位配对。
fn view_entry(binding: u32, view: &gpu::TextureView) -> gpu::BindGroupEntry<'_> {
    gpu::BindGroupEntry { binding, resource: gpu::BindingResource::TextureView(view) }
}

impl Targets {
    //亮区使用四分之一分辨率，边缘检测保留全分辨率。
    fn new(
        device: &gpu::Device,
        depth: &gpu::Texture,
        depth_view: &gpu::TextureView,
        pipelines: &[gpu::RenderPipeline; 6],
        tables: Option<&[gpu::TextureView; 2]>,
        sampler: &gpu::Sampler,
        settings: &gpu::Buffer,
    ) -> Self {
        let (w, h) = (depth.width(), depth.height());
        let make = |name, fmt, div: u32| {
            let desc =
                texture(name, w.div_ceil(div), h.div_ceil(div), fmt, Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING);
            device.create_texture(&desc).create_view(&Default::default())
        };
        let color = make("lit_scene", SCENE_FORMAT, 1);
        let particle_glow = make("particle_glow", SCENE_FORMAT, 1);
        let bright = make("bloom", SCENE_FORMAT, 4);
        let blur = make("bloom_x", SCENE_FORMAT, 4);
        let composed = make("composed", Format::Rgba8UnormSrgb, 1);
        //呈现通道始终绑定权重纹理，不使用抗锯齿时只分配一个纹素。
        let div = if tables.is_some() { 1 } else { w.max(h) };
        let edges = make("smaa_edges", Format::Rg8Unorm, div);
        let weights = make("smaa_weights", Format::Rgba8Unorm, div);
        let bind = |i: usize, entries: &[gpu::BindGroupEntry]| {
            device.create_bind_group(&gpu::BindGroupDescriptor {
                label: Some("scene_post"),
                layout: &pipelines[i].get_bind_group_layout(0),
                entries,
            })
        };
        let linear = || gpu::BindGroupEntry { binding: 6, resource: gpu::BindingResource::Sampler(sampler) };
        let flags = || gpu::BindGroupEntry { binding: 8, resource: settings.as_entire_binding() };
        let weight_group = tables.map(|[area, search]| {
            bind(4, &[view_entry(3, &edges), view_entry(4, area), view_entry(5, search), linear()])
        });
        let groups = [
            bind(0, &[view_entry(0, &color), view_entry(2, &particle_glow), linear()]),
            bind(1, &[view_entry(0, &bright), linear()]),
            bind(2, &[view_entry(0, &color), view_entry(1, depth_view), view_entry(2, &blur), linear(), flags()]),
            bind(3, &[view_entry(0, &composed)]),
            bind(5, &[view_entry(0, &composed), view_entry(7, &weights), linear(), flags()]),
        ];
        Self { color, particle_glow, bright, blur, composed, edges, weights, groups, weight_group }
    }
}
