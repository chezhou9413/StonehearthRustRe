use sh_assets::i18n::ExpectText as _;
mod selection;
pub(crate) mod display;
mod buildings;
pub(crate) mod scene;
mod prepare;
mod animation;
mod reaction;
mod rescue;
pub(crate) mod doors;
mod titan;
mod post;
mod optics;
mod reflection;
mod atmosphere;
mod sea;
mod light_tiles;
mod wall_shadow;
mod terrain_cut;
use wall_shadow::WallShadow;
pub(crate) use selection::EntitySelection;
use selection::{SelectionInstances, SelectionRenderer};
use crate::ui::SelectedTarget;
use std::collections::{BTreeMap, HashMap};
use std::ops::Range;


use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Mat4, Quat, Vec3};
use rayon::prelude::*;
use sh_assets::AssetDatabase;
use sh_sim::{
    ConstructionPhase, CropId, FarmPlotState, GameWorld, HeldTool,
    PropKind, ResourceId,
};
use wgpu::util::DeviceExt;


use crate::camera::{Frustum, OrbitCamera};
use crate::settings::GraphicsSettings;
use crate::mesh::{
    InstanceRaw, MeshData, build_chunk_mesh, build_draft_mesh,
    build_unit_box_mesh,
};
use crate::model_cache::{FARM_SOIL_LIFT, FARM_SOIL_SCALE, ModelCache};
use crate::pipeline::{
    ParticleLayer, create_depth_texture, create_main_pipeline, create_overlay_pipeline,
    create_particle_pipeline, create_shadow_pipeline, create_shadow_texture, create_sky_pipeline,
};
use crate::vfx::ParticleSystem;

//与场景着色器的帧参数逐项对齐，光照分区和主视图共用一次上传。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    relative_vp: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    inv_relative_vp: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_color: [f32; 4],
    ground_color: [f32; 4],
    fog_params: [f32; 4],
    point_light_meta: [f32; 4],
    grass_colors: [[f32; 4]; 6],
    weather_extra: [f32; 4],
    point_lights_pos: [[f32; 4]; 48],
    point_lights_col: [[f32; 4]; 48],
    light_walls: [WallShadow; 48],
    terrain_size: [u32; 2],
    sight_step: f32,
    sight_blend: f32,
    static_instances: u32,
    grid_instance: u32,
    tile_scale: [f32; 2],
    light_tiles: [[u32; 4]; light_tiles::SIDE],
    effects: [u32; 3],
    reflection_mix: f32,
}

//模型的顶点、索引和可见范围。
pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub index_buffer: wgpu::Buffer,
    pub index_count: u32,
    //模型边界供地面成品拾取、作物着地与活动图标定位共用。
    pub model_min: Vec3,
    pub model_max: Vec3,
    pub model_height: f32,
}

impl GpuMesh {
    //静态模型只上传一次，保留紧凑的顶点和索引缓冲。
    pub fn upload(device: &wgpu::Device, data: &MeshData, label: &str) -> Self {
        Self::allocate(device, data, label, wgpu::BufferUsages::empty())
    }

    //地形和建筑需要在施工过程中写入，首次分配仍按实际网格大小申请。
    fn allocate(device: &wgpu::Device, data: &MeshData, label: &str, extra: wgpu::BufferUsages) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_vb")),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX | extra,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_ib")),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX | extra,
        });
        let mut mesh = Self {
            vertex_buffer, index_buffer, index_count: 0,
            model_min: Vec3::ZERO, model_max: Vec3::ZERO, model_height: 0.0,
        };
        mesh.measure(data);
        mesh
    }

    //开挖和砌筑时复用已有显存，只有对应缓冲放不下时才扩容。
    fn update(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, data: &MeshData) {
        let write = |buffer: &mut wgpu::Buffer, bytes: &[u8]| {
            let size = bytes.len() as u64;
            if size > buffer.size() {
                *buffer = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("construction_mesh"),
                    size: size.next_power_of_two().min(device.limits().max_buffer_size),
                    usage: buffer.usage(),
                    mapped_at_creation: false,
                });
            }
            queue.write_buffer(buffer, 0, bytes);
        };
        write(&mut self.vertex_buffer, bytemuck::cast_slice(&data.vertices));
        write(&mut self.index_buffer, bytemuck::cast_slice(&data.indices));
        self.measure(data);
    }

    //裁剪范围和绘制数量始终取自本次几何数据，不能使用扩容后的缓冲长度。
    fn measure(&mut self, data: &MeshData) {
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for vertex in &data.vertices {
            let point = Vec3::from_array(vertex.position);
            min = min.min(point);
            max = max.max(point);
        }
        if data.vertices.is_empty() { min = Vec3::ZERO; max = Vec3::ZERO; }
        self.index_count = data.indices.len() as u32;
        self.model_min = min;
        self.model_max = max;
        self.model_height = max.y - min.y;
    }
}

pub struct OverlayBox {
    pub transform: Mat4,
    pub color: [f32; 4],
}

//整套落营和单件搬迁都用服务端认可的地格和四向旋转步数预览。
#[derive(Clone, Copy)]
pub enum CampPreview {
    Land { cell: IVec3, hearth: IVec3, turns: u8 },
    Move { id: u32, cell: IVec3, turns: u8 },
}

//模板中的结构与配件分开绘制，仅含配件的蓝图没有结构网格。
pub struct TemplateGhost<'a> {
    pub bp: &'a sh_assets::building_template::CompiledBlueprint,
    pub mesh: Option<&'a GpuMesh>,
    pub origin: IVec3,
    pub valid: bool,
}

//任务专仓只在加载扩展并接取实物委托后请求模型。
const QUEST_CHEST: &str = "stonehearth_ace/entities/containers/quest/quest_storage.qb";

//安装预览保留未通过检查的落点，便于显示具体受阻范围。
#[derive(Clone)]
pub struct FurniturePreview {
    pub uri: String,
    pub cell: glam::IVec3,
    pub extra: Vec<IVec3>,
    pub variants: Vec<String>,
    pub yaw: f32,
    pub problem: Option<&'static str>,
}

impl FurniturePreview {
    //普通家具共用一种模型，混合围栏按预览顺序取各段模型。
    pub fn pieces(&self) -> impl Iterator<Item = (&str, IVec3)> + '_ {
        self.cells().enumerate().map(|(i, cell)| {
            let uri = if i == 0 || self.variants.is_empty() { &self.uri } else { &self.variants[i - 1] };
            (uri.as_str(), cell)
        })
    }

    //模型、底框和联机预约共用同一列落点。
    pub fn cells(&self) -> impl Iterator<Item = IVec3> + '_ {
        std::iter::once(self.cell).chain(self.extra.iter().copied())
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub visible_chunks: usize,
    pub total_chunks: usize,
    pub visible_citizens: usize,
    pub visible_hostiles: usize,
    pub draw_calls: usize,
    //主线程每帧用于本地模拟、界面、网格同步和渲染提交的毫秒数。
    pub phase_ms: [f32; 4],
}

struct InstancedDraw<'a> {
    mesh: &'a GpuMesh,
    instances: Range<u32>,
    indices: Range<u32>,
}

impl<'a> InstancedDraw<'a> {
    //默认绘制整个模型，建筑轮廓可以单独指定网格中的一段。
    fn new(mesh: &'a GpuMesh, instances: Range<u32>) -> Self {
        Self { mesh, instances, indices: 0..mesh.index_count }
    }
}

// 纯 Vulkan 硬件实例化渲染器（地形 + 采集节点 + 掉落与怀抱物品 + 500 居民 + 3D 粒子 + 堆场叠加）
pub struct VulkanRenderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    pub gpu_name: String,
    pub activity_overlays: crate::activity_overlays::ActivityOverlays,
    pub stats: RenderStats,
    graphics: GraphicsSettings,
    post: post::Post,
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    frame_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    shadow_view: wgpu::TextureView,
    frame_buffer: wgpu::Buffer,
    sight_texture: wgpu::Texture,
    skyline_buffer: wgpu::Buffer,
    shadow_frame_bind_group: wgpu::BindGroup,
    frame_bind_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    instance_staging: Vec<InstanceRaw>,
    harvest_buckets: Vec<Vec<InstanceRaw>>,
    highlighted_vines: (Option<u32>, u64, std::collections::HashSet<u32>),
    //跨帧复用点光源候选缓冲。
    light_cands: Vec<(f32, [f32; 4], [f32; 4], Option<(usize, ResourceId)>)>,
    shadow_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    main_pipeline: wgpu::RenderPipeline,
    optics: optics::Optics,
    particle_pipelines: [wgpu::RenderPipeline; ParticleLayer::ALL.len()],
    overlay_pipeline: wgpu::RenderPipeline,
    mark_renderer: crate::map_marks::MarkRenderer,
    selection_renderer: SelectionRenderer,
    pub mining_cut: crate::map_marks::MiningCut,
    pub building_cut: crate::terrain_vision::BuildingCut,
    pub(crate) scene: scene::SceneIndex,
    moving: prepare::MovingObjects,
    titan: titan::TitanScene,
    terrain_meshes: BTreeMap<usize, GpuMesh>,
    cut_meshes: terrain_cut::CutMeshes,
    water_meshes: BTreeMap<usize, GpuMesh>,
    pub(crate) edited_site: Option<u32>,
    draft_preview_mesh: Option<GpuMesh>,
    sky_clouds: crate::clouds::SkyCloudLayer,
    highlight_box: GpuMesh,
    pub egui_renderer: egui_wgpu::Renderer,
}

//按地图边长分配视野和积雪数据，扩容时沿用管线布局与阴影资源。
fn terrain_bindings(device: &wgpu::Device, frame_layout: &wgpu::BindGroupLayout, frame_buffer: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView, shadow_sampler: &wgpu::Sampler, width: usize)
    -> (wgpu::Texture, wgpu::Buffer, wgpu::BindGroup) {
    let sight_texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("terrain_sight"),
        size: wgpu::Extent3d { width: width as u32, height: width as u32, depth_or_array_layers: 1 },
        format: wgpu::TextureFormat::Rg8Unorm,
        dimension: wgpu::TextureDimension::D2,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        mip_level_count: 1, sample_count: 1, view_formats: &[],
    });
    let skyline_buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("skyline"),
        size: (width * width * std::mem::size_of::<[u16; 2]>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let group = frame_group(device, frame_layout, frame_buffer, shadow_view, shadow_sampler, &sight_texture, &skyline_buffer);
    (sight_texture, skyline_buffer, group)
}

//更换阴影精度时复用视野和屋顶高度数据。
fn frame_group(device: &wgpu::Device, frame_layout: &wgpu::BindGroupLayout, frame_buffer: &wgpu::Buffer,
    shadow_view: &wgpu::TextureView, shadow_sampler: &wgpu::Sampler, sight_texture: &wgpu::Texture,
    skyline_buffer: &wgpu::Buffer) -> wgpu::BindGroup {
    let sight_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        mag_filter: wgpu::FilterMode::Linear, min_filter: wgpu::FilterMode::Linear,
        ..Default::default()
    });
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("frame_bg"),
        layout: frame_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(shadow_view),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(shadow_sampler),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(&sight_texture.create_view(&Default::default())),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: skyline_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::Sampler(&sight_sampler),
            },
        ],
    })
}

impl VulkanRenderer {
    //提取本帧的泰坦音效挂点。
    pub fn take_titan_cue(&mut self) -> Option<(&'static str, Vec3)> {
        self.titan.take_cue()
    }

    //清除上一局尚未结束的泰坦动画。
    pub fn reset_titan(&mut self) {
        self.titan.reset();
    }

    //先按待启用的资源构建活动图集，通过后再整体切换。
    pub(crate) fn prepare_activity_overlays(&self, assets: &AssetDatabase)
        -> Result<crate::activity_overlays::ActivityOverlays, String> {
        crate::activity_overlays::ActivityOverlays::new(&self.device, &self.queue, assets, post::SCENE_FORMAT)
    }

    //沿用加载画面的设备和纹理，创建场景资源。
    pub fn new(display: display::Display, assets: &AssetDatabase, graphics: GraphicsSettings) -> Result<Self, String> {
        let display::Display { device, queue, surface, config, gpu_name, egui_renderer } = display;
        let output_format = config.format;
        let format = post::SCENE_FORMAT;
        let activity_overlays = crate::activity_overlays::ActivityOverlays::new(&device,&queue,assets,format)?;

        let [width, height] = graphics.scene_size(config.width, config.height);
        let depth = create_depth_texture(&device, width, height);
        let depth_view = depth.create_view(&Default::default());
        let post = post::Post::new(&device, &queue, assets, output_format, &depth, &depth_view)?;
        let shadow_view = create_shadow_texture(&device, graphics.shadow_size());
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

        let shadow_frame_layout =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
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
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: frame_buffer.as_entire_binding(),
            }],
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

        let (sight_texture, skyline_buffer, frame_bind_group) = terrain_bindings(&device, &frame_layout,
            &frame_buffer, &shadow_view, &shadow_sampler, sh_sim::voxel_world::SETTLEMENT_WIDTH);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel_instanced_shader"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("shader.wgsl"), "\n", include_str!("renderer/optics.wgsl")).into()),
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

        let shadow_pipeline = create_shadow_pipeline(&device, &shadow_pl, &shader);
        let sky_pipeline = create_sky_pipeline(&device, &main_pl, &shader, format);
        let main_pipeline = create_main_pipeline(&device, &main_pl, &shader, format, false);
        let optics = optics::Optics::new(&device, &shader, &frame_layout, &main_pl, &depth, post.color(), graphics);
        let particle_pipelines = ParticleLayer::ALL.map(|layer|
            create_particle_pipeline(&device, &main_pl, &shader, format, layer));
        let overlay_pipeline = create_overlay_pipeline(&device, &main_pl, &shader, format);
        let mark_renderer = crate::map_marks::MarkRenderer::new(&device, &main_pl, format);
        let selection_renderer = SelectionRenderer::new(&device, &main_pl, &shader, format, width, height);

        let initial_cap = 24576usize;
        let instance_buffer = create_instance_buffer(&device, initial_cap);
        let highlight_box = GpuMesh::upload(&device, &build_unit_box_mesh(0.02), "highlight_box");
        Ok(Self {
            activity_overlays,
            device,
            queue,
            surface,
            config,
            gpu_name,
            stats: RenderStats::default(),
            graphics,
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
            instance_staging: Vec::with_capacity(initial_cap),
            harvest_buckets: Vec::new(),
            highlighted_vines: Default::default(),
            light_cands: Vec::with_capacity(64),
            shadow_pipeline,
            sky_pipeline,
            main_pipeline,
            optics,
            particle_pipelines,
            overlay_pipeline,
            mark_renderer,
            selection_renderer,
            mining_cut: Default::default(),
            building_cut: Default::default(),
            scene: Default::default(),
            moving: Default::default(),
            titan: titan::TitanScene::load(assets)?,
            terrain_meshes: BTreeMap::new(),
            cut_meshes: Default::default(),
            water_meshes: BTreeMap::new(),
            edited_site: None,
            draft_preview_mesh: None,
            sky_clouds: crate::clouds::SkyCloudLayer::new(),
            highlight_box,
            egui_renderer,
        })
    }

    //切屏后即使分辨率不变也必须重建交换链。只有尺寸变化时才重建深度和后处理贴图。
    pub fn configure_surface(&mut self, width: u32, height: u32) {
        let _timing = sh_assets::profile::subsystem("client.renderer.rebuild_exchange_chain", concat!(module_path!(), "::configure_surface"));
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.apply_graphics(self.graphics);
    }

    //场景与窗口分开调整，音量、锐化等设置变化时不重建贴图。
    pub fn apply_graphics(&mut self, graphics: GraphicsSettings) {
        let old = std::mem::replace(&mut self.graphics, graphics);
        if old.shadow_size() != graphics.shadow_size() {
            self.shadow_view = create_shadow_texture(&self.device, graphics.shadow_size());
            self.frame_bind_group = frame_group(&self.device, &self.frame_layout, &self.frame_buffer, &self.shadow_view,
                &self.shadow_sampler, &self.sight_texture, &self.skyline_buffer);
        }
        let [width, height] = graphics.scene_size(self.config.width, self.config.height);
        let resized = [width, height] != [self.depth.width(), self.depth.height()];
        if resized {
            self.depth = create_depth_texture(&self.device, width, height);
            self.depth_view = self.depth.create_view(&Default::default());
            self.post.resize(&self.device, &self.depth, &self.depth_view);
            self.selection_renderer.resize(&self.device, width, height);
        }
        if resized || old.water_reflections != graphics.water_reflections || old.mirror_enabled() != graphics.mirror_enabled()
            || (old.volumetric_fog || old.light_shafts) != (graphics.volumetric_fog || graphics.light_shafts) {
            self.optics.resize(&self.device, &self.depth, self.post.color(), graphics);
        }
    }

    //只保留有可绘制表面的分块，按原分块顺序提交地形和透明水面。
    pub fn sync_dirty_chunks(&mut self, world: &mut GameWorld, assets: &AssetDatabase) {
        let _timing = sh_assets::profile::subsystem("client.renderer.topographic_grid", concat!(module_path!(), "::sync_dirty_chunks"));
        let width = world.terrain.size_x().max(world.terrain.size_z()) as usize;
        if width > self.sight_texture.width() as usize {
            (self.sight_texture, self.skyline_buffer, self.frame_bind_group) = terrain_bindings(&self.device,
                &self.frame_layout, &self.frame_buffer, &self.shadow_view, &self.shadow_sampler, width);
        }
        //积雪与洞顶天光都要读取屋顶遮蔽，砌墙时地形网格可能保持不变。
        if world.snow_amount() > 0.0 || assets.resources.biomes[world.biome.slot as usize].cavern.is_some() {
            let (first, heights) = world.terrain.take_skyline();
            if !heights.is_empty() {
                self.queue.write_buffer(&self.skyline_buffer, first as u64 * 4, bytemuck::cast_slice(heights));
            }
        }
        let dirty = world.terrain.dirty_chunks();
        if dirty.is_empty() { return; }
        let full = dirty.len() == world.terrain.chunks().len();
        if full {
            self.terrain_meshes.clear();
            self.water_meshes.clear();
            self.cut_meshes = Default::default();
        } else {
            self.cut_meshes.invalidate(dirty);
        }
        let palette = assets.palette(world.biome, sh_assets::palette::Season::Spring);
        let rebuilt: Vec<_> = dirty.par_iter()
            .filter_map(|&idx| {
                let chunk = &world.terrain.chunks()[idx];
                let (solid, water) = build_chunk_mesh(world, chunk, palette, &self.mining_cut, false);
                (!full || !solid.indices.is_empty() || !water.indices.is_empty()).then_some((idx, solid, water))
            })
            .collect();

        for (idx, solid, water) in rebuilt {
            for (cache, data, label) in [
                (&mut self.terrain_meshes, solid, "terrain_chunk"),
                (&mut self.water_meshes, water, "water_chunk"),
            ] {
                if data.indices.is_empty() {
                    cache.remove(&idx);
                } else if let Some(mesh) = cache.get_mut(&idx) {
                    mesh.update(&self.device, &self.queue, &data);
                } else {
                    cache.insert(idx, GpuMesh::allocate(&self.device, &data, label, wgpu::BufferUsages::COPY_DST));
                }
            }
        }
        world.terrain.finish_chunk_sync();
    }

    // 按需重建多层 Building2 草图预览网格（仅在草图变动时上传 1 次 GPU 缓存）
    pub fn sync_draft_mesh(&mut self, draft: &mut crate::build_editor::BuildingDraft) {
        if !draft.mesh_dirty {
            return;
        }
        draft.mesh_dirty = false;
        let data = build_draft_mesh(draft);
        self.draft_preview_mesh = if data.indices.is_empty() {
            None
        } else {
            Some(GpuMesh::upload(&self.device, &data, "building2_draft"))
        };
    }

    //建筑缓存在换图时随场景一起释放。
    pub fn sync_dirty_buildings(&mut self, world: &mut GameWorld, mode: crate::terrain_vision::BuildingVision, eye: Vec3) {
        let _timing = sh_assets::profile::subsystem("client.renderer.building_grid", concat!(module_path!(), "::sync_dirty_buildings"));
        self.scene.buildings.sync(world, &self.device, &self.queue, &mut self.building_cut, &self.mining_cut, mode, eye, self.edited_site);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn render_frame(
        &mut self,
        world: &GameWorld,
        motion: &crate::motion::RenderMotion,
        assets: &AssetDatabase,
        camera: &OrbitCamera,
        models: &mut ModelCache,
        particles: &mut ParticleSystem,
        selection: EntitySelection,
        furn_preview: Option<&FurniturePreview>,
        camp_preview: Option<CampPreview>,
        ladder_preview: Option<(IVec3, glam::IVec2, i32)>,
        party_banner_preview: Option<(u8, Vec3)>,
        template: Option<TemplateGhost<'_>>,
        draft: Option<&crate::build_editor::BuildingDraft>,
        overlays: &[OverlayBox],
        map_marks: &crate::map_marks::MapMarks,
        vision: &crate::terrain_vision::TerrainVision,
        egui_output: egui::FullOutput,
        egui_ctx: &egui::Context,
    ) -> Result<(), wgpu::SurfaceError> {
        let _timing = sh_assets::profile::subsystem("client.renderer.render_submission", concat!(module_path!(), "::render_frame"));
        let frame_tex = self.ui_surface().begin(&egui_output)?;
        let color_view = frame_tex
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let scene_time = motion.display_time(world.sim_time);
        let lighting = world.calendar.lighting_sample(world.biome, world.season);
        let cavern = assets.resources.biomes[world.biome.slot as usize].cavern.is_some();
        //晶顶维持漫反射下限，夜间只收弱定向天光，建筑与角色仍可辨识。
        let hidden_weather = world.ace_enabled() && self.graphics.disable_weather_effect_rendering;
        let weather = if hidden_weather { sh_assets::vanilla::weather::WeatherKind::Sunny } else { world.weather };
        let [w_mult, height_fog_density, sun_vis, cloud_shadow] = if cavern {
            [1.0, 0.0018, 0.0, 0.0]
        } else { self.scene.atmosphere.weather(weather, lighting.night_factor) };
        let sky_rgb = if cavern { [0.57, 0.76, 0.93] } else { [
            lighting.sky_color[0] * w_mult,
            lighting.sky_color[1] * w_mult,
            lighting.sky_color[2] * (0.94_f32.min(w_mult + 0.08)),
        ] };
        let sun_rgb = if cavern {
            let power = 1.0 - 0.28 * lighting.night_factor;
            [0.49 * power, 0.59 * power, 0.72 * power]
        } else { [
            lighting.sun_color[0] * w_mult,
            lighting.sun_color[1] * w_mult,
            lighting.sun_color[2] * w_mult,
        ] };
        let sun_dir = if cavern { Vec3::new(0.28, 1.0, -0.19).normalize() } else { lighting.sun_dir };
        //剖视和魅力视图保留地块原色，洞穴沿用晶隙光。地面投影和光束各自可关闭。
        let outside = !cavern && !vision.appeal_enabled && vision.mode == crate::terrain_vision::TerrainMode::Normal
            && vision.building == crate::terrain_vision::BuildingVision::Normal;
        let fog = outside && self.graphics.volumetric_fog;
        let shafts = outside && self.graphics.light_shafts && lighting.night_factor < 0.99 && sun_vis > 0.13;
        let volume = fog || shafts;
        let reflect = self.graphics.water_reflections && !vision.appeal_enabled;
        let need_shadow = self.graphics.shadows_enabled || shafts;
        let shadow_extent = (camera.distance * 1.45).clamp(42.0, 195.0);
        let light_vp = build_snapped_light_vp(camera.target, sun_dir, shadow_extent, self.graphics.shadow_size());
        let projection = camera.proj_matrix();
        let view_proj = projection * camera.view_matrix();
        let view_frustum = Frustum::from_view_proj(view_proj);
        let shadow_frustum = need_shadow.then(|| Frustum::from_view_proj(light_vp));
        self.sync_cut_meshes(world, assets, &view_frustum, shadow_frustum.as_ref(), camera.target);
        let eye = camera.eye_position();
        let (mirror_height, reflection_mix) = if reflect {
            let water = self.cut_meshes.water(&self.water_meshes, world, &self.mining_cut, &view_frustum);
            self.optics.surface(water, eye, egui_ctx.input(|i| i.stable_dt))
        } else { (-1.0, -1.0) };
        let main_frustum = view_frustum.with_mirror(mirror_height);
        self.prepare_models(
            world, motion, assets, models, &main_frustum, shadow_frustum.as_ref(),
            furn_preview, template.as_ref(), draft.map_or(&[][..], |d| d.fixtures.as_slice()),
        );
        let titan_qb = sh_sim::MonsterKind::TitanGary.qb_path_for_biome(world.biome);
        if world.hostiles.iter().any(|m| m.kind == sh_sim::MonsterKind::TitanGary) {
            models.ensure_rigged_creature(&self.device, assets, titan_qb);
        }
        let models = &*models;
        self.titan.update(world, scene_time, models.rigged_creature(titan_qb), particles);

        //灯具可以在画面外，只要光照范围与视野相交就参与排序。
        let light_time = sh_assets::profile::system("client.renderer.dynamic_light_screening_partitioning");
        self.light_cands.clear();
        let mut add_light = |p: Vec3, radius: f32, color, mount| {
            if view_frustum.intersects_sphere(p, radius) {
                self.light_cands.push((p.distance_squared(camera.target), p.extend(radius).to_array(), color, mount));
            }
        };
        //灯光跟随已插值的居民朝向，摘下头盔即熄灭。灯具与地面设施共用效果轨。
        for visible in &self.moving.citizens {
            let citizen = &world.citizens[visible.index];
            let Some(helmet) = citizen.gear.slot(sh_sim::GearSlot::Helmet) else { continue };
            let item = world.resources.get(helmet.resource);
            if item.meta.lamp.is_none() || citizen.gear.helmet_locked() { continue; }
            for light in particles.lights(&item.uri) {
                let pos = visible.pose.pos + Quat::from_rotation_y(visible.pose.yaw) * light.offset;
                add_light(pos, light.radius, light.color, None);
            }
        }
        if cavern {
            for &index in &self.scene.nodes.visible {
                let node = &world.harvest_nodes[index];
                if node.depleted { continue; }
                let Some(g) = node.kind.landscape(&world.resources, world.biome).and_then(|n| n.glow) else { continue };
                let pulse = 1.05 + 0.10 * (scene_time * 1.6 + (node.id % 97) as f32).sin();
                add_light(node.pos + Vec3::Y * g.height, g.radius, [g.color[0], g.color[1], g.color[2], pulse], None);
            }
        }
        for light in &particles.effect_lights {
            add_light(light.offset, light.radius, light.color, None);
        }
        let flicker = 1.0 + (scene_time * 7.3).sin() * 0.055 + (scene_time * 13.1).cos() * 0.035;
        let is_dark = world.is_dark_for_lamps();
        for prop in &world.props {
            if prop.kind == PropKind::Firepit && prop.fire.is_lit() {
                let uri = prop.hearth_uri.as_deref().unwrap_or("stonehearth:decoration:firepit");
                let rotation = glam::Quat::from_rotation_y(prop.yaw);
                for light in particles.lights(uri) {
                    let p = prop.pos + rotation * light.offset;
                    add_light(p, light.radius * flicker, light.color, None);
                }
            }
        }
        for camp in world.known_enemy_camps().filter(|c| c.kind == sh_sim::CampKind::TitanRift && c.alive_props() > 0) {
            for light in particles.lights("stonehearth:decoration:corrupt:firepit_titan") {
                let p = Vec3::from_array(camp.center) + light.offset;
                add_light(p, light.radius * flicker, light.color, None);
            }
        }
        self.scene.visible_lamps.clear();
        for &i in &self.scene.lights {
            let f = &world.furniture[i];
            if !f.built { continue; }
            let lit = f.is_lamp_lit(is_dark);
            let entry = assets.catalog.get(&f.uri);
            //切层时灯光和已发出的粒子跟随灯具显隐，镜头外的灯仍能照亮画面。
            let pos = if lit {
                if !self.mining_cut.entity_visible(f.cell)
                    || !self.building_cut.fixture_visible(f, entry) { continue; }
                self.scene.visible_lamps.insert(f.id);
                world.resources.fixture_position(&f.uri, f.pos, f.yaw)
            } else { f.pos };
            let workshop = particles.workshop_lights(motion, f);
            if workshop.is_some() || lit || f.titan_ward.is_some() {
                let lights = workshop.unwrap_or_else(|| particles.lights(&f.uri));
                let rotation = Quat::from_rotation_y(f.yaw);
                let mount = entry.filter(|e| e.is_wall_mounted).and_then(|e| e.resource_id).map(|id| (i, id));
                if workshop.is_some() || !lights.is_empty() {
                    let pulse = if workshop.is_some() || f.is_fire_source() { flicker } else { 1.0 };
                    for light in lights {
                        let p = pos + rotation * light.offset;
                        add_light(p, light.radius * pulse, light.color, mount);
                    }
                    continue;
                }
                let p = pos + Vec3::new(0.0, 1.25, 0.0);
                let uri = f.uri.as_str();
                let (rad, col) = if uri.contains("magic") || uri.contains("crystal") || uri.contains("geomancer") || uri.contains("summon") {
                    (11.5, [0.45, 0.88, 1.25, 1.05])
                } else if uri.contains("forge") || uri.contains("kiln") || uri.contains("oven") {
                    (11.0 * flicker, [1.28, 0.52, 0.20, 1.10])
                } else if f.is_fire_source() {
                    (15.0 * flicker, [1.22, 0.72, 0.28, 1.12])
                } else if uri.contains("torch") {
                    (11.5 * flicker, [1.20, 0.74, 0.30, 1.02])
                } else {
                    (10.5, [1.15, 0.90, 0.54, 0.96])
                };
                add_light(p, rad, col, mount);
            }
        }
        sh_assets::profile::count("client.renderer.candidate_point_light_source", self.light_cands.len());
        self.light_cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut point_lights_pos = [[0.0_f32; 4]; 48];
        let mut point_lights_col = [[0.0_f32; 4]; 48];
        let mut light_walls = [WallShadow::default(); 48];
        let pl_count = self.light_cands.len().min(48);
        for (i, &(_, pos, col, mount)) in self.light_cands.iter().take(48).enumerate() {
            point_lights_pos[i] = pos;
            point_lights_col[i] = col;
            if let Some((index, id)) = mount {
                light_walls[i] = WallShadow::measure(world, index, id, pos);
            }
        }
        let light_tiles = light_tiles::project(&point_lights_pos[..pl_count], view_proj, projection, camera.near);
        drop(light_time);
        let night_glow = if cavern { 1.05 } else { (0.18 + lighting.night_factor * 1.05).clamp(0.0, 1.25) };
        //落雷事件同时驱动地面闪光和雷声。
        let lightning = if cavern || hidden_weather { 0.0 } else { particles.lightning };
        let snow_cover = if !cavern && !hidden_weather && vision.mode == crate::terrain_vision::TerrainMode::Normal
            && vision.building == crate::terrain_vision::BuildingVision::Normal {
            world.snow_amount()
        } else { 0.0 };
        //地形和贴地标记先减去相机位置再投影，避免大坐标下不同大小的共面三角形产生深度差。
        //前三列只含旋转和投影，末列去掉视图平移，保留投影本身的深度项。
        let relative_vp = Mat4::from_cols(view_proj.x_axis, view_proj.y_axis, view_proj.z_axis, projection.w_axis);
        let (sight_step, sight_blend) = self.scene.atmosphere.sight(world, &self.queue, &self.sight_texture);
        let mut frame_u = FrameUniforms {
            relative_vp: relative_vp.to_cols_array_2d(),
            camera_pos: eye.extend(mirror_height).to_array(),
            inv_relative_vp: relative_vp.inverse().to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, if self.graphics.shadows_enabled { 1.0 } else { 0.0 }],
            sun_color: [sun_rgb[0], sun_rgb[1], sun_rgb[2], 1.0],
            sky_color: [sky_rgb[0], sky_rgb[1], sky_rgb[2], assets.vanilla.terrain[world.biome.slot as usize].plains_max() as f32],
            //第四分量标示洞穴平原高度，供地表和水面统一计算光柱。
            ground_color: if cavern {
                [0.36, 0.32, 0.49, assets.vanilla.terrain[world.biome.slot as usize].plains_max() as f32]
            } else { [
                lighting.ground_color[0] * w_mult,
                lighting.ground_color[1] * w_mult,
                lighting.ground_color[2] * w_mult,
                0.0,
            ] },
            fog_params: [240.0, 680.0, scene_time, f32::from(u8::from(vision.appeal_enabled))],
            point_light_meta: [pl_count as f32, night_glow, lightning, cloud_shadow],
            grass_colors: models.grass_colors(),
            weather_extra: [snow_cover, height_fog_density, lighting.night_factor, sun_vis],
            point_lights_pos,
            point_lights_col,
            light_walls,
            terrain_size: [world.terrain.size_x() as u32, world.terrain.size_z() as u32],
            sight_step,
            sight_blend,
            static_instances: 0,
            //零关闭，最大值仅绘制地形与实墙，预览存在时记下独立的结构实例。
            grid_instance: if map_marks.voxel_grid { u32::MAX } else { 0 },
            tile_scale: [light_tiles::SIDE as f32 / self.depth.width() as f32, light_tiles::SIDE as f32 / self.depth.height() as f32],
            light_tiles,
            effects: [fog as u32, shafts as u32, self.graphics.enhanced_lighting as u32],
            reflection_mix,
        };

        self.instance_staging.clear();
        let dim_terrain = world.ace_enabled() && self.graphics.enable_building_filter && (draft.is_some() || template.is_some());
        let terrain_tint = if dim_terrain { 0.72 } else { 1.0 };
        self.instance_staging.push(InstanceRaw {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            tint: [terrain_tint, terrain_tint, terrain_tint, 0.0],
        });

        let mut main_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut water_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(64);
        let mut shadow_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut overlay_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(16);
        let mut highlighted = SelectionInstances::default();
        let mut planned = SelectionInstances::default();

        //按网格的真实边界裁剪地形和水面，水面不投射实心阴影。
        let mut visible_chunks = 0usize;
        let base = |i: usize| self.mining_cut.uses_base(world.terrain.chunks()[i].coord.y);
        for mesh in self.terrain_meshes.iter().filter_map(|(&i, mesh)| base(i).then_some(mesh)).chain(self.cut_meshes.solids()) {
            if main_frustum.intersects_aabb(mesh.model_min, mesh.model_max) {
                visible_chunks += 1;
                main_draws.push(InstancedDraw::new(mesh, 0..1));
            }
            if shadow_frustum.as_ref().is_some_and(|s| s.intersects_aabb(mesh.model_min, mesh.model_max)) {
                shadow_draws.push(InstancedDraw::new(mesh, 0..1));
            }
        }
        for mesh in self.cut_meshes.water(&self.water_meshes, world, &self.mining_cut, &view_frustum) {
            water_draws.push(InstancedDraw::new(mesh, 0..1));
        }

        //落营预览与实物共用模型、缩放和朝向，搬迁时保留原有的升级外观。
        let camp_ghost = |cell: IVec3, turns: u8, scale: f32| {
            Mat4::from_translation(cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
                * Mat4::from_rotation_y(sh_sim::WorldProp::yaw_for(turns))
                * Mat4::from_scale(Vec3::splat(scale))
        };
        if let Some(CampPreview::Land { cell, hearth, turns }) = camp_preview {
            let kingdom = world.player_kingdom(world.viewer);
            let profile = world.players.iter().find(|p| p.player_id == world.viewer).and_then(|p| p.kingdom_profile);
            let buff = world.pending_embark.as_ref().map_or(sh_sim::TownBannerBuff::None,
                |p| sh_sim::TownBannerBuff::from_style(p.banner_buff_idx));
            for (kind, center) in [(PropKind::CampStandard, cell), (PropKind::Firepit, hearth)] {
                planned.push(models.prop_mesh(kind, kingdom, profile, buff), camp_ghost(center, turns, sh_sim::WorldProp::INITIAL_SCALE),
                    [1.0, 1.0, 1.0, 0.75]);
            }
        }
        for prop in &world.props {
            let Some(mesh) = models.camp_mesh(world, prop) else { continue };
            let cell = prop.pos.floor().as_ivec3();
            if let Some(CampPreview::Move { id, cell: target, turns }) = camp_preview && id == prop.id {
                planned.push(mesh, camp_ghost(target, turns, prop.scale), [1.0, 1.0, 1.0, 0.75]);
                if target == cell { continue; }
            }
            if !self.mining_cut.entity_visible(cell) { continue; }
            let model = Mat4::from_translation(prop.pos)
                * Mat4::from_rotation_y(prop.yaw)
                * Mat4::from_scale(Vec3::splat(prop.scale));
            let instance = InstanceRaw {
                model: model.to_cols_array_2d(),
                tint: vision.probe.tint(cell,[1.0,1.0,1.0,0.0]),
            };
            if let Some(color) = selection.item_color(SelectedTarget::CampProp(prop.id), instance.tint) {
                highlighted.push(mesh, model, color);
            }
            push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
        }

        //绘制小队战旗和放置预览。
        for (target, _, party, pos) in crate::ui::ownership::flags(world) {
            let cell = pos.floor().as_ivec3();
            if !self.mining_cut.entity_visible(cell) { continue; }
            if !main_frustum.intersects_sphere(pos + Vec3::Y * 1.5, 3.0)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(pos + Vec3::Y * 1.5, 3.0))
            {
                continue;
            }
            let mat = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(0.11));
            let mesh = models.party_banner_mesh(party.index as usize);
            if let Some(color) = selection.color(target) {
                highlighted.push(mesh, mat, color);
            }
            let inst = [InstanceRaw {
                model: mat.to_cols_array_2d(),
                tint: [1.0, 1.0, 1.0, 0.0],
            }];
            push_bucket(&mut self.instance_staging, &inst, mesh, &mut main_draws, &mut shadow_draws);
        }
        if let Some((pi, pos)) = party_banner_preview {
            let mat = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(0.11));
            let rgb = world
                .town(world.viewer).parties
                .get(pi as usize)
                .map_or([255, 220, 120], |p| p.color_rgb);
            planned.push(
                models.party_banner_mesh(pi as usize),
                mat,
                [rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 0.72],
            );
        }

        //普通采集点和地标植被按物种和采空状态合批，重复利用已分配的实例空间。
        let vine = match selection.selected {
            Some(SelectedTarget::HarvestNode(id)) if self.graphics.highlight_entire_vine_on_select && world.ace_enabled() => Some(id),
            _ => None,
        };
        if self.highlighted_vines.0 != vine || vine.is_some() && self.highlighted_vines.1 != world.spatial.layout.nodes {
            self.highlighted_vines = (vine, world.spatial.layout.nodes, vine.map(|id| world.vine_group(id)).unwrap_or_default());
        }
        let harvest_buckets = &mut self.harvest_buckets;
        harvest_buckets.resize_with(models.harvest_batch_count(), Vec::new);
        for bucket in harvest_buckets.iter_mut() { bucket.clear(); }
        for &index in &self.scene.nodes.visible {
            let node = &world.harvest_nodes[index];
            let model = &mut self.scene.node_models[index];
            if model.w_axis.w == 0.0 {
                *model = Mat4::from_scale_rotation_translation(Vec3::splat(node.scale), Quat::from_rotation_y(node.yaw), node.pos);
            }
            let b_idx = models.harvest_batch(node);
            let luminous = cavern && !vision.appeal_enabled && !node.depleted && node.kind.landscape(&world.resources, world.biome).is_some_and(|n| n.glow.is_some());
            let tint = vision.probe.tint(node.cell, [1.0, 1.0, 1.0, if luminous { -2.0 } else { 0.0 }]);
            harvest_buckets[b_idx].push(InstanceRaw {
                model: model.to_cols_array_2d(),
                tint,
            });
            let highlight = vine.filter(|_| self.highlighted_vines.2.contains(&node.id)).unwrap_or(node.id);
            if let Some(color) = selection.item_color(SelectedTarget::HarvestNode(highlight), tint) {
                highlighted.push(models.harvest_batch_mesh(b_idx), *model, color);
            }
        }
        for (i, instances) in harvest_buckets.iter().enumerate() {
            if instances.is_empty() { continue; }
            let mesh = models.harvest_batch_mesh(i);
            push_bucket(&mut self.instance_staging, instances, mesh, &mut main_draws, &mut shadow_draws);
        }

        //合并田垄、沟渠和作物的绘制批次。
        let mut plantable_dirt_bucket: Vec<InstanceRaw> = Vec::new();
        let mut furrow_dirt_bucket: Vec<InstanceRaw> = Vec::new();
        let mut fertilizer_buckets: HashMap<usize, Vec<InstanceRaw>> = HashMap::new();
        let mut crop_buckets: HashMap<(CropId, u8), Vec<InstanceRaw>> = HashMap::new();

        for &index in &self.scene.plots.visible {
            let plot = &world.farm_plots[index];
            let p = plot.world_center();
            let (soil, bucket) = match plot.state {
                FarmPlotState::Untilled => continue,
                FarmPlotState::TilledFurrow => (&models.farm_furrow_dirt, &mut furrow_dirt_bucket),
                _ => (&models.farm_plantable_dirt, &mut plantable_dirt_bucket),
            };
            let dirt_mat = Mat4::from_translation(p + Vec3::Y * FARM_SOIL_LIFT)
                * Mat4::from_scale(Vec3::splat(FARM_SOIL_SCALE));
            if let Some(color) = selection.color(SelectedTarget::FarmZone(plot.zone_id)) {
                highlighted.push(soil, dirt_mat, color);
            }
            bucket.push(InstanceRaw { model: dirt_mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] });
            if let Some(item) = plot.fertilizer
                && let Ok(zone_idx) = world.farm_zones.binary_search_by_key(&plot.zone_id, |z| z.id) {
                let zone = &world.farm_zones[zone_idx];
                let layout = if zone.underground { u8::MAX } else { zone.layout };
                if let Some(&mesh) = models.fertilizer_models.get(&(item, layout)) {
                    fertilizer_buckets.entry(mesh).or_default().push(InstanceRaw {
                        model: dirt_mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0],
                    });
                }
            }
            let (crop, stage) = match plot.state {
                FarmPlotState::Growing { crop, stage, .. } => (crop, stage),
                FarmPlotState::Mature { crop, .. } if plot.mature_model > 0 => {
                    let def = world.crops.get(crop);
                    (crop, def.mature_stage() + u8::from(def.rot_qb_path.is_some()) + plot.mature_model)
                }
                FarmPlotState::Mature { crop, .. } | FarmPlotState::Renewing { crop, .. } =>
                    (crop, world.crops.get(crop).mature_stage()),
                FarmPlotState::Withered { crop } => {
                    let def = world.crops.get(crop);
                    (crop, def.mature_stage() + u8::from(def.rot_qb_path.is_some()))
                }
                _ => continue,
            };
            let yaw = (((plot.cell.x * 73 + plot.cell.z * 31) & 3) as f32) * std::f32::consts::FRAC_PI_2;
            let scale = if matches!(plot.state, FarmPlotState::Mature { .. }) { plot.giant_scale } else { 1.0 };
            let crop_mat = Mat4::from_translation(p + Vec3::Y * models.crop_model(crop).origin_y)
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::splat(world.crops.get(crop).model_scale * scale));
            crop_buckets.entry((crop, stage)).or_default().push(InstanceRaw {
                model: crop_mat.to_cols_array_2d(),
                tint: vision.probe.tint(plot.cell, [1.0, 1.0, 1.0, 0.0]),
            });
        }
        push_bucket(
            &mut self.instance_staging,
            &plantable_dirt_bucket,
            &models.farm_plantable_dirt,
            &mut main_draws,
            &mut shadow_draws,
        );
        push_bucket(
            &mut self.instance_staging,
            &furrow_dirt_bucket,
            &models.farm_furrow_dirt,
            &mut main_draws,
            &mut shadow_draws,
        );
        for (mesh, bucket) in fertilizer_buckets {
            push_bucket(&mut self.instance_staging, &bucket, &models.fertilizer_meshes[mesh], &mut main_draws, &mut shadow_draws);
        }
        for ((crop, stage), bucket) in crop_buckets {
            push_bucket(
                &mut self.instance_staging,
                &bucket,
                models.crop_model(crop).stage(stage),
                &mut main_draws,
                &mut shadow_draws,
            );
        }

        //竣工街区与在建楼层共用主视锥和阴影裁剪。
        self.scene.buildings.draw(&main_frustum, shadow_frustum.as_ref(), selection, &mut highlighted,
            &mut main_draws, &mut shadow_draws);

        let mut scaf_body_bucket: Vec<InstanceRaw> = Vec::new();
        let mut scaf_top_bucket: Vec<InstanceRaw> = Vec::new();
        //临时梯、独立梯和悬停预览均按建造者所属王国选择模型。
        let ladder_slot = |owner| world.players.iter().find(|p| p.player_id == owner)
            .and_then(|p| p.kingdom_profile).map_or(0, |slot| slot as usize + 1);
        let ladder_mesh = |slot: usize| if slot == 0 { &models.ladder_segment }
            else { models.custom_ladders[slot - 1].as_ref().unwrap_or(&models.ladder_segment) };
        let mut ladder_buckets: Vec<Vec<InstanceRaw>> = (0..=models.custom_ladders.len()).map(|_| Vec::new()).collect();
        for site in world.unfinished_buildings() {
            for s in &site.scaffolds {
                if s.removed || !s.built && s.reserved_by.is_none() || !self.mining_cut.entity_visible(s.cell) {
                    continue;
                }
                let p = Vec3::new(s.cell.x as f32 + 0.5, s.cell.y as f32, s.cell.z as f32 + 0.5);
                if !main_frustum.intersects_sphere(p, 1.8) && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p, 1.8)) {
                    continue;
                }
                let yaw = (s.normal_xz.x as f32).atan2(s.normal_xz.y as f32);
                let mat = Mat4::from_translation(p) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(0.1));
                //施工预览和建成的站板共用朝向、尺寸和模型。
                if !s.built {
                    planned.push(&models.scaffold_top, mat, [0.52, 0.9, 1.0, 0.47]);
                    continue;
                }
                let inst = InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                };
                if s.is_top_of_col {
                    scaf_top_bucket.push(inst);
                } else {
                    scaf_body_bucket.push(inst);
                }
            }
            let slot = ladder_slot(site.owner);
            for l in &site.ladders {
                if l.removed || !l.built && l.reserved_by.is_none() || !self.mining_cut.entity_visible(l.cell) {
                    continue;
                }
                let p = Vec3::new(l.cell.x as f32 + 0.5, l.cell.y as f32, l.cell.z as f32 + 0.5);
                if !main_frustum.intersects_sphere(p, 1.8) && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p, 1.8)) {
                    continue;
                }
                let yaw = (l.normal_xz.x as f32).atan2(l.normal_xz.y as f32);
                let mat = Mat4::from_translation(p) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(0.1));
                if !l.built {
                    planned.push(ladder_mesh(slot), mat, [0.52, 0.9, 1.0, 0.47]);
                    continue;
                }
                ladder_buckets[slot].push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        //悬停预览和已下单的梯节共用同一组变换，完工后切换到实体与阴影批次。
        let ladders = world.standalone_ladders.iter().map(|l| (l.owner, Some(l.id), l.base, l.normal_xz, l.height, Some(l.built.as_slice())))
            .chain(ladder_preview.map(|(base, normal, height)| (world.viewer, None, base, normal, height, None)));
        for (owner, lad_id, base, normal, height, built) in ladders {
            let slot = ladder_slot(owner);
            let rotation = Mat4::from_rotation_y((normal.x as f32).atan2(normal.y as f32));
            let lad_hl = lad_id.and_then(|id| selection.color(SelectedTarget::StandaloneLadder(id)));
            for dy in 0..height {
                let cell = base + IVec3::Y * dy;
                if !self.mining_cut.entity_visible(cell) { continue; }
                let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if !main_frustum.intersects_sphere(pos, 1.8) && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(pos, 1.8)) { continue; }
                let mat = Mat4::from_translation(pos) * rotation * Mat4::from_scale(Vec3::splat(0.1));
                if let Some(color) = lad_hl {
                    highlighted.push(ladder_mesh(slot), mat, color);
                }
                if built.is_some_and(|parts| parts[dy as usize]) {
                    ladder_buckets[slot].push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] });
                } else {
                    planned.push(ladder_mesh(slot), mat, [0.52, 0.9, 1.0, 0.47]);
                }
            }
        }
        push_bucket(&mut self.instance_staging, &scaf_body_bucket, &models.scaffold_body, &mut main_draws, &mut shadow_draws);
        push_bucket(&mut self.instance_staging, &scaf_top_bucket, &models.scaffold_top, &mut main_draws, &mut shadow_draws);
        for (slot, bucket) in ladder_buckets.iter().enumerate() {
            push_bucket(&mut self.instance_staging, bucket, ladder_mesh(slot), &mut main_draws, &mut shadow_draws);
        }

        let furniture_time = sh_assets::profile::system("client.renderer.furniture_equipment");
        //孵化期间按原蛋模型的原点叠放在台座上。
        if world.has_nests() {
            for &index in &self.scene.furniture.visible {
                let f = &world.furniture[index];
                let Some(mesh) = world.egg_model(f).and_then(|path| models.equipment_mesh(path, 0)) else { continue };
                if !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { continue; }
                let axis = Quat::from_rotation_y(f.yaw);
                let mat = Mat4::from_scale_rotation_translation(Vec3::splat(0.08), axis, f.pos);
                let instance = InstanceRaw { model: mat.to_cols_array_2d(), tint: vision.probe.tint(f.cell, [1.0, 1.0, 1.0, 0.0]) };
                push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
            }
        }
        //岸桩与水下鱼笼共用选中轮廓，笼体随水面升降，触发后浮出水面。
        if !world.resources.activities.fishing.is_empty() {
            for &index in &self.scene.furniture.visible {
                let f = &world.furniture[index];
                let Some(trap) = f.fish_trap() else { continue };
                let rule = &world.resources.activities.fishing[&f.uri];
                let ready = trap.due.is_some_and(|n| n <= world.tick_count);
                let tint = vision.probe.tint(f.cell, [1.0, 1.0, 1.0, 0.0]);
                let rotation = Quat::from_rotation_y(f.yaw);
                let basket = trap.water.as_vec3() + Vec3::new(0.5, if ready { 0.9 } else { 0.3 }, 0.5);
                for (qb, pos) in rule.models.iter().zip([f.pos, basket]) {
                    let Some(mesh) = models.equipment_mesh(qb, 0) else { continue };
                    if !self.mining_cut.entity_visible(pos.floor().as_ivec3()) { continue; }
                    let scale = Vec3::splat(f32::from(rule.scale) / 1000.0);
                    let transform = Mat4::from_scale_rotation_translation(scale, rotation, pos);
                    if let Some(color) = selection.item_color(SelectedTarget::Furniture(f.id), tint) {
                        highlighted.push(mesh, transform, color);
                    }
                    let instance = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
                }
            }
        }
        //植株位置随盆旋转，叠层花瓣共用同一生长阶段，随机花色在读档后保持一致。
        if let Some(defs) = &world.crops.planters {
            for &index in &self.scene.furniture.visible {
                let f = &world.furniture[index];
                let Some(p) = f.planter.as_ref().and_then(|s| s.plant.as_ref()) else { continue };
                if !f.built || !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { continue; }
                let pot = &defs.pots[&f.uri];
                let crop = &defs.crops[p.crop];
                let stage = &crop.stages[p.stage];
                let origin = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
                let axis = Quat::from_rotation_y(f.yaw);
                for (n, loc) in pot.slots.iter().enumerate() {
                    let [x, y, z] = loc.offset;
                    let pos = origin + axis * Vec3::new(-x, y, -z);
                    for (k, part) in stage.parts.iter().enumerate() {
                        if stage.random && k != (f.id as usize + n) % stage.parts.len() { continue; }
                        let Some(mesh) = models.equipment_mesh(&part.model, 0) else { continue };
                        let angle = part.rotation.unwrap_or(loc.rotation).to_radians();
                        let rotation = axis * Quat::from_rotation_y(angle);
                        let scale = Vec3::splat(crop.scale * pot.scale * part.scale);
                        let mat = Mat4::from_scale_rotation_translation(scale, rotation, pos)
                            * Mat4::from_translation(-Vec3::from_array(part.offset));
                        let color = if part.glow { [1.35, 1.35, 1.35, 0.0] }
                            else if p.pollinated_until > world.tick_count { [1.24, 1.16, 0.84, 0.0] }
                            else { [1.0, 1.0, 1.0, 0.0] };
                        let instance = InstanceRaw { model: mat.to_cols_array_2d(), tint: vision.probe.tint(f.cell, color) };
                        push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
                    }
                }
            }
        }
        if !world.resources.water.pipes.is_empty() {
            for &index in &self.scene.furniture.visible {
                let f = &world.furniture[index];
                let Some(path) = f.pipe_model(&world.resources) else { continue };
                let Some(mesh) = models.equipment_mesh(path, 0) else { continue };
                if !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { continue; }
                let axis = f.pipe_axis();
                let rotation = if axis.x != 0 { Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) } else { Quat::IDENTITY };
                let mut segments = [InstanceRaw { model: [[0.0; 4]; 4], tint: [0.0; 4] }; 32];
                let mut count = 0;
                for n in 1..=i32::from(f.water_device.length) {
                    let cell = f.cell + axis * n;
                    if !self.mining_cut.entity_visible(cell) { continue; }
                    let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                    let mat = Mat4::from_scale_rotation_translation(Vec3::splat(0.095), rotation, pos);
                    let tint = vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]);
                    segments[count] = InstanceRaw { model: mat.to_cols_array_2d(), tint };
                    count += 1;
                }
                if count > 0 { push_bucket(&mut self.instance_staging, &segments[..count], mesh, &mut main_draws, &mut shadow_draws); }
            }
        }
        if let Some(mesh) = models.entity_mesh(QUEST_CHEST) {
            for depot in world.campaigns.quest_storage.values() {
                if !self.mining_cut.entity_visible(depot.cell) { continue; }
                let mat = Mat4::from_translation(depot.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5))
                    * Mat4::from_scale(Vec3::splat(0.1));
                let tint = if depot.enabled { [1.0, 1.0, 1.0, 0.0] } else { [0.6, 0.6, 0.6, 0.0] };
                let item = InstanceRaw { model: mat.to_cols_array_2d(), tint };
                push_bucket(&mut self.instance_staging, &[item], mesh, &mut main_draws, &mut shadow_draws);
            }
        }
        let mut furn_buckets: HashMap<&str, usize> = HashMap::new();
        let batches = &mut self.scene.furniture_batches;
        let fixtures = self.scene.furniture.visible.iter().filter_map(|&index| {
            let f = &world.furniture[index];
            if f.fish_trap().is_some() { return None; }
            if !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { return None; }
            let mut mat = self.scene.fixture_models[index];
            if let Some(height) = world.floating_height(f) { mat.w_axis.y += height - f.pos.y; }
            let variant = self.moving.fixture_model(world, f).filter(|path| models.entity_mesh(path).is_some());
            let staged = !f.built && f.delivery == sh_sim::installation::Delivery::OnSite;
            Some((f.id, f.uri.as_str(), mat, f.cell, f.built, staged, variant, f.gizmo.map(|g| (f, g.kind))))
        });
        //剧情闸门和城内门使用相同的模型原点、骨架、开关效果及阴影。
        let gate = self.scene.doors.visible_gates.iter().map(|&(id, pos)| {
            let uri = sh_sim::campaigns_visitors::DragonGuard::GATE_URI;
            let mat = crate::model_cache::fixture_transform(assets.catalog.get(uri), pos, 0.0);
            (id, uri, mat, pos.floor().as_ivec3(), true, false, None, None)
        });
        for (id, uri, mat, cell, built, staged, variant, gizmo) in fixtures.chain(gate) {
            let tint = if built {
                let lit = f32::from(self.scene.visible_lamps.contains(&id));
                vision.probe.tint(cell, [1.0, 1.0, 1.0, lit])
            } else if staged {
                [0.54, 0.96, 0.67, 0.46]
            } else {
                [0.45, 0.85, 1.0, 0.42]
            };
            let highlight = selection.item_color(SelectedTarget::Furniture(id), tint);
            if built && variant.is_none() && let Some((open, start)) = self.scene.doors.by_id.get(&id).and_then(|door| door.action)
                && let Some(model) = models.door_models.get(uri)
                && let Some(pose) = model.pose(open, scene_time - start)
            {
                for part in &model.parts {
                    let transform = mat * pose(&part.bone_name);
                    if let Some(color) = highlight { highlighted.push(&part.mesh, transform, color); }
                    let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket(&mut self.instance_staging, &[raw], &part.mesh, &mut main_draws, &mut shadow_draws);
                }
                continue;
            }
            if built && variant.is_none() && let Some((f, kind)) = gizmo && let Some(model) = models.gizmo_models.get(&kind) {
                model.visit(models, f, mat, scene_time, |mesh, transform| {
                    if let Some(color) = highlight { highlighted.push(mesh, transform, color); }
                    let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket(&mut self.instance_staging, &[raw], mesh, &mut main_draws, &mut shadow_draws);
                });
                continue;
            }
            if built && variant.is_none() && let Some(device) = models.workshop_models.get(uri) {
                let work = motion.bench(id).map(|b| b.age);
                if device.moving(work.is_some()) {
                    for part in &device.parts {
                        let transform = mat * device.transform(&part.bone_name, work, scene_time);
                        if let Some(color) = highlight { highlighted.push(&part.mesh, transform, color); }
                        let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                        push_bucket(&mut self.instance_staging, &[raw], &part.mesh, &mut main_draws, &mut shadow_draws);
                    }
                    continue;
                }
            }
            let uri = variant.unwrap_or(uri);
            if let Some(color) = highlight && let Some(mesh) = models.entity_mesh(uri) {
                highlighted.push(mesh, mat, color);
            }
            if !built {
                if let Some(mesh) = models.entity_mesh(uri) { planned.push(mesh, mat, tint); }
                continue;
            }
            let next = furn_buckets.len();
            let slot = *furn_buckets.entry(uri).or_insert_with(|| {
                if next == batches.len() { batches.push(Vec::new()); }
                batches[next].clear();
                next
            });
            batches[slot].push(InstanceRaw {
                model: mat.to_cols_array_2d(),
                tint,
            });
        }
        //模板、拖动预览和施工中尚未安装的配件按完工时相同的格线对齐。
        let planned_transform = |uri: &str, center: Vec3, yaw: f32| {
            let pos = world.resources.fixture_position(uri, center, yaw);
            crate::model_cache::fixture_transform(assets.catalog.get(uri), pos, yaw)
        };
        let mut blueprint = None;
        if let Some(template) = template {
            let tint = if template.valid { [0.60, 0.90, 1.0, 0.58] } else { [1.0, 0.28, 0.24, 0.68] };
            if let Some(mesh) = template.mesh {
                blueprint = Some((mesh, Mat4::from_translation(template.origin.as_vec3()), tint));
            }
            for fx in &template.bp.fixtures {
                let pos = (template.origin + fx.local_pos).as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if let Some(mesh) = models.entity_mesh(&fx.uri) {
                    let mat = planned_transform(&fx.uri, pos, (fx.rotation_deg as f32).to_radians());
                    planned.push(mesh, mat, tint);
                }
            }
        }
        if let Some(draft) = draft {
            let ceiling = if draft.fixtures.is_empty() { i32::MAX } else { draft.ceiling() };
            for fixture in &draft.fixtures {
                if !draft.visible_fixture(fixture, ceiling) { continue; }
                let pos = fixture.local_pos.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if !main_frustum.intersects_sphere(pos, 3.0) { continue; }
                let mat = planned_transform(&fixture.uri, pos, (fixture.rotation_deg as f32).to_radians());
                let color = [0.45, 0.86, 1.0, 0.55];
                if let Some(mesh) = models.entity_mesh(&fixture.uri) { planned.push(mesh, mat, color); }
            }
        }
        if let Some(prev) = furn_preview {
            let color = if prev.problem.is_some() { [1.0, 0.23, 0.16, 0.68] } else { [0.35, 0.92, 1.0, 0.55] };
            for (uri, cell) in prev.pieces() {
                let Some(mesh) = models.entity_mesh(uri) else { continue };
                let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                planned.push(mesh, planned_transform(uri, pos, prev.yaw), color);
            }
        }
        for (uri, slot) in furn_buckets {
            if let Some(mesh) = models.entity_mesh(uri) {
                push_bucket(&mut self.instance_staging, &batches[slot], mesh, &mut main_draws, &mut shadow_draws);
            }
        }
        drop(furniture_time);
        //地形、建筑、植株和已安装的家具可以积雪，后续人物与运动物体不参与。
        frame_u.static_instances = self.instance_staging.len() as u32;

        //物品用编译后的连续编号直接定位，清空和提交只访问可见的资源类型。
        let items_time = sh_assets::profile::system("client.renderer.ground_materials_accessories");
        let res_buckets = &mut self.scene.resource_batches;
        let active_resources = &mut self.scene.active_resources;
        for id in active_resources.drain(..) { res_buckets[id.0 as usize].clear(); }
        res_buckets.resize_with(world.resources.len(), Vec::new);
        let mut push_res_instance = |kind: ResourceId, raw: InstanceRaw| {
            let bucket = &mut res_buckets[kind.0 as usize];
            if bucket.is_empty() { active_resources.push(kind); }
            bucket.push(raw);
        };
        let mut creature_buckets: HashMap<&str, Vec<InstanceRaw>> = HashMap::new();
        for &index in &self.scene.items.visible {
            let item = &world.dropped_items[index];
            let r_scale = world.resources.get(item.kind).iconic_scale;
            let model = Mat4::from_translation(item.pos) * Mat4::from_scale(Vec3::splat(r_scale));
            let color = selection.item_color(SelectedTarget::DroppedItem(item.id), [1.0, 1.0, 1.0, 0.0]);
            if let Some(qb) = world.decay_stage(item.kind, item.food).and_then(|d| d.model.as_deref())
                && let Some(mesh) = models.entity_mesh(qb) {
                if let Some(color) = color { highlighted.push(mesh, model, color); }
                creature_buckets.entry(qb).or_default().push(InstanceRaw {
                    model: model.to_cols_array_2d(),
                    tint: vision.probe.tint(item.cell, [1.0, 1.0, 1.0, 0.0]),
                });
                continue;
            }
            if let Some(color) = color {
                highlighted.push(models.resource_mesh(item.kind), model, color);
            }
            push_res_instance(
                item.kind,
                InstanceRaw {
                    model: model.to_cols_array_2d(),
                    tint: vision.probe.tint(item.cell, [1.0, 1.0, 1.0, 0.0]),
                },
            );
        }

        //到场待装的配件按物品比例摆放。安装完成后只绘制正式家具。
        for &(cell, kind, yaw) in &self.moving.site_items {
            let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let model = Mat4::from_scale_rotation_translation(
                Vec3::splat(world.resources.get(kind).iconic_scale), Quat::from_rotation_y(yaw), pos,
            );
            push_res_instance(kind, InstanceRaw {
                model: model.to_cols_array_2d(), tint: vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]),
            });
        }

        //敌营存放的物品沿用原件模型，只有酋长离场返还后才进入玩家的物资列表。
        for (cell, kind) in world.raid_store_items() {
            let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            if !main_frustum.intersects_sphere(pos, 1.5)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(pos, 1.5)) { continue; }
            let model = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(world.resources.get(kind).iconic_scale));
            push_res_instance(kind, InstanceRaw {
                model: model.to_cols_array_2d(), tint: vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]),
            });
        }

        //同批物品使用工作台的统一落点和物品自身的模型比例。
        for order in world.workshops.iter().flat_map(|w| &w.orders).filter(|o| o.laid > 0 || !o.products.is_empty()) {
            let Some((cell, base, yaw)) = Self::ingredient_surface(
                &self.building_cut, &self.mining_cut, &self.scene.furniture_by_id, world, assets, order,
            ) else { continue; };
            if !main_frustum.intersects_sphere(base, 1.5)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(base, 1.5)) { continue; }
            let table = Mat4::from_translation(base) * Mat4::from_rotation_y(yaw);
            let lifting = order.bench_id.is_none() && !order.products.is_empty()
                && world.citizens.iter().any(|c| matches!(c.task, sh_sim::CitizenTask::CraftHandling(action) if action.lifting(order.id)));
            let skip = usize::from(lifting);
            for item in order.worktop_items().skip(skip) {
                let rid = item.resource_id();
                let model = table * Mat4::from_scale(Vec3::splat(world.resources.get(rid).iconic_scale));
                push_res_instance(rid, InstanceRaw { model: model.to_cols_array_2d(), tint: vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]) });
            }
        }

        drop(items_time);
        let citizens_time = sh_assets::profile::system("client.renderer.bones_equipment_population");
        //以共享网格为单位提交，服装和四肢相同的不同外观也可以一起绘制。
        let buckets = &mut self.scene.body_parts;
        let active_bodies = &mut self.scene.active_bodies;
        for id in active_bodies.drain(..) { buckets[id].clear(); }
        buckets.resize_with(models.body.meshes.len(), Vec::new);
        let mut push_body = |id: usize, instance: InstanceRaw| {
            if buckets[id].is_empty() { active_bodies.push(id); }
            buckets[id].push(instance);
        };
        let mut tool_buckets: [Vec<InstanceRaw>; HeldTool::COUNT] = std::array::from_fn(|_| Vec::new());


        //单份餐食和其他按路径加载的实体共用模型缓存与绘制批次。
        let mut equip_buckets: HashMap<(&str, u8), Vec<InstanceRaw>> = HashMap::new();
        struct PreparedCitizen<'a> {
            root: Mat4,
            reused: bool,
            in_main: bool,
            tpl_idx: usize,
            highlight: Option<[f32; 4]>,
            pat: Option<sh_sim::walk::Reaction>,
            carry: Option<(ResourceId, Option<&'a str>, Mat4)>,
            tools: [Option<(HeldTool, Mat4)>; 2],
            equips: Vec<(&'a str, u8, Mat4)>,
        }
        //近景、远景和阴影共用显示时间，缩放镜头不改变动作进度。
        let prep_one = |(visible, body): (&prepare::VisibleCitizen, &mut animation::BodyFrame)| -> PreparedCitizen<'_> {
            let citizen = &world.citizens[visible.index];
            let _resident = sh_assets::profile::citizen(citizen.id, "client.renderer.bones_animation");
            let mut pose = visible.pose;
            let in_main = visible.main;
            let tpl_idx = visible.template;
            let tpl = &models.citizen_templates[tpl_idx];
            let rig_kind = tpl.rig_kind;
            let reaction = world.walk_response(citizen);
            let nod = reaction.map(|(_, viewer, r)| reaction::respond(r, viewer, &mut pose, models, rig_kind));
            let entity_mat = if let Some(carry) = visible.grabbed {
                carry * Mat4::from_scale(Vec3::splat(tpl.render_scale))
            } else {
                Mat4::from_translation(pose.pos)
                    * Mat4::from_rotation_y(pose.yaw)
                    * Mat4::from_scale(Vec3::splat(tpl.render_scale))
            };
            let highlight = selection.color(SelectedTarget::Citizen(citizen.id));
            let shot = if crate::motion::Pose::uses_weapon_clip(pose.anim_state)
                || pose.anim_blend < 0.999 && crate::motion::Pose::uses_weapon_clip(pose.prev_anim_state)
            {
                world.ranged_weapon(citizen).and_then(|weapon| models.flights[&weapon.flight.kind].shot.as_ref())
            } else { None };
            let recipe = motion.craft_recipe(citizen.id);
            let work = models.crafts.get(recipe, rig_kind)
                .map(|action| (action.as_ref(), crate::motion::craft_age(citizen, pose.anim_time)));
            let sample = models.citizen_bones(rig_kind, &pose, shot, work);
            let local = |bone: &str| {
                let mat = sample(bone);
                if let Some(tilt) = nod && bone == "head" { mat * tilt } else { mat }
            };
            let reused = body.reuse(citizen.id, tpl_idx, &pose, recipe, reaction.is_some());
            if !reused {
                body.parts.clear();
                body.parts.extend(tpl.parts.iter().map(|part| part.sample(&local, &pose, citizen.id)));
            }
            let attachment = |bone: &str| entity_mat * local(bone);
            let carry = visible.carry.filter(|_| reaction.is_none()).map(|id| {
                let mat = if pose.anim_state == sh_sim::AnimState::Promote
                    && pose.anim_time >= citizen.promotion_clip(&world.resources).main_hand
                {
                    attachment("mainHand")
                } else {
                    attachment("carry")
                };
                (id, citizen.held_variant(world), mat)
            });

            //使用与预加载相同的槽位选择，默认装备和领到的装备只绘制一件。
            let mut equips = Vec::new();
            for (qb, mode, bone) in crate::citizen_models::equipment_parts(
                world, citizen, rig_kind, pose.anim_state, carry.is_some(),
            ) {
                if models.equipment_mesh(qb, mode).is_some() {
                    let transform = if bone == "pavise" {
                        Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                            * Mat4::from_translation(Vec3::Z * 0.65) * Mat4::from_scale(Vec3::splat(0.12))
                    } else { attachment(bone) };
                    equips.push((qb, mode, transform));
                }
            }
            //配方定义的工具和静态职业工具不能同时出现在同一只手中。
            let mut use_held_tool = work.is_none() && reaction.is_none();
            if let Some((action, age)) = work {
                let mut main_hand = false;
                for (qb, bone) in crate::citizen_models::work_parts(world, citizen, action, age) {
                    main_hand |= bone == "mainHand";
                    if models.equipment_mesh(qb, 0).is_some() {
                        equips.push((qb, 0, attachment(bone)));
                    }
                }
                use_held_tool = !main_hand && action.attachments.iter().any(|a|
                    matches!(a.tool, sh_assets::vanilla::recipes::work::Tool::MainHand));
            }
            let tool = citizen.held_tool.filter(|t| use_held_tool && citizen.kit_tool(world, *t).is_none())
                .filter(|t| !matches!(t, HeldTool::Blade | HeldTool::Bow | HeldTool::Mace))
                .map(|tool| (tool, attachment("mainHand")));
            //凿刻和研磨都有独立的副手工具，跟随副手骨骼运动。
            let offhand = match citizen.held_tool.filter(|_| work.is_none() && reaction.is_none()) {
                Some(HeldTool::MasonHammer) => Some(HeldTool::Chisel),
                Some(HeldTool::Pestle) => Some(HeldTool::Mortar),
                _ => None,
            }.map(|item| (item, attachment("offHand")));
            PreparedCitizen {
                root: entity_mat,
                reused,
                in_main,
                tpl_idx,
                highlight,
                pat: reaction.filter(|(id, _, _)| *id == world.viewer as usize).map(|(_, _, r)| r),
                carry,
                tools: [tool, offhand],
                equips,
            }
        };
        let visible = &self.moving.citizens;
        let matrices = &mut self.scene.matrices;
        if matrices.len() < visible.len() { matrices.resize_with(visible.len(), Default::default); }
        let prepared: Vec<PreparedCitizen<'_>> = if visible.len() >= 128 {
            visible.par_iter().zip(matrices.par_iter_mut()).map(prep_one).collect()
        } else {
            visible.iter().zip(matrices.iter_mut()).map(prep_one).collect()
        };

        let mut visible_citizens = 0usize;
        let mut reused = 0;
        for (prep, body) in prepared.into_iter().zip(matrices.iter()) {
            reused += usize::from(prep.reused);
            if prep.in_main {
                visible_citizens += 1;
            }
            let tpl = &models.citizen_templates[prep.tpl_idx];
            if let Some(r) = prep.pat
                && let Some(hand) = reaction::pat(r, camera, models, tpl, prep.root, &body.parts)
            {
                push_bucket(&mut self.instance_staging, &hand, &self.highlight_box, &mut main_draws, &mut shadow_draws);
            }
            for (part, &local) in tpl.parts.iter().zip(&body.parts) {
                let mat = prep.root * local;
                if let Some(color) = prep.highlight {
                    highlighted.push(&models.body.meshes[part.mesh], mat, color);
                }
                push_body(part.mesh, InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
            for (qb, mode, emat) in prep.equips {
                if let Some(color) = prep.highlight && let Some(mesh) = models.equipment_mesh(qb, mode) {
                    highlighted.push(mesh, emat, color);
                }
                equip_buckets.entry((qb, mode)).or_default().push(InstanceRaw {
                    model: emat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
            if let Some((res_id, serving, carry_mat)) = prep.carry {
                let instance = InstanceRaw { model: carry_mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] };
                if let Some(qb) = serving {
                    if let Some(color) = prep.highlight && let Some(mesh) = models.entity_mesh(qb) {
                        highlighted.push(mesh, carry_mat, color);
                    }
                    creature_buckets.entry(qb).or_default().push(instance);
                } else {
                    if let Some(color) = prep.highlight {
                        highlighted.push(models.resource_mesh(res_id), carry_mat, color);
                    }
                    push_res_instance(res_id, instance);
                }
            }
            for (tool, hand_mat) in prep.tools.into_iter().flatten() {
                if let Some(color) = prep.highlight {
                    highlighted.push(models.tool_mesh(tool), hand_mat, color);
                }
                let idx = (tool as usize).min(HeldTool::COUNT - 1);
                tool_buckets[idx].push(InstanceRaw {
                    model: hand_mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }

        sh_assets::profile::count("client.renderer.domiciliary_bone_reuse", reused);
        //旅客和分层着装的商人共用人形模板，按各自实体编号描边。
        let travelers = self.moving.travelers.iter().map(|&(i, pose, tpl)|
            (SelectedTarget::Traveler(world.travelers[i].id), pose, tpl));
        let merchants = self.moving.merchants.iter().map(|&(id, pose, tpl)| (SelectedTarget::Visitor(id), pose, tpl));
        for (target, pose, tpl_idx) in travelers.chain(merchants) {
            let tpl = &models.citizen_templates[tpl_idx];
            let entity_mat = Mat4::from_translation(pose.pos)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(tpl.render_scale));
            let hl = selection.color(target);
            let local = models.citizen_bones(tpl.rig_kind, &pose, None, None);
            for part in &tpl.parts {
                let mat = entity_mat * local(&part.bone_name);
                if let Some(color) = hl {
                    highlighted.push(&models.body.meshes[part.mesh], mat, color);
                }
                push_body(part.mesh, InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 0.98, 0.92, 0.0],
                });
            }
        }

        //每城只显示一只伙伴，骑乘和盘旋共用骨架与描边。
        if let Some(rig) = &models.mounts[world.mount_slot() as usize] {
            let time = egui_ctx.input(|i| i.time as f32);
            let scale = world.mount_spec().unwrap().scale;
            for player in &world.players {
                let id = player.player_id as usize;
                let Some(mut m) = motion.companion(world, player) else { continue };
                if !self.mining_cut.entity_visible(m.pos.floor().as_ivec3())
                    || !main_frustum.intersects_sphere(m.pos, 14.0) { continue; }
                if m.ridden && player.player_id != world.viewer
                    && let Some((_, ghost)) = motion.ghosts(world).find(|(p, _)| p.player_id == player.player_id) {
                    m.pos = ghost.pos - m.rotation() * Vec3::Y * 2.2;
                }
                let feet = world.walkers.get(&player.player_id).map(|w| Vec3::from_array(w.feet));
                let outline = selection.color(SelectedTarget::Mount(player.player_id));
                let local_rider = m.ridden && player.player_id == world.viewer;
                let first_person = local_rider && camera.distance < 3.0;
                rig.sample(m, scale, time + id as f32, feet, first_person, |mesh, transform| {
                    if let Some(color) = outline { highlighted.push(mesh, transform, color); }
                    let instance = InstanceRaw { model: transform.to_cols_array_2d(), tint: [1.0,1.0,1.0,0.0] };
                    push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
                });
                //跟拍时用居民的坐姿替换第一人称手套，骑手跟随鞍座倾侧，俯冲时压低身体。
                if local_rider && !first_person {
                    let tpl = &models.citizen_templates[id % sh_sim::APPEARANCE_PRESETS.len()];
                    let mut rider = crate::motion::Pose::moving(m.pos.to_array(), m.yaw, time, false);
                    rider.anim_state = sh_sim::AnimState::SitChair;
                    let bones = models.citizen_bones(tpl.rig_kind, &rider, None, None);
                    let seat = Vec3::from_array(world.mount_spec().unwrap().seat) - Vec3::Y * 4.3;
                    let root = Mat4::from_rotation_translation(m.rotation(), m.center())
                        * Mat4::from_translation(seat) * Mat4::from_rotation_x(-0.12 - m.tuck * 0.30)
                        * Mat4::from_rotation_y(std::f32::consts::PI) * Mat4::from_scale(Vec3::splat(tpl.render_scale));
                    for part in &tpl.parts {
                        push_body(part.mesh, InstanceRaw {
                            model: (root * bones(&part.bone_name)).to_cols_array_2d(),
                            tint: [1.0, 0.98, 0.92, 0.0],
                        });
                    }
                }
            }
        }

        //漫步幽灵复用居民骨架和半透明通道，按玩家旗色染色，不写深度或投影。
        for (player, pose) in motion.ghosts(world) {
            if !self.mining_cut.entity_visible(pose.pos.floor().as_ivec3())
                || !main_frustum.intersects_sphere(pose.pos + Vec3::Y, 1.8) { continue; }
            let tpl = &models.citizen_templates[player.player_id as usize % sh_sim::APPEARANCE_PRESETS.len()];
            let transform = Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(tpl.render_scale));
            let local = models.citizen_bones(tpl.rig_kind, pose, None, None);
            let [r, g, b] = player.color_rgb.map(|v| v as f32 / 255.0);
            for part in &tpl.parts {
                planned.push(&models.body.meshes[part.mesh], transform * local(&part.bone_name), [r, g, b, -0.46]);
            }
        }

        for ((qb, mode), instances) in &equip_buckets {
            if let Some(mesh) = models.equipment_mesh(qb, *mode) {
                push_bucket(&mut self.instance_staging, instances, mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        sh_assets::profile::count("client.renderer.draw_batch_residential_widgets", active_bodies.len());
        for &id in active_bodies.iter() {
            push_bucket(&mut self.instance_staging, &buckets[id], &models.body.meshes[id], &mut main_draws, &mut shadow_draws);
        }
        drop(citizens_time);

        //敌对生物的骨骼、服装和主手武器。
        let hostile_time = sh_assets::profile::system("client.renderer.enemy_bones_equipment");
        let mut rigged_buckets: HashMap<&str, Vec<Vec<InstanceRaw>>> = HashMap::new();
        let mut hostile_weapon_buckets: HashMap<&str, Vec<InstanceRaw>> = HashMap::new();
        let mut visible_hostiles = 0usize;

        for &(slot, pose) in &self.moving.hostiles {
            let m = slot.get(&world.hostiles, &world.flight_removals.hostiles);
            let p = pose.pos;
            if main_frustum.intersects_sphere(p + Vec3::Y * 1.5, 2.5) {
                visible_hostiles += 1;
            }
            let scale = world.hostile_scale(m);
            if let Some(trap) = world.restraint_model(m.id) && models.equipment_mesh(trap, 0).is_some() {
                let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat((scale * 2.0).clamp(0.1, 1.0)));
                hostile_weapon_buckets.entry(trap).or_default().push(InstanceRaw {
                    model: mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
            let tint = if m.kind == sh_sim::MonsterKind::TitanGary {
                [0.92, 0.72, 1.0, 0.0]
            } else if m.kind.is_boss() {
                [1.0, 0.84, 0.84, 0.0]
            } else {
                [1.0, 0.94, 0.94, 0.0]
            };
            let entity_mat = Mat4::from_translation(p)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            let qb = world.hostile_model(m);
            let hl = selection.color(SelectedTarget::Hostile(m.id));
            if let Some(rc) = models.rigged_creature(qb) {
                let parts_b = rigged_buckets
                    .entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                let special = (m.kind == sh_sim::MonsterKind::TitanGary)
                    .then(|| self.titan.frame(scene_time)).flatten();
                if special.is_some_and(|(_, _, _, death)| death) { continue; }
                let job = world.goblin_motion(m);
                let (clip, time, looping) = special.map(|(clip, _, time, _)| (clip, time, false))
                    .unwrap_or_else(|| rc.hostile_clip(m, &pose, job));
                let sample = |bone: &str| rc.sample_clip(entity_mat, bone, clip, time, looping);
                for pi in rc.hostile_parts(m.id) {
                    let part = &rc.parts[pi];
                    let mat = sample(&part.bone_name);
                    if let Some(color) = hl {
                        highlighted.push(&part.mesh, mat, color);
                    }
                    parts_b[pi].push(InstanceRaw {
                        model: mat.to_cols_array_2d(),
                        tint,
                    });
                }
                //远征军着装与本体共用动作时刻和骨骼，移动、待机和攻击同步切换。
                if let Some(outfit) = world.expedition_outfit(m)
                    && let Some(garment) = models.rigged_creature(outfit) {
                    let clothes = rigged_buckets.entry(outfit)
                        .or_insert_with(|| (0..garment.parts.len()).map(|_| Vec::new()).collect());
                    for (part, bucket) in garment.parts.iter().zip(clothes) {
                        let mat = sample(&part.bone_name);
                        if let Some(color) = hl { highlighted.push(&part.mesh, mat, color); }
                        bucket.push(InstanceRaw { model: mat.to_cols_array_2d(), tint });
                    }
                }
                //搬运与破坏共用角色动作的采样时刻，手持工具跟随对应骨骼。
                if let Some((clip, time, looping, working)) = job {
                    let bone = if working { "mainHand" } else { "carry" };
                    let matrix = rc.sample_clip(entity_mat, bone, clip, time, looping);
                    let instance = InstanceRaw { model: matrix.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] };
                    if working {
                        tool_buckets[HeldTool::Hammer as usize].push(instance);
                    } else if let Some(item) = m.carried_loot {
                        push_res_instance(item.resource_id(), instance);
                    }
                    continue;
                }
                for (wqb, bone) in world.hostile_gear(m) {
                    if models.equipment_mesh(wqb, 0).is_some() {
                        let wmat = sample(bone);
                        if let Some(color) = hl
                            && let Some(wmesh) = models.equipment_mesh(wqb, 0)
                        {
                            highlighted.push(wmesh, wmat, color);
                        }
                        hostile_weapon_buckets.entry(wqb).or_default().push(InstanceRaw {
                            model: wmat.to_cols_array_2d(),
                            tint: [1.0, 1.0, 1.0, 0.0],
                        });
                    }
                }
            } else {
                if let Some(color) = hl && let Some(mesh) = models.entity_mesh(qb) {
                    highlighted.push(mesh, entity_mat, color);
                }
                creature_buckets.entry(qb).or_default().push(InstanceRaw {
                    model: entity_mat.to_cols_array_2d(),
                    tint,
                });
            }
        }
        drop(hostile_time);
        active_resources.sort_unstable_by_key(|rid| rid.0);
        for rid in active_resources.iter() {
            push_bucket(
                &mut self.instance_staging,
                &res_buckets[rid.0 as usize],
                models.resource_mesh(*rid),
                &mut main_draws,
                &mut shadow_draws,
            );
        }
        for idx in 0..models.tool_meshes.len() {
            push_bucket(&mut self.instance_staging, &tool_buckets[idx], &models.tool_meshes[idx], &mut main_draws, &mut shadow_draws);
        }

        //触手从生成到死亡共用同一条时间线，不再依赖敌军列表内的攻击冷却。
        for t in &world.campaigns.titan.tentacles {
            if !self.mining_cut.entity_visible(t.pos.floor().as_ivec3()) { continue; }
            let Some(frame) = models.tentacle_frame(t, &assets.vanilla.tentacles, scene_time) else { continue };
            let qb = t.kind().qb_path();
            let reach = frame.bone("ATTOVERCOG").w_axis.truncate().distance(t.pos);
            let main = main_frustum.intersects_sphere(t.pos, reach);
            if !main && !shadow_frustum.as_ref().is_some_and(|f| f.intersects_sphere(t.pos, reach)) { continue; }
            let hl = if t.dying_at.is_none() {
                if main { visible_hostiles += 1; }
                selection.color(SelectedTarget::Hostile(t.unit))
            } else { None };
            let buckets = rigged_buckets.entry(qb)
                .or_insert_with(|| (0..frame.rig.parts.len()).map(|_| Vec::new()).collect());
            for (part, bucket) in frame.rig.parts.iter().zip(buckets) {
                let mat = frame.bone(&part.bone_name);
                if let Some(color) = hl { highlighted.push(&part.mesh, mat, color); }
                bucket.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [1.0, 0.94, 0.94, 0.0] });
            }
        }
        if let Some((clip, transform, time, true)) = self.titan.frame(scene_time)
            && let Some(rc) = models.rigged_creature(titan_qb) {
            let buckets = rigged_buckets.entry(titan_qb)
                .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
            for (part, bucket) in rc.parts.iter().zip(buckets) {
                let mat = rc.sample_clip(transform, &part.bone_name, clip, time, false);
                bucket.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [0.92, 0.72, 1.0, 0.0] });
            }
        }
        for (wqb, instances) in &hostile_weapon_buckets {
            if let Some(mesh) = models.equipment_mesh(wqb, 0) {
                push_bucket(&mut self.instance_staging, instances, mesh, &mut main_draws, &mut shadow_draws);
            }
        }
        //笼中与脱逃的狼使用哥布林战狼骨骼，不进入敌对单位选择列表。
        let wolf = sh_sim::MonsterKind::GoblinWolf;
        if let Some(data) = &world.resources.vanilla
            && let Some(rc) = models.rigged_creature(wolf.qb_path()) {
            let spec = &data.tribute.aftermath.outpost;
            for (pos, yaw, asleep) in world.scout_wolves() {
                let p = Vec3::from_array(pos);
                if !world.terrain_visible(p) || !self.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
                if !main_frustum.intersects_sphere(p + Vec3::Y, 3.0)
                    && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p + Vec3::Y, 3.0)) { continue; }
                let height = if asleep { spec.wolf_offset[1] as f32 } else { 0.0 };
                let transform = Mat4::from_translation(p + Vec3::Y * height)
                    * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(wolf.render_scale()));
                let buckets = rigged_buckets.entry(wolf.qb_path())
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                for (part, bucket) in rc.parts.iter().zip(buckets) {
                    let mat = if asleep {
                        rc.sample_clip(transform, &part.bone_name, &spec.sleep, scene_time + yaw, true)
                    } else {
                        rc.sample_bone_matrix(transform, &part.bone_name, scene_time, true, false, false)
                    };
                    bucket.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] });
                }
            }
        }
        //选中队伍或个人时，标出仍在进攻的构件。整营命令覆盖所有可拆建筑。
        let siege_order = match selection.selected {
            Some(SelectedTarget::Party(index)) => world.town(world.viewer).parties.get(index as usize).map(|p| p.order),
            Some(SelectedTarget::Citizen(id)) => world.citizens.iter().find(|c| c.id == id && c.owner == world.viewer)
                .map(|c| world.current_order(c).0),
            _ => None,
        };
        //主墓室毁坏后，墓碑和围栏仍按各自所在的格子判断可见性。
        for camp in world.camp_scenery() {
            for (index, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 { continue; }
                let pos = camp.prop_world_pos(&world.terrain, index);
                if !world.terrain_explored(pos) || !self.mining_cut.entity_visible(pos.floor().as_ivec3()) { continue; }
                let center = pos + Vec3::Y * 2.0;
                if !main_frustum.intersects_sphere(center, 14.0)
                    && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(center, 14.0)) { continue; }
                let dmg_ratio = (prop.hp / prop.max_hp.max(1.0)).clamp(0.0, 1.0);
                let tint = if dmg_ratio < 0.99 {
                    [1.0, 0.65 + 0.31 * dmg_ratio, 0.60 + 0.34 * dmg_ratio, 0.0]
                } else {
                    [1.0, 0.96, 0.94, 0.0]
                };
                let mat = Mat4::from_translation(pos)
                    * Mat4::from_rotation_y(prop.yaw)
                    * Mat4::from_scale(Vec3::splat(prop.scale));
                let locked = matches!(siege_order, Some(sh_sim::PartyOrder::Siege { camp: id, part, .. })
                    if id == camp.id && part.is_none_or(|p| p == index) && camp.attackable_piece(&assets.vanilla, index));
                let color = selection.color(SelectedTarget::EnemyCampPiece(camp.id, index))
                    .or_else(|| locked.then_some([1.0, 0.32, 0.12, 1.0]));
                if let Some(color) = color && let Some(mesh) = models.entity_mesh(&prop.qb_path) {
                    highlighted.push(mesh, mat, color);
                }
                creature_buckets.entry(prop.qb_path.as_str()).or_default().push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint,
                });
            }
        }
        //模型和挂点共用插值姿态，纯效果实体不绘制同名的占位模型。
        for proj in motion.flights.iter().filter(|p| p.ended_ago.is_none()) {
            let Some(mesh) = models.flights[&proj.kind].mesh.as_deref() else { continue; };
            let (p, rotation) = (proj.pos, proj.rotation);
            if !self.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
            creature_buckets.entry(mesh).or_default().push(InstanceRaw {
                model: Mat4::from_rotation_translation(rotation, p).to_cols_array_2d(),
                tint: [1.0, 1.0, 1.0, 0.0],
            });
        }
        //触发后的猎夹保留实际猎物，空夹仅切换模型。
        for tz in &world.trapping_zones {
            let tz_hl = selection.color(SelectedTarget::TrappingZone(tz.id));
            for tr in &tz.traps {
                if !self.mining_cut.entity_visible(tr.cell) { continue; }
                let p = Vec3::new(tr.cell.x as f32 + 0.5, tr.cell.y as f32, tr.cell.z as f32 + 0.5);
                if !main_frustum.intersects_sphere(p, 1.8)
                    && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p, 1.8))
                {
                    continue;
                }
                let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(0.10));
                let model = world.trapping_model(tr.armed);
                if let Some(color) = tz_hl && let Some(mesh) = models.entity_mesh(model) {
                    highlighted.push(mesh, mat, color);
                }
                let tint = [1.0, 1.0, 1.0, 0.0];
                creature_buckets.entry(model).or_default().push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint,
                });
                let Some(animal) = tr.caught else { continue };
                let qb = animal.kind.wild_model(world);
                let (yaw, time) = animal.struggle_pose(world, scene_time);
                let scale = animal.kind.render_scale(&world.resources, 0.0);
                let base = Mat4::from_translation(p) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(scale));
                if let Some(rc) = models.rigged_creature(qb) {
                    let batches = rigged_buckets.entry(qb)
                        .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                    let action = rc.pet_actions.get("idle_look_around");
                    for (part, batch) in rc.parts.iter().zip(batches) {
                        let mat = if let Some((clip, looping)) = action {
                            rc.sample_clip(base, &part.bone_name, clip, time, *looping)
                        } else {
                            rc.sample_part_matrix(base, &part.bone_name, time, false, false)
                        };
                        if let Some(color) = tz_hl { highlighted.push(&part.mesh, mat, color); }
                        batch.push(InstanceRaw { model: mat.to_cols_array_2d(), tint });
                    }
                } else {
                    creature_buckets.entry(qb).or_default().push(InstanceRaw { model: base.to_cols_array_2d(), tint });
                }
            }
        }
        //投喂后使用散落饲料的地面模型，吃完最后一份时随牧场状态消失。
        for (zone, feed) in world.pasture_zones.iter().flat_map(|zone| zone.feed_piles.iter().map(move |f| (zone, f))) {
            if !self.mining_cut.entity_visible(feed.cell) { continue; }
            let p = feed.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            if !main_frustum.intersects_sphere(p, 1.8)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p, 1.8)) {
                continue;
            }
            let Some(def) = zone.definition(&world.resources) else { continue };
            let qb = def.feed_model.as_str();
            let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(0.10));
            if let Some(color) = selection.color(SelectedTarget::PastureZone(zone.id))
                && let Some(mesh) = models.entity_mesh(qb) {
                highlighted.push(mesh, mat, color);
            }
            creature_buckets.entry(qb).or_default().push(InstanceRaw {
                model: mat.to_cols_array_2d(),
                tint: [1.0, 1.0, 1.0, 0.0],
            });
        }
        //来客使用各自骨架，铜龙蛋走静态模型批次。
        let extensions = world.furniture.iter().filter(|f| f.built && f.extensions != [0; 6])
            .flat_map(|f| world.extension_poses(f).map(|p| (None, p)));
        for (id, visitor) in world.visitor_poses().chain(extensions) {
            if visitor.outfit.is_some() { continue; }
            let (qb, scale) = (visitor.qb, visitor.scale);
            let pose = id.map(|id| motion.sample(id, crate::motion::Pose::guest(&visitor)));
            let pos = pose.map_or_else(|| Vec3::from_array(visitor.position), |p| p.pos);
            if !self.mining_cut.entity_visible(pos.floor().as_ivec3())
                || !main_frustum.intersects_sphere(pos + Vec3::Y, 3.0)
            {
                continue;
            }
            let look = world.camp_center - pos;
            let yaw = pose.map(|p| p.yaw).or(visitor.yaw).unwrap_or_else(|| look.x.atan2(look.z));
            let highlight = id.and_then(|id| selection.color(SelectedTarget::Visitor(id)));
            let time = pose.map_or(scene_time + pos.x, |p| p.anim_time);
            let model = Mat4::from_translation(pos)
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            let tint = [1.0, 1.0, 1.0, 0.0];
            if let Some(rc) = models.rigged_creature(qb) {
                let batches = rigged_buckets.entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                let rest = visitor.action.map(|state| models.anim_for_state(crate::model_cache::CitizenRigKind::HumanMale, state));
                for (part, instances) in rc.parts.iter().zip(batches) {
                    let mat = if let Some(action) = visitor.celebration {
                        rc.sample_clip(model, &part.bone_name, &action.animation, time * action.speed, !visitor.gesturing)
                    } else if let Some((clip, looping, _)) = rest {
                        rc.sample_clip(model, &part.bone_name, clip, time, looping)
                    } else {
                        rc.sample_part_matrix(model, &part.bone_name, time, visitor.moving, visitor.gesturing)
                    };
                    if let Some(color) = highlight { highlighted.push(&part.mesh, mat, color); }
                    instances.push(InstanceRaw { model: mat.to_cols_array_2d(), tint });
                }
            } else {
                creature_buckets.entry(qb).or_default().push(InstanceRaw { model: model.to_cols_array_2d(), tint });
            }
        }
        for &(slot, pose) in &self.moving.wildlife {
            let w = slot.get(&world.wild_critters, &world.flight_removals.wildlife);
            let p = pose.pos;
            let visitor = if w.kind == sh_sim::CritterKind::Jacko {
                world.visits().find(|v| v.guarding_cat() == Some(w.id))
            } else { None };
            let guardian = visitor.is_some();
            let scratch = visitor.and_then(|v| v.cat_attack(world.sim_time));
            let entity_mat = Mat4::from_translation(p)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(match w.kind {
                    sh_sim::CritterKind::Jacko if guardian => world.guardian_form().scale.expect_text("client.renderer.guardian_form_needs_size_entity"),
                    sh_sim::CritterKind::ShopPet(id, _) => world.resources.get(id).scale,
                    kind => w.summon_spec(&world.resources).and_then(|s| s.scale)
                        .unwrap_or_else(|| kind.render_scale(&world.resources, w.growth_left)),
                }));
            let qb = w.qb_path(world);
            let hl = selection.color(SelectedTarget::WildCritter(w.id));
            if let Some(rc) = models.rigged_creature(qb) {
                let parts_b = rigged_buckets
                    .entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                //居民开始观察后动物继续表演，非循环动作到达末帧就恢复普通待机。
                let gasping = matches!(w.kind, sh_sim::CritterKind::Aquatic { dry, .. } if dry > 0);
                let action = if guardian {
                    scratch.and_then(|state| rc.melee.get(&state)).map(|clip| (clip, false))
                } else {
                    w.lure_animation().or_else(|| w.pet.and_then(|pet| pet.animation()))
                        .and_then(|name| rc.pet_actions.get(name))
                        .filter(|(clip, looping)| *looping || pose.anim_time < clip.duration_sec())
                        .map(|(clip, looping)| (clip, *looping))
                };
                for (pi, part) in rc.parts.iter().enumerate() {
                    let mat = if let Some((clip, looping)) = action {
                        rc.sample_clip(entity_mat, &part.bone_name, clip, pose.anim_time, looping)
                    } else {
                        rc.sample_part_matrix(entity_mat, &part.bone_name, pose.anim_time, w.moving, gasping)
                    };
                    if let Some(color) = hl {
                        highlighted.push(&part.mesh, mat, color);
                    }
                    parts_b[pi].push(InstanceRaw {
                        model: mat.to_cols_array_2d(),
                        tint: [1.0, 1.0, 1.0, 0.0],
                    });
                }
            } else {
                if let Some(color) = hl && let Some(mesh) = models.entity_mesh(qb) {
                    highlighted.push(mesh, entity_mat, color);
                }
                creature_buckets.entry(qb).or_default().push(InstanceRaw {
                    model: entity_mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        for &(index, pose) in &self.moving.livestock {
            let l = &world.livestock[index];
            let stage = l.stage(&world.resources);
            let entity_mat = Mat4::from_translation(pose.pos)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(stage.scale));
            let qb = stage.model(l.id, l.renewal_left > 0.0, world.biome);
            let hl = selection.color(SelectedTarget::Livestock(l.id));
            if let Some(rc) = models.rigged_creature(qb) {
                let parts_b = rigged_buckets
                    .entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                let action = l.animation().and_then(|name| rc.pet_actions.get(name))
                    .filter(|(clip, looping)| l.eating() || *looping || pose.anim_time < clip.duration_sec());
                for (pi, part) in rc.parts.iter().enumerate() {
                    let mat = if let Some((clip, looping)) = action {
                        rc.sample_clip(entity_mat, &part.bone_name, clip, pose.anim_time, l.eating() || *looping)
                    } else {
                        rc.sample_part_matrix(entity_mat, &part.bone_name, pose.anim_time, l.moving, false)
                    };
                    if let Some(color) = hl {
                        highlighted.push(&part.mesh, mat, color);
                    }
                    parts_b[pi].push(InstanceRaw {
                        model: mat.to_cols_array_2d(),
                        tint: [1.0, 1.0, 1.0, 0.0],
                    });
                }
            } else {
                if let Some(color) = hl && let Some(mesh) = models.entity_mesh(qb) {
                    highlighted.push(mesh, entity_mat, color);
                }
                creature_buckets.entry(qb).or_default().push(InstanceRaw {
                    model: entity_mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        for (qb_path, parts_b) in rigged_buckets {
            if let Some(rc) = models.rigged_creature(qb_path) {
                for (pi, instances) in parts_b.into_iter().enumerate() {
                    push_bucket(
                        &mut self.instance_staging,
                        &instances,
                        &rc.parts[pi].mesh,
                        &mut main_draws,
                        &mut shadow_draws,
                    );
                }
            }
        }
        for (qb_path, bucket) in creature_buckets {
            if let Some(mesh) = models.entity_mesh(qb_path) {
                push_bucket(&mut self.instance_staging, &bucket, mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        //云层和透明粒子共用场景实例缓冲，保留各材质的网格及混合方式。
        particles.collect_instances(&self.mining_cut, &self.scene.visible_lamps);
        if !water_draws.is_empty() {
            let residents = self.moving.citizens.iter()
                .filter(|v| v.main && v.grabbed.is_none()
                    && !matches!(v.pose.anim_state, sh_sim::AnimState::Carried | sh_sim::AnimState::CarriedPanic))
                .map(|v| (world.citizens[v.index].id, v.pose.pos));
            let visitors = self.moving.travelers.iter()
                .filter(|(_, pose, _)| view_frustum.intersects_sphere(pose.pos, 1.5))
                .map(|&(index, pose, _)| (world.travelers[index].id, pose.pos));
            particles.collect_water(
                world, camera, &view_frustum, &self.mining_cut, scene_time, lighting.night_factor,
                residents.chain(visitors),
            );
        }
        let isles = assets.resources.biomes[world.biome.slot as usize].archipelago.as_ref();
        if (isles.is_some() || world.mount_spec().is_some()) && self.mining_cut.unrestricted() {
            sea::collect(world,&view_frustum,egui_ctx.input(|i| i.time as f32),particles.geometry.shaded());
        }
        self.sky_clouds.collect_instances(
            scene_time,
            camera.target,
            isles.map_or(world.terrain.size_y(), |a| a.sea+65),
            weather,
            &lighting,
            particles.geometry.shaded(),
        );
        {
            let _timing = sh_assets::profile::system("client.renderer.merge_particle_examples");
            particles.geometry.stage(&mut self.instance_staging);
        }

        let mark_draws = self.mark_renderer.update(&self.device, &self.queue, map_marks);
        let ov_start = self.instance_staging.len() as u32;
        //施工中的建筑和待安装的配件共用半透明蓝图。
        for site in world.unfinished_buildings() {
            if self.edited_site == Some(site.id) && site.phase == ConstructionPhase::Designing { continue; }
            if !main_frustum.intersects_aabb(site.origin.as_vec3() - Vec3::ONE, (site.origin + site.size).as_vec3() + Vec3::ONE) { continue; }
            let target = SelectedTarget::Building(site.id);
            let tint = if site.phase == ConstructionPhase::Designing { [0.58, 0.88, 1.0, 0.55] }
                else if selection.selected == Some(target) { [0.48, 0.82, 1.0, 0.38] } else { [0.52, 0.85, 1.0, 0.25] };
            for mesh in self.scene.buildings.planned(site.id) {
                planned.push(mesh, Mat4::IDENTITY, tint);
                if let Some(color) = selection.color(target) { highlighted.push(mesh, Mat4::IDENTITY, color); }
            }
            for fx in site.fixtures.iter().filter(|f| !f.placed && self.mining_cut.entity_visible(f.cell)) {
                let entry = assets.catalog.get(&fx.uri);
                if !self.building_cut.planned_fixture_visible(site.id, fx.cell, entry) { continue; }
                if let Some(mesh) = models.entity_mesh(&fx.uri) {
                    let pos = fx.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                    let mat = planned_transform(&fx.uri, pos, fx.yaw);
                    let fixture_tint = if fx.delivered_to_site() { [0.54, 0.96, 0.67, 0.46] } else { tint };
                    planned.push(mesh, mat, fixture_tint);
                    if let Some(color) = selection.color(target) { highlighted.push(mesh, mat, color); }
                }
            }
        }
        for ov in overlays {
            self.instance_staging.push(InstanceRaw {
                model: ov.transform.to_cols_array_2d(),
                tint: ov.color,
            });
        }
        for camp in world.known_enemy_camps() {
            let cp = Vec3::from_array(camp.center);
            let pulse = 0.24 + (scene_time * 3.5).sin().abs() * 0.22;
            if camp.kind == sh_sim::CampKind::TitanRift { continue; }
            let (col, h) = if camp.peaceful_truce {
                ([0.92, 0.78, 0.24, pulse], 10.0)
            } else {
                ([0.92, 0.22, 0.18, pulse], 14.0)
            };
            self.instance_staging.push(InstanceRaw {
                model: (Mat4::from_translation(cp) * Mat4::from_scale(Vec3::new(0.36, h, 0.36))).to_cols_array_2d(),
                tint: col,
            });
        }
        for (_, player, party, fp) in crate::ui::ownership::flags(world) {
            if self.mining_cut.entity_visible(fp.floor().as_ivec3()) {
                let c = if world.players.len() > 1 { player.color_rgb } else { party.color_rgb };
                let col = [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 0.85];
                self.instance_staging.push(InstanceRaw {
                    model: (Mat4::from_translation(fp) * Mat4::from_scale(Vec3::new(0.28, 3.6, 0.28))).to_cols_array_2d(),
                    tint: col,
                });
            }
        }
        for ping in &world.signal_pings {
            let p = Vec3::from_array(ping.pos);
            let c = ping.color_rgb;
            let pulse = 0.45 + (scene_time * 6.0).sin().abs() * 0.45;
            self.instance_staging.push(InstanceRaw {
                model: (Mat4::from_translation(p) * Mat4::from_scale(Vec3::new(0.45, 14.0, 0.45))).to_cols_array_2d(),
                tint: [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, pulse],
            });
        }
        let ov_end = self.instance_staging.len() as u32;
        if ov_end > ov_start {
            overlay_draws.push(InstancedDraw::new(&self.highlight_box, ov_start..ov_end));
        }
        if draft.is_some() && let Some(ref mesh) = self.draft_preview_mesh {
            blueprint = Some((mesh, Mat4::IDENTITY, [0.55, 0.90, 1.0, 0.42]));
        }
        //仅给当前蓝图的体素表面描线，家具、标记和其他工地沿用原来的着色。
        if let Some((mesh, model, tint)) = blueprint {
            let index = self.instance_staging.len() as u32;
            if map_marks.voxel_grid { frame_u.grid_instance = index; }
            self.instance_staging.push(InstanceRaw { model: model.to_cols_array_2d(), tint });
            overlay_draws.push(InstancedDraw::new(mesh, index..index + 1));
        }
        self.queue.write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame_u));

        overlay_draws.extend(planned.append(&mut self.instance_staging));
        let selection_clip = highlighted.scissor(view_proj, self.depth.width(), self.depth.height());
        let selection_draws = if selection_clip.is_some() {
            highlighted.append(&mut self.instance_staging)
        } else { Vec::new() };
        let upload_time = sh_assets::profile::system("client.renderer.upload_scene_examples");
        if self.instance_staging.len() > self.instance_capacity {
            self.instance_capacity = self.instance_staging.len().next_power_of_two();
            self.instance_buffer = create_instance_buffer(&self.device, self.instance_capacity);
        }
        self.queue.write_buffer(
            &self.instance_buffer,
            0,
            bytemuck::cast_slice(&self.instance_staging),
        );
        drop(upload_time);

        let shadow_dc = if need_shadow { shadow_draws.len() } else { 0 };
        let reflection_source = reflect && !water_draws.is_empty();
        self.stats = RenderStats {
            visible_chunks,
            total_chunks: world.terrain.chunks().len(),
            visible_citizens,
            visible_hostiles,
            draw_calls: main_draws.len() + water_draws.len() + shadow_dc + overlay_draws.len()
                + mark_draws + selection_draws.len() + usize::from(!selection_draws.is_empty()) + 1
                + usize::from(reflection_source) + 2 * usize::from(volume),
            phase_ms: self.stats.phase_ms,
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vulkan_frame_encoder"),
            });

        //太阳光束与地面阴影共用一次深度绘制。
        if need_shadow {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("shadow_pass"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.shadow_pipeline);
            pass.set_bind_group(0, &self.shadow_frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for draw in &shadow_draws {
                if draw.mesh.index_count == 0 { continue; }
                pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            }
        }

        //先画天空和不透明体素，保留河床深度和岸上的景物。
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("main_scene_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.post.color(),
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color {
                            r: sky_rgb[0] as f64,
                            g: sky_rgb[1] as f64,
                            b: sky_rgb[2] as f64,
                            a: 1.0,
                        }),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });

            // 2a. 全屏大气天空穹顶（太阳/月亮/星空/地平线霞光）
            pass.set_pipeline(&self.sky_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.draw(0..3, 0..1);

            // 2b. 主体素不透明场景
            pass.set_pipeline(&self.main_pipeline);
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            for draw in &main_draws {
                if draw.mesh.index_count == 0 { continue; }
                pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
            }

        }
        if frame_u.camera_pos[3] >= 0.0 {
            self.stats.draw_calls += self.optics.draw_mirror(&mut encoder, &self.frame_bind_group, &self.instance_buffer,
                &main_draws, view_proj, frame_u.camera_pos[3]);
        }
        self.optics.prepare(&mut encoder, &self.frame_bind_group, volume, reflection_source);
        {
            //水面、透明预览和地图标记都不写深度，水面可同时采样只读深度附件。
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water_and_effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.post.color(), resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: None,
                    stencil_ops: None,
                }),
                timestamp_writes: None, occlusion_query_set: None,
            });
            if volume { self.optics.resolve(&mut pass, &self.frame_bind_group); }
            if !water_draws.is_empty() {
                pass.set_pipeline(&self.optics.water);
                pass.set_bind_group(1, self.optics.riverbed(), &[]);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in &water_draws {
                    if draw.mesh.index_count == 0 { continue; }
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
                }
            }

            if !overlay_draws.is_empty() {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in &overlay_draws {
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(draw.indices.clone(), 0, draw.instances.clone());
                }
            }

            self.mark_renderer.draw(&mut pass, &self.frame_bind_group);
        }
        {
            //只在粒子通道绑定第二个颜色附件。关闭泛光时不回存未使用的附件。
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("particles"),
                color_attachments: &[
                    Some(wgpu::RenderPassColorAttachment {
                        view: self.post.color(), resolve_target: None,
                        ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                    }),
                    Some(wgpu::RenderPassColorAttachment {
                        view: self.post.particle_glow(), resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: if self.graphics.bloom { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
                        },
                    }),
                ],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view, depth_ops: None, stencil_ops: None,
                }),
                timestamp_writes: None, occlusion_query_set: None,
            });
            pass.set_bind_group(0, &self.frame_bind_group, &[]);
            pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
            particles.geometry.draw(&mut pass, &self.particle_pipelines);
        }

        self.activity_overlays.draw(&mut encoder, self.post.color(), &self.depth_view);
        if let Some(clip) = selection_clip {
            self.selection_renderer.draw(&mut encoder, self.post.color(), &self.depth_view,
                &self.frame_bind_group, &self.instance_buffer, &selection_draws, clip);
        }
        self.post.draw(&self.queue, &mut encoder, &color_view, self.graphics, projection, [self.config.width, self.config.height]);

        self.ui_surface().present(egui_ctx, egui_output, encoder, frame_tex, &color_view, wgpu::LoadOp::Load);
        Ok(())
    }
}

fn push_bucket<'a>(
    staging: &mut Vec<InstanceRaw>,
    bucket: &[InstanceRaw],
    mesh: &'a GpuMesh,
    main_draws: &mut Vec<InstancedDraw<'a>>,
    shadow_draws: &mut Vec<InstancedDraw<'a>>,
) {
    if bucket.is_empty() {
        return;
    }
    let start = staging.len() as u32;
    staging.extend_from_slice(bucket);
    let end = staging.len() as u32;
    main_draws.push(InstancedDraw::new(mesh, start..end));
    shadow_draws.push(InstancedDraw::new(mesh, start..end));
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vulkan_instance_buffer"),
        size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

//用实际阴影分辨率将光源投影对齐至整纹素，减轻镜头平移时的抖动。
fn build_snapped_light_vp(focus: Vec3, sun_dir: Vec3, extent: f32, size: u32) -> Mat4 {
    let up = if sun_dir.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
    let light_view = Mat4::look_at_rh(focus + sun_dir * 220.0, focus, up);
    let light_proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 10.0, 480.0);
    let mut vp = light_proj * light_view;

    let half_tex = size as f32 * 0.5;
    let origin = vp * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
    let tx = origin.x * half_tex;
    let ty = origin.y * half_tex;
    let dx = (tx.round() - tx) / half_tex;
    let dy = (ty.round() - ty) / half_tex;
    vp.w_axis.x += dx;
    vp.w_axis.y += dy;
    vp
}
