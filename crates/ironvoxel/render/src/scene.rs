mod frame;
mod passes;

use crate::pipeline::{
    ParticleLayer, create_depth_texture, create_main_pipeline, create_overlay_pipeline, create_particle_pipeline,
    create_shadow_pipeline, create_shadow_texture, create_sky_pipeline,
};
use crate::{
    Effects,
    mesh::{InstanceRaw, create_instance_buffer},
    optics, post,
};
pub use frame::FrameUniforms;
use frame::{frame_group, terrain_bindings};
pub use passes::DrawList;

//场景分辨率独立于窗口，可按需调整阴影和后处理。
#[derive(Clone, Copy)]
pub struct SceneOptions {
    pub size: [u32; 2],
    pub shadow_size: u32,
    pub effects: Effects,
}

//场景共享管线和缓冲，应用只在需要自定义绘制时引用布局与深度。
pub struct Scene {
    options: SceneOptions,
    pub main_layout: wgpu::PipelineLayout,
    pub shader: wgpu::ShaderModule,
    pub post: post::Post,
    pub depth: wgpu::Texture,
    pub depth_view: wgpu::TextureView,
    frame_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    shadow_view: wgpu::TextureView,
    frame_buffer: wgpu::Buffer,
    pub sight_texture: wgpu::Texture,
    pub skyline_buffer: wgpu::Buffer,
    shadow_frame_bind_group: wgpu::BindGroup,
    pub frame_bind_group: wgpu::BindGroup,
    pub instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    shadow_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    main_pipeline: wgpu::RenderPipeline,
    pub optics: optics::Optics,
    particle_pipelines: [wgpu::RenderPipeline; ParticleLayer::ALL.len()],
    overlay_pipeline: wgpu::RenderPipeline,
}

impl Scene {
    //初始化场景，抗锯齿查找表由应用的资源目录提供。
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        output_format: wgpu::TextureFormat,
        options: SceneOptions,
        terrain_width: usize,
        load_table: Option<&post::TableLoader<'_>>,
    ) -> Result<Self, String> {
        if options.effects.smaa && load_table.is_none() {
            return Err("开启 SMAA 需要在创建场景时提供查找表".into());
        }
        let [width, height] = options.size;
        let format = post::SCENE_FORMAT;
        let depth = create_depth_texture(device, width, height);
        let depth_view = depth.create_view(&Default::default());
        let post = post::Post::new(device, queue, load_table, output_format, &depth, &depth_view)?;
        let shadow_view = create_shadow_texture(device, options.shadow_size);
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("shadow_sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let frame_buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame_uniforms"),
            size: std::mem::size_of::<FrameUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let shadow_frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow_frame_bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });

        let shadow_frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("shadow_frame_bg"),
            layout: &shadow_frame_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: frame_buffer.as_entire_binding() }],
        });

        let frame_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("frame_bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let (sight_texture, skyline_buffer, frame_bind_group) =
            terrain_bindings(device, &frame_layout, &frame_buffer, &shadow_view, &shadow_sampler, terrain_width);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel_instanced_shader"),
            source: wgpu::ShaderSource::Wgsl(crate::SCENE_SHADER.into()),
        });

        let shadow_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("shadow_pipeline_layout"),
            bind_group_layouts: &[&shadow_frame_layout],
            push_constant_ranges: &[],
        });
        let main_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("main_pipeline_layout"),
            bind_group_layouts: &[&frame_layout],
            push_constant_ranges: &[],
        });

        let shadow_pipeline = create_shadow_pipeline(device, &shadow_pl, &shader);
        let sky_pipeline = create_sky_pipeline(device, &main_pl, &shader, format);
        let main_pipeline = create_main_pipeline(device, &main_pl, &shader, format, false);
        let optics =
            optics::Optics::new(device, &shader, &frame_layout, &main_pl, &depth, post.color(), options.effects);
        let particle_pipelines =
            ParticleLayer::ALL.map(|layer| create_particle_pipeline(device, &main_pl, &shader, format, layer));
        let overlay_pipeline = create_overlay_pipeline(device, &main_pl, &shader, format);
        let initial_cap = 24576usize;
        let instance_buffer = create_instance_buffer(device, initial_cap);
        Ok(Self {
            options,
            shader,
            main_layout: main_pl,
            post,
            depth,
            depth_view,
            frame_layout,
            shadow_sampler,
            shadow_view,
            frame_buffer,
            sight_texture,
            skyline_buffer,
            shadow_frame_bind_group,
            frame_bind_group,
            instance_buffer,
            instance_capacity: initial_cap,
            shadow_pipeline,
            sky_pipeline,
            main_pipeline,
            optics,
            particle_pipelines,
            overlay_pipeline,
        })
    }

    //返回是否改变了实际场景尺寸，应用可同步调整自己的附件。
    pub fn resize(&mut self, device: &wgpu::Device, options: SceneOptions) -> bool {
        let old = std::mem::replace(&mut self.options, options);
        if old.shadow_size != options.shadow_size {
            self.shadow_view = create_shadow_texture(device, options.shadow_size);
            self.frame_bind_group = frame_group(
                device,
                &self.frame_layout,
                &self.frame_buffer,
                &self.shadow_view,
                &self.shadow_sampler,
                &self.sight_texture,
                &self.skyline_buffer,
            );
        }
        let [width, height] = options.size;
        let resized = [width, height] != [self.depth.width(), self.depth.height()];
        if resized {
            self.depth = create_depth_texture(device, width, height);
            self.depth_view = self.depth.create_view(&Default::default());
            self.post.resize(device, &self.depth, &self.depth_view);
        }
        if resized
            || old.effects.reflections != options.effects.reflections
            || old.effects.mirror != options.effects.mirror
            || old.effects.volume != options.effects.volume
        {
            self.optics.resize(device, &self.depth, self.post.color(), options.effects);
        }
        resized
    }

    //地图扩大时一并调整视野和高度缓冲。
    pub fn ensure_terrain(&mut self, device: &wgpu::Device, width: usize) {
        if width > self.sight_texture.width() as usize {
            (self.sight_texture, self.skyline_buffer, self.frame_bind_group) = terrain_bindings(
                device,
                &self.frame_layout,
                &self.frame_buffer,
                &self.shadow_view,
                &self.shadow_sampler,
                width,
            );
        }
    }

    //每帧只上传一次相机、光照和所有实例数据。
    pub fn upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        frame: &FrameUniforms,
        instances: &[InstanceRaw],
    ) {
        queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(frame));
        if instances.len() > self.instance_capacity {
            self.instance_capacity = instances.len().next_power_of_two();
            self.instance_buffer = create_instance_buffer(device, self.instance_capacity);
        }
        queue.write_buffer(&self.instance_buffer, 0, bytemuck::cast_slice(instances));
    }
}
