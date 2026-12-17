use sh_assets::AssetDatabase;
use wgpu::{self as gpu, util::DeviceExt, TextureFormat as Format, TextureUsages as Usage};

pub const SCENE_FORMAT: Format = Format::Rgba16Float;

//场景、亮区和抗锯齿中间结果随窗口一同重建。
struct Targets {
    color: gpu::TextureView,
    particle_glow: gpu::TextureView,
    opaque: gpu::Texture,
    water: gpu::BindGroup,
    bright: gpu::TextureView,
    blur: gpu::TextureView,
    composed: gpu::TextureView,
    edges: gpu::TextureView,
    weights: gpu::TextureView,
    groups: [gpu::BindGroup; 6],
}

pub(super) struct Post {
    water_layout: gpu::BindGroupLayout,
    pipelines: [gpu::RenderPipeline; 6],
    tables: [gpu::TextureView; 2],
    sampler: gpu::Sampler,
    settings: gpu::Buffer,
    gamma: bool,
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
        format, usage, view_formats: &[],
    }
}

//SMAA 查找表是无文件头的单通道和双通道原始数据。
fn table(device: &gpu::Device, queue: &gpu::Queue, assets: &AssetDatabase, name: &str,
         w: u32, h: u32, fmt: Format) -> Result<gpu::TextureView, String> {
    let path = format!("stonehearth/data/horde/textures/smaa/smaa_{name}.raw");
    let bytes = assets.read_media(&path).map_err(|e| format!("读取 {path} 失败，{e}"))?;
    let bytes_per_pixel = if fmt == Format::Rg8Unorm { 2 } else { 1 };
    if bytes.len() != (w * h * bytes_per_pixel) as usize {
        return Err(format!("抗锯齿查找表 {path} 大小不匹配，读到 {} 字节", bytes.len()));
    }
    let desc = texture(name, w, h, fmt, Usage::TEXTURE_BINDING);
    Ok(device.create_texture_with_data(queue, &desc, gpu::util::TextureDataOrder::LayerMajor, &bytes)
        .create_view(&Default::default()))
}

impl Post {
    //每个阶段只绑定当前读取的贴图，避免与正在绘制的目标冲突。
    pub fn new(device: &gpu::Device, queue: &gpu::Queue, assets: &AssetDatabase, output: Format,
               depth: &gpu::Texture, depth_view: &gpu::TextureView) -> Result<Self, String> {
        let shader = device.create_shader_module(gpu::ShaderModuleDescriptor {
            label: Some("scene_post"),
            source: gpu::ShaderSource::Wgsl(include_str!("post.wgsl").into()),
        });
        let pipelines = [("bright_fs", SCENE_FORMAT), ("blur_fs", SCENE_FORMAT),
            ("compose_fs", Format::Rgba8UnormSrgb), ("edge_fs", Format::Rg8Unorm),
            ("weight_fs", Format::Rgba8Unorm), ("present_fs", output)].map(|(name, format)| {
            device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
                label: Some(name), layout: None,
                vertex: gpu::VertexState {
                    module: &shader, entry_point: Some("screen_vs"),
                    compilation_options: Default::default(), buffers: &[],
                },
                fragment: Some(gpu::FragmentState {
                    module: &shader, entry_point: Some(name),
                    compilation_options: Default::default(), targets: &[Some(format.into())],
                }),
                primitive: Default::default(), depth_stencil: None, multisample: Default::default(),
                multiview: None, cache: None,
            })
        });
        let tables = [
            table(device, queue, assets, "area", 160, 560, Format::Rg8Unorm)?,
            table(device, queue, assets, "search", 66, 33, Format::R8Unorm)?,
        ];
        let sampler = device.create_sampler(&gpu::SamplerDescriptor {
            mag_filter: gpu::FilterMode::Linear, min_filter: gpu::FilterMode::Linear,
            ..Default::default()
        });
        let settings = device.create_buffer(&gpu::BufferDescriptor {
            label: Some("post_options"), size: 16,
            usage: gpu::BufferUsages::UNIFORM | gpu::BufferUsages::COPY_DST, mapped_at_creation: false,
        });
        let water_layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: Some("water_opaque_depth"),
            entries: &[gpu::BindGroupLayoutEntry {
                binding: 0, visibility: gpu::ShaderStages::FRAGMENT,
                ty: gpu::BindingType::Texture {
                    sample_type: gpu::TextureSampleType::Depth, view_dimension: gpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let targets = Targets::new(device, depth, depth_view, &water_layout, &pipelines, &tables, &sampler, &settings);
        Ok(Self { water_layout, pipelines, tables, sampler, settings, gamma: !output.is_srgb(), targets })
    }

    //保留管线和查询表，只更新窗口相关的贴图。
    pub fn resize(&mut self, device: &gpu::Device, depth: &gpu::Texture, view: &gpu::TextureView) {
        self.targets = Targets::new(device, depth, view, &self.water_layout, &self.pipelines,
            &self.tables, &self.sampler, &self.settings);
    }

    pub fn water_layout(&self) -> &gpu::BindGroupLayout { &self.water_layout }
    pub fn water(&self) -> &gpu::BindGroup { &self.targets.water }
    pub fn color(&self) -> &gpu::TextureView { &self.targets.color }

    //仅接收材质声明的泛光，和场景颜色共用深度及分辨率。
    pub fn particle_glow(&self) -> &gpu::TextureView { &self.targets.particle_glow }

    //在透明物体进入场景前保留河床深度。
    pub fn copy_depth(&self, encoder: &mut gpu::CommandEncoder, depth: &gpu::Texture) {
        encoder.copy_texture_to_texture(depth.as_image_copy(), self.targets.opaque.as_image_copy(), depth.size());
    }

    //所有后处理都在游戏界面之前完成，文字与按钮不参与边缘检测和泛光。
    pub fn draw(&self, queue: &gpu::Queue, encoder: &mut gpu::CommandEncoder, output: &gpu::TextureView, options: [bool; 3]) {
        let [ao, glow, aa] = options;
        queue.write_buffer(&self.settings, 0, bytemuck::cast_slice(&[ao as u32, glow as u32, aa as u32, self.gamma as u32]));
        let t = &self.targets;
        let views = [&t.bright, &t.blur, &t.composed, &t.edges, &t.weights, output];
        for (i, view) in views.into_iter().enumerate() {
            if (i < 2 && !glow) || ((i == 3 || i == 4) && !aa) { continue; }
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("scene_post"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view, resolve_target: None,
                    ops: gpu::Operations { load: gpu::LoadOp::Clear(gpu::Color::BLACK), store: gpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None, timestamp_writes: None, occlusion_query_set: None,
            });
            pass.set_pipeline(&self.pipelines[i]);
            pass.set_bind_group(0, &t.groups[i], &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

//把实际采样的附件和对应的着色器槽位配对。
fn view_entry(binding: u32, view: &gpu::TextureView) -> gpu::BindGroupEntry<'_> {
    gpu::BindGroupEntry { binding, resource: gpu::BindingResource::TextureView(view) }
}

impl Targets {
    //亮区使用四分之一分辨率，边缘检测保留全分辨率。
    fn new(device: &gpu::Device, depth: &gpu::Texture, depth_view: &gpu::TextureView,
           water_layout: &gpu::BindGroupLayout, pipelines: &[gpu::RenderPipeline; 6], tables: &[gpu::TextureView; 2],
           sampler: &gpu::Sampler, settings: &gpu::Buffer) -> Self {
        let (w, h) = (depth.width(), depth.height());
        let make = |name, fmt, div: u32| {
            let desc = texture(name, w.div_ceil(div), h.div_ceil(div), fmt, Usage::RENDER_ATTACHMENT | Usage::TEXTURE_BINDING);
            device.create_texture(&desc).create_view(&Default::default())
        };
        let color = make("lit_scene", SCENE_FORMAT, 1);
        let particle_glow = make("particle_glow", SCENE_FORMAT, 1);
        let bright = make("bloom", SCENE_FORMAT, 4);
        let blur = make("bloom_x", SCENE_FORMAT, 4);
        let composed = make("composed", Format::Rgba8UnormSrgb, 1);
        let edges = make("smaa_edges", Format::Rg8Unorm, 1);
        let weights = make("smaa_weights", Format::Rgba8Unorm, 1);
        let opaque = device.create_texture(&texture("opaque_depth", w, h, Format::Depth32Float,
            Usage::COPY_DST | Usage::TEXTURE_BINDING));
        let water = device.create_bind_group(&gpu::BindGroupDescriptor {
            label: Some("riverbed"), layout: water_layout,
            entries: &[view_entry(0, &opaque.create_view(&Default::default()))],
        });
        let bind = |i: usize, entries: &[gpu::BindGroupEntry]| device.create_bind_group(&gpu::BindGroupDescriptor {
            label: Some("scene_post"), layout: &pipelines[i].get_bind_group_layout(0), entries,
        });
        let linear = || gpu::BindGroupEntry { binding: 6, resource: gpu::BindingResource::Sampler(sampler) };
        let flags = || gpu::BindGroupEntry { binding: 8, resource: settings.as_entire_binding() };
        let groups = [
            bind(0, &[view_entry(0, &color), view_entry(2, &particle_glow), linear()]),
            bind(1, &[view_entry(0, &bright), linear()]),
            bind(2, &[view_entry(0, &color), view_entry(1, depth_view), view_entry(2, &blur), linear(), flags()]),
            bind(3, &[view_entry(0, &composed)]),
            bind(4, &[view_entry(3, &edges), view_entry(4, &tables[0]), view_entry(5, &tables[1]), linear()]),
            bind(5, &[view_entry(0, &composed), view_entry(7, &weights), linear(), flags()]),
        ];
        Self { color, particle_glow, opaque, water, bright, blur, composed, edges, weights, groups }
    }
}
