use super::{post::SCENE_FORMAT, reflection::Mirror};
use crate::Effects;
use wgpu as gpu;

//水面反射和体积光都读取不透明场景，渲染结果独立保存，避免同时读写同一张颜色贴图。
pub struct Optics {
    layout: gpu::BindGroupLayout,
    scatter: gpu::RenderPipeline,
    resolve: gpu::RenderPipeline,
    copy: gpu::RenderPipeline,
    mirror_pipeline: gpu::RenderPipeline,
    pub water: gpu::RenderPipeline,
    targets: Targets,
}

//每个中间结果和主场景深度组成一组，只在合成时读取。
struct Layer {
    view: gpu::TextureView,
    input: gpu::BindGroup,
}

struct Targets {
    scene: gpu::BindGroup,
    volume: Layer,
    reflection: Layer,
    mirror: Option<Mirror>,
}

impl Targets {
    //控制高分屏的采样量，关闭时仅保留满足水面管线绑定要求的占位纹理。
    fn new(
        device: &gpu::Device,
        layout: &gpu::BindGroupLayout,
        depth: &gpu::Texture,
        color: &gpu::TextureView,
        graphics: Effects,
    ) -> Self {
        let z = depth.create_view(&Default::default());
        let mirror = graphics.mirror.then(|| Mirror::new(device, depth.width(), depth.height()));
        let input = |view: &gpu::TextureView| {
            device.create_bind_group(&gpu::BindGroupDescriptor {
                label: Some("opaque_input"),
                layout,
                entries: &[
                    gpu::BindGroupEntry { binding: 0, resource: gpu::BindingResource::TextureView(&z) },
                    gpu::BindGroupEntry { binding: 1, resource: gpu::BindingResource::TextureView(view) },
                    gpu::BindGroupEntry {
                        binding: 2,
                        resource: gpu::BindingResource::TextureView(mirror.as_ref().map_or(view, |m| &m.color)),
                    },
                ],
            })
        };
        let layer = |name, enabled, div| {
            let size = if enabled {
                gpu::Extent3d {
                    width: depth.width().div_ceil(div),
                    height: depth.height().div_ceil(div),
                    depth_or_array_layers: 1,
                }
            } else {
                gpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 }
            };
            let view = device
                .create_texture(&gpu::TextureDescriptor {
                    label: Some(name),
                    size,
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: gpu::TextureDimension::D2,
                    format: SCENE_FORMAT,
                    usage: gpu::TextureUsages::RENDER_ATTACHMENT | gpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default());
            Layer { input: input(&view), view }
        };
        Self {
            scene: input(color),
            volume: layer("volume", graphics.volume, depth.height().div_ceil(720).max(2)),
            reflection: layer("river_reflection", graphics.reflections, 2),
            mirror,
        }
    }
}

impl Optics {
    //共享主场景相机、天气和阴影，只有合成时才附加只读深度。
    pub fn new(
        device: &gpu::Device,
        shader: &gpu::ShaderModule,
        frame: &gpu::BindGroupLayout,
        main: &gpu::PipelineLayout,
        depth: &gpu::Texture,
        color: &gpu::TextureView,
        graphics: Effects,
    ) -> Self {
        let binding = |binding, sample_type| gpu::BindGroupLayoutEntry {
            binding,
            visibility: gpu::ShaderStages::FRAGMENT,
            count: None,
            ty: gpu::BindingType::Texture {
                sample_type,
                view_dimension: gpu::TextureViewDimension::D2,
                multisampled: false,
            },
        };
        let layout = device.create_bind_group_layout(&gpu::BindGroupLayoutDescriptor {
            label: Some("opaque_views"),
            entries: &[
                binding(0, gpu::TextureSampleType::Depth),
                binding(1, gpu::TextureSampleType::Float { filterable: true }),
                binding(2, gpu::TextureSampleType::Float { filterable: true }),
            ],
        });
        let pl = device.create_pipeline_layout(&gpu::PipelineLayoutDescriptor {
            label: Some("optics"),
            bind_group_layouts: &[frame, &layout],
            push_constant_ranges: &[],
        });
        let pipeline = |name, blend: bool| {
            device.create_render_pipeline(&gpu::RenderPipelineDescriptor {
                label: Some(name),
                layout: Some(&pl),
                vertex: gpu::VertexState {
                    module: shader,
                    entry_point: Some("vs_sky"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                fragment: Some(gpu::FragmentState {
                    module: shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    targets: &[Some(gpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        write_mask: gpu::ColorWrites::ALL,
                        blend: blend.then_some(gpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    })],
                }),
                primitive: Default::default(),
                multisample: Default::default(),
                multiview: None,
                cache: None,
                depth_stencil: blend.then_some(gpu::DepthStencilState {
                    format: gpu::TextureFormat::Depth32Float,
                    depth_write_enabled: false,
                    depth_compare: gpu::CompareFunction::Always,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
            })
        };
        let targets = Targets::new(device, &layout, depth, color, graphics);
        Self {
            scatter: pipeline("fs_volume", false),
            resolve: pipeline("fs_volume_resolve", true),
            copy: pipeline("fs_reflection_source", false),
            mirror_pipeline: crate::pipeline::create_main_pipeline(device, main, shader, SCENE_FORMAT, true),
            water: crate::pipeline::create_water_pipeline(device, &pl, shader, SCENE_FORMAT),
            layout,
            targets,
        }
    }

    //分辨率或效果开关变化时替换离屏贴图。
    pub fn resize(&mut self, device: &gpu::Device, depth: &gpu::Texture, color: &gpu::TextureView, graphics: Effects) {
        self.targets = Targets::new(device, &self.layout, depth, color, graphics);
    }

    //在收集模型前确定本帧的镜面高度和混合权重。
    pub fn surface<'a>(
        &mut self,
        water: impl Iterator<Item = &'a super::GpuMesh>,
        eye: glam::Vec3,
        dt: f32,
    ) -> (f32, f32) {
        let Some(mirror) = &mut self.targets.mirror else {
            return (-1.0, 0.0);
        };
        mirror.surface(water, eye, dt)
    }

    //复用本帧的不透明实例，不重复准备模型、骨骼和光源。
    pub fn draw_mirror(
        &self,
        encoder: &mut gpu::CommandEncoder,
        frame: &gpu::BindGroup,
        instances: &gpu::Buffer,
        draws: &[super::InstancedDraw<'_>],
        vp: glam::Mat4,
        height: f32,
    ) -> usize {
        let Some(mirror) = &self.targets.mirror else {
            return 0;
        };
        mirror.draw(encoder, &self.mirror_pipeline, frame, instances, draws, vp, height)
    }

    //关闭的效果不提交绘制。没有可见水面时也不复制场景。
    pub fn prepare(&self, encoder: &mut gpu::CommandEncoder, frame: &gpu::BindGroup, volume: bool, reflect: bool) {
        for (enabled, layer, pipeline) in
            [(volume, &self.targets.volume, &self.scatter), (reflect, &self.targets.reflection, &self.copy)]
        {
            if !enabled {
                continue;
            }
            let mut pass = encoder.begin_render_pass(&gpu::RenderPassDescriptor {
                label: Some("optics"),
                color_attachments: &[Some(gpu::RenderPassColorAttachment {
                    view: &layer.view,
                    resolve_target: None,
                    ops: gpu::Operations {
                        load: gpu::LoadOp::Clear(gpu::Color::TRANSPARENT),
                        store: gpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, frame, &[]);
            pass.set_bind_group(1, &self.targets.scene, &[]);
            pass.draw(0..3, 0..1);
        }
    }

    //在透明物件、建造标记和界面之前合成散射光。
    pub fn resolve(&self, pass: &mut gpu::RenderPass<'_>, frame: &gpu::BindGroup) {
        pass.set_pipeline(&self.resolve);
        pass.set_bind_group(0, frame, &[]);
        pass.set_bind_group(1, &self.targets.volume.input, &[]);
        pass.draw(0..3, 0..1);
    }

    //水面着色器只读取绘制水面前的颜色与深度。
    pub fn riverbed(&self) -> &gpu::BindGroup {
        &self.targets.reflection.input
    }
}
