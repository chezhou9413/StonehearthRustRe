mod selection;
pub(crate) mod scene;
mod prepare;
mod doors;
mod titan;
mod post;
pub(crate) use selection::EntitySelection;
use selection::{SelectionInstances, SelectionRenderer};
use crate::ui::SelectedTarget;
use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{IVec3, Mat4, Quat, Vec3};
use rayon::prelude::*;
use sh_assets::AssetDatabase;
use sh_sim::{
    CHUNK_SIZE, ConstructionPhase, CropId, FarmPlotState, GameWorld, HeldTool,
    PropKind, ResourceId,
};
use wgpu::util::DeviceExt;
use winit::window::Window;

use crate::camera::{Frustum, OrbitCamera};
use crate::mesh::{
    InstanceRaw, MeshData, build_chunk_mesh, build_draft_mesh, build_site_mesh,
    build_unit_box_mesh,
};
use crate::model_cache::{FARM_SOIL_LIFT, FARM_SOIL_SCALE, ModelCache, harvest_bucket};
use crate::pipeline::{
    ParticleLayer, SHADOW_MAP_SIZE, create_depth_texture, create_main_pipeline, create_overlay_pipeline,
    create_particle_pipeline, create_shadow_pipeline, create_shadow_texture, create_sky_pipeline,
    create_water_pipeline,
};
use crate::vfx::ParticleSystem;

const STRUCTURE_MODEL: &str = "stonehearth/entities/gizmos/turnip_shooter/turnip_shooter.qb";
const CLAMP_TRAP_MODEL: &str = "stonehearth/entities/gizmos/clamp_trap/clamp_trap.qb";

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FrameUniforms {
    view_proj: [[f32; 4]; 4],
    inv_view_proj: [[f32; 4]; 4],
    light_view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_color: [f32; 4],
    ground_color: [f32; 4],
    fog_params: [f32; 4],
    point_light_meta: [f32; 4],
    season_tint: [f32; 4],
    weather_extra: [f32; 4],
    point_lights_pos: [[f32; 4]; 48],
    point_lights_col: [[f32; 4]; 48],
}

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
    pub fn upload(device: &wgpu::Device, data: &MeshData, label: &str) -> Self {
        let vertex_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_vb")),
            contents: bytemuck::cast_slice(&data.vertices),
            usage: wgpu::BufferUsages::VERTEX,
        });
        let index_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some(&format!("{label}_ib")),
            contents: bytemuck::cast_slice(&data.indices),
            usage: wgpu::BufferUsages::INDEX,
        });
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for vertex in &data.vertices {
            let point = Vec3::from_array(vertex.position);
            min = min.min(point);
            max = max.max(point);
        }
        if data.vertices.is_empty() { min = Vec3::ZERO; max = Vec3::ZERO; }
        Self {
            vertex_buffer,
            index_buffer,
            index_count: data.indices.len() as u32,
            model_min: min,
            model_max: max,
            model_height: max.y - min.y,
        }
    }
}

struct ChunkRenderEntry {
    aabb_min: Vec3,
    aabb_max: Vec3,
    mesh: Option<GpuMesh>,
    water_mesh: Option<GpuMesh>,
}

pub struct OverlayBox {
    pub transform: Mat4,
    pub color: [f32; 4],
}

//模板中的结构与配件分开绘制，仅含配件的蓝图没有结构网格。
pub struct TemplateGhost<'a> {
    pub bp: &'a sh_assets::building_template::CompiledBlueprint,
    pub mesh: Option<&'a GpuMesh>,
    pub origin: IVec3,
    pub valid: bool,
}

//安装预览保留未通过检查的落点，便于显示具体受阻范围。
pub struct FurniturePreview {
    pub uri: String,
    pub cell: glam::IVec3,
    pub yaw: f32,
    pub problem: Option<&'static str>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct RenderStats {
    pub visible_chunks: usize,
    pub total_chunks: usize,
    pub visible_citizens: usize,
    pub visible_hostiles: usize,
    pub draw_calls: usize,
}

struct InstancedDraw<'a> {
    mesh: &'a GpuMesh,
    instances: Range<u32>,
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
    pub shadows_enabled: bool,
    pub post_effects: [bool; 3],
    post: post::Post,
    depth: wgpu::Texture,
    depth_view: wgpu::TextureView,
    shadow_view: wgpu::TextureView,
    frame_buffer: wgpu::Buffer,
    shadow_frame_bind_group: wgpu::BindGroup,
    frame_bind_group: wgpu::BindGroup,
    instance_buffer: wgpu::Buffer,
    instance_capacity: usize,
    instance_staging: Vec<InstanceRaw>,
    harvest_buckets: Vec<Vec<InstanceRaw>>,
    // 跨帧复用渲染暂存缓冲，避免每帧重复分配点光源、粒子与存活建筑集合
    light_cands: Vec<(f32, [f32; 4], [f32; 4])>,
    alive_buildings_scratch: std::collections::HashSet<u32>,
    shadow_pipeline: wgpu::RenderPipeline,
    sky_pipeline: wgpu::RenderPipeline,
    main_pipeline: wgpu::RenderPipeline,
    water_pipeline: wgpu::RenderPipeline,
    particle_pipelines: [wgpu::RenderPipeline; ParticleLayer::ALL.len()],
    overlay_pipeline: wgpu::RenderPipeline,
    mark_renderer: crate::map_marks::MarkRenderer,
    selection_renderer: SelectionRenderer,
    pub mining_cut: crate::map_marks::MiningCut,
    pub building_cut: crate::terrain_vision::BuildingCut,
    pub(crate) scene: scene::SceneIndex,
    moving: prepare::MovingObjects,
    titan: titan::TitanScene,
    chunk_entries: Vec<ChunkRenderEntry>,
    building_meshes: HashMap<u32, GpuMesh>,
    pub(crate) edited_site: Option<u32>,
    blueprint_meshes: HashMap<u32, GpuMesh>,
    draft_preview_mesh: Option<GpuMesh>,
    sky_clouds: crate::clouds::SkyCloudLayer,
    highlight_box: GpuMesh,
    pub egui_renderer: egui_wgpu::Renderer,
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

    //初始化窗口渲染设备和场景资源。
    pub fn new(window: Arc<Window>, assets: &AssetDatabase) -> Result<Self, String> {
        let size = window.inner_size();
        let instance = wgpu::Instance::new(&wgpu::InstanceDescriptor {
            backends: wgpu::Backends::VULKAN,
            ..Default::default()
        });

        let surface = instance
            .create_surface(window)
            .map_err(|e| format!("创建 Vulkan 窗口表面失败: {e}"))?;

        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
        }))
        .ok_or_else(|| "未检测到可用的 Vulkan 显卡适配器，请确认已安装最新 Vulkan 驱动".to_string())?;

        let info = adapter.get_info();
        if info.backend != wgpu::Backend::Vulkan {
            return Err(format!("预期使用 Vulkan 后端，实际返回 {:?}", info.backend));
        }

        let (device, queue) = pollster::block_on(adapter.request_device(
            &wgpu::DeviceDescriptor {
                label: Some("stonehearth_vulkan_device"),
                required_features: wgpu::Features::empty(),
                required_limits: wgpu::Limits::default(),
                memory_hints: wgpu::MemoryHints::Performance,
            },
            None,
        ))
        .map_err(|e| format!("请求 Vulkan 逻辑设备失败: {e}"))?;

        let caps = surface.get_capabilities(&adapter);
        let output_format = caps
            .formats
            .iter()
            .copied()
            .find(|f| matches!(f, wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Rgba8Unorm))
            .unwrap_or(caps.formats[0]);

        let format = post::SCENE_FORMAT;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format: output_format,
            width: size.width.max(1),
            height: size.height.max(1),
            // 严格使用 Vulkan Fifo 垂直同步，彻底杜绝 Windows 桌面合成下 AutoVsync/Mailbox 偶发白/黑屏闪烁
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
        };
        surface.configure(&device, &config);
        let activity_overlays = crate::activity_overlays::ActivityOverlays::new(&device,&queue,assets,format)?;

        let depth = create_depth_texture(&device, config.width, config.height);
        let depth_view = depth.create_view(&Default::default());
        let post = post::Post::new(&device, &queue, assets, output_format, &depth, &depth_view)?;
        let shadow_view = create_shadow_texture(&device);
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
            ],
        });

        let frame_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("frame_bg"),
            layout: &frame_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&shadow_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&shadow_sampler),
                },
            ],
        });

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("voxel_instanced_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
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
        let main_pipeline = create_main_pipeline(&device, &main_pl, &shader, format);
        let water_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water_layout"),
            bind_group_layouts: &[&frame_layout, post.water_layout()],
            push_constant_ranges: &[],
        });
        let water_pipeline = create_water_pipeline(&device, &water_layout, &shader, format);
        let particle_pipelines = ParticleLayer::ALL.map(|layer|
            create_particle_pipeline(&device, &main_pl, &shader, format, layer));
        let overlay_pipeline = create_overlay_pipeline(&device, &main_pl, &shader, format);
        let mark_renderer = crate::map_marks::MarkRenderer::new(&device, &main_pl, format);
        let selection_renderer = SelectionRenderer::new(&device, &main_pl, &shader, format, config.width, config.height);

        let initial_cap = 24576usize;
        let instance_buffer = create_instance_buffer(&device, initial_cap);
        let highlight_box = GpuMesh::upload(&device, &build_unit_box_mesh(0.02), "highlight_box");
        let egui_renderer = egui_wgpu::Renderer::new(&device, output_format, None, 1, false);

        Ok(Self {
            activity_overlays,
            device,
            queue,
            surface,
            config,
            gpu_name: info.name,
            stats: RenderStats::default(),
            shadows_enabled: true,
            post_effects: [true; 3],
            post,
            depth,
            depth_view,
            shadow_view,
            frame_buffer,
            shadow_frame_bind_group,
            frame_bind_group,
            instance_buffer,
            instance_capacity: initial_cap,
            instance_staging: Vec::with_capacity(initial_cap),
            harvest_buckets: Vec::new(),
            light_cands: Vec::with_capacity(64),
            alive_buildings_scratch: std::collections::HashSet::with_capacity(32),
            shadow_pipeline,
            sky_pipeline,
            main_pipeline,
            water_pipeline,
            particle_pipelines,
            overlay_pipeline,
            mark_renderer,
            selection_renderer,
            mining_cut: Default::default(),
            building_cut: Default::default(),
            scene: Default::default(),
            moving: Default::default(),
            titan: titan::TitanScene::load(assets)?,
            chunk_entries: Vec::new(),
            building_meshes: HashMap::new(),
            edited_site: None,
            blueprint_meshes: HashMap::new(),
            draft_preview_mesh: None,
            sky_clouds: crate::clouds::SkyCloudLayer::new(),
            highlight_box,
            egui_renderer,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 || (width == self.config.width && height == self.config.height) {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
        self.depth = create_depth_texture(&self.device, width, height);
        self.depth_view = self.depth.create_view(&Default::default());
        self.post.resize(&self.device, &self.depth, &self.depth_view);
        self.selection_renderer.resize(&self.device, width, height);
    }

    pub fn sync_dirty_chunks(&mut self, world: &mut GameWorld, assets: &AssetDatabase) {
        let total = world.terrain.chunks().len();
        if self.chunk_entries.len() != total {
            self.chunk_entries = world
                .terrain
                .chunks()
                .iter()
                .map(|c| {
                    let min = (c.coord * CHUNK_SIZE as i32).as_vec3();
                    ChunkRenderEntry {
                        aabb_min: min,
                        aabb_max: min + Vec3::splat(CHUNK_SIZE as f32),
                        mesh: None,
                        water_mesh: None,
                    }
                })
                .collect();
        }

        let range = world.terrain.dirty_chunk_range();
        if range.is_empty() {
            return;
        }

        let palette = assets.palette(world.biome, sh_assets::palette::Season::Spring);
        let rebuilt: Vec<(usize, MeshData, MeshData)> = range
            .into_par_iter()
            .filter_map(|idx| {
                let chunk = &world.terrain.chunks()[idx];
                chunk.dirty.then(|| {
                    let (solid, water) = build_chunk_mesh(world, chunk, palette, &self.mining_cut);
                    (idx, solid, water)
                })
            })
            .collect();

        for (idx, solid_data, water_data) in rebuilt {
            self.chunk_entries[idx].mesh = if solid_data.indices.is_empty() {
                None
            } else {
                Some(GpuMesh::upload(&self.device, &solid_data, &format!("chunk_{idx}")))
            };
            self.chunk_entries[idx].water_mesh = if water_data.indices.is_empty() {
                None
            } else {
                Some(GpuMesh::upload(&self.device, &water_data, &format!("chunk_w_{idx}")))
            };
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

    //同步发生砌筑变化或显示状态变化的建筑网格（复用存活集合，避免每帧分配 HashSet）。
    pub fn sync_dirty_buildings(&mut self, world: &mut GameWorld, mode: crate::terrain_vision::BuildingVision, eye: Vec3) {
        self.alive_buildings_scratch.clear();
        self.alive_buildings_scratch.extend(world.buildings.iter().map(|b| b.id));
        if self.building_meshes.len() > self.alive_buildings_scratch.len()
            || self.blueprint_meshes.len() > self.alive_buildings_scratch.len()
            || self.building_meshes.keys().any(|id| !self.alive_buildings_scratch.contains(id))
            || self.blueprint_meshes.keys().any(|id| !self.alive_buildings_scratch.contains(id))
        {
            let alive = &self.alive_buildings_scratch;
            self.building_cut.retain(alive);
            self.building_meshes.retain(|id, _| alive.contains(id));
            self.blueprint_meshes.retain(|id, _| alive.contains(id));
        }
        for site in &mut world.buildings {
            let view_changed = self.building_cut.update(site,mode,eye,&self.mining_cut);
            if !site.mesh_dirty && !view_changed {
                continue;
            }
            site.mesh_dirty = false;
            let hidden = self.building_cut.cells(site.id);
            for (placed, cache) in [(true, &mut self.building_meshes), (false, &mut self.blueprint_meshes)] {
                let data = build_site_mesh(site, hidden, placed);
                if data.indices.is_empty() { cache.remove(&site.id); }
                else { cache.insert(site.id, GpuMesh::upload(&self.device, &data, "construction_surface")); }
            }
        }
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
        //最小化、切屏或重建交换链时，字体和页面贴图的增量仍需上传，否则后续帧不会重发。
        for (id, delta) in &egui_output.textures_delta.set {
            self.egui_renderer.update_texture(&self.device, &self.queue, *id, delta);
        }
        let frame_tex = match self.surface.get_current_texture() {
            Ok(frame) => frame,
            Err(error) => {
                for id in &egui_output.textures_delta.free {
                    self.egui_renderer.free_texture(id);
                }
                return Err(error);
            }
        };
        let color_view = frame_tex
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());

        let scene_time = motion.display_time(world.sim_time);
        let lighting = world.calendar.lighting_sample(world.biome, world.season);
        let w_mult = world.weather.light_intensity_mult();
        let sky_rgb = [
            lighting.sky_color[0] * w_mult,
            lighting.sky_color[1] * w_mult,
            lighting.sky_color[2] * (0.94_f32.min(w_mult + 0.08)),
        ];
        let sun_rgb = [
            lighting.sun_color[0] * w_mult,
            lighting.sun_color[1] * w_mult,
            lighting.sun_color[2] * w_mult,
        ];
        let sun_dir = lighting.sun_dir;
        let shadow_extent = (camera.distance * 1.45).clamp(72.0, 195.0);
        let light_vp = build_snapped_light_vp(camera.target, sun_dir, shadow_extent);
        let main_frustum = camera.frustum();
        let shadow_frustum = self.shadows_enabled.then(|| Frustum::from_view_proj(light_vp));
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

        // 收集距离镜头最近的最多 48 盏已点亮动态点光源（按光源材质区分火焰橙/暖灯金/锻炉红/魔法青蓝）
        self.light_cands.clear();
        for light in &particles.effect_lights {
            let p = light.offset;
            self.light_cands.push((p.distance_squared(camera.target), [p.x, p.y, p.z, light.radius], light.color));
        }
        let flicker = 1.0 + (scene_time * 7.3).sin() * 0.055 + (scene_time * 13.1).cos() * 0.035;
        let is_dark = world.is_dark_for_lamps();
        for prop in &world.props {
            if prop.kind == PropKind::Firepit && prop.fire.is_lit() {
                let uri = prop.hearth_uri.as_deref().unwrap_or("stonehearth:decoration:firepit");
                let rotation = glam::Quat::from_rotation_y(prop.yaw);
                for light in particles.lights(uri) {
                    let p = prop.pos + rotation * light.offset;
                    self.light_cands.push((p.distance_squared(camera.target), [p.x, p.y, p.z, light.radius * flicker], light.color));
                }
            }
        }
        for camp in world.enemy_camps.iter().filter(|c| c.kind == sh_sim::CampKind::TitanRift && c.alive_props() > 0) {
            for light in particles.lights("stonehearth:decoration:corrupt:firepit_titan") {
                let p = Vec3::from_array(camp.center) + light.offset;
                self.light_cands.push((p.distance_squared(camera.target), [p.x, p.y, p.z, light.radius * flicker], light.color));
            }
        }
        for &i in &self.scene.lights {
            let f = &world.furniture[i];
            if !f.built { continue; }
            let workshop = particles.workshop_lights(motion, f);
            if workshop.is_some() || f.is_lamp_lit(is_dark) || f.titan_ward.is_some() {
                let lights = workshop.unwrap_or_else(|| particles.lights(&f.uri));
                if workshop.is_some() || !lights.is_empty() {
                    let rotation = glam::Quat::from_rotation_y(f.yaw);
                    for light in lights {
                        let p = f.pos + rotation * light.offset;
                        self.light_cands.push((p.distance_squared(camera.target), [p.x, p.y, p.z, light.radius * flicker], light.color));
                    }
                    continue;
                }
                let p = f.pos + Vec3::new(0.0, 1.25, 0.0);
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
                self.light_cands.push((p.distance_squared(camera.target), [p.x, p.y, p.z, rad], col));
            }
        }
        self.light_cands.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut point_lights_pos = [[0.0_f32; 4]; 48];
        let mut point_lights_col = [[0.0_f32; 4]; 48];
        let pl_count = self.light_cands.len().min(48);
        for (i, &(_, pos, col)) in self.light_cands.iter().take(48).enumerate() {
            point_lights_pos[i] = pos;
            point_lights_col[i] = col;
        }
        let night_glow = (0.18 + lighting.night_factor * 1.05).clamp(0.0, 1.25);
        //落雷事件同时驱动地面闪光和雷声。
        let lightning = particles.lightning;
        let snow_cover = match (world.season, world.weather) {
            (_, sh_sim::WeatherKind::Blizzard) => 0.95,
            (_, sh_sim::WeatherKind::Snow) => 0.78,
            (_, sh_sim::WeatherKind::SnowSunny) => 0.58,
            (sh_assets::palette::Season::Winter, _) if world.biome != sh_assets::palette::BiomeKind::Desert => 0.52,
            _ if world.biome == sh_assets::palette::BiomeKind::Arctic => 0.70,
            _ => 0.0,
        };
        let height_fog_density = match world.weather {
            sh_sim::WeatherKind::Foggy => 0.011,
            sh_sim::WeatherKind::Blizzard | sh_sim::WeatherKind::Sandstorm | sh_sim::WeatherKind::Titanstorm => 0.0085,
            sh_sim::WeatherKind::Rain | sh_sim::WeatherKind::Thunderstorm | sh_sim::WeatherKind::Snow | sh_sim::WeatherKind::Sandy => 0.004,
            _ => 0.0012,
        };
        let sun_vis = match world.weather {
            sh_sim::WeatherKind::Sunny | sh_sim::WeatherKind::Lucky | sh_sim::WeatherKind::Windy => 1.0,
            sh_sim::WeatherKind::RainSunny | sh_sim::WeatherKind::SnowSunny | sh_sim::WeatherKind::Cloudy => 0.55,
            _ => 0.12,
        };
        let base_grass = sh_assets::color_map::srgb_to_linear(
            assets.palette(world.biome, sh_assets::palette::Season::Spring).grass,
        );
        let cur_grass = sh_assets::color_map::srgb_to_linear(
            assets.palette(world.biome, world.season).grass,
        );
        let season_tint = [
            cur_grass[0] / base_grass[0].max(0.01),
            cur_grass[1] / base_grass[1].max(0.01),
            cur_grass[2] / base_grass[2].max(0.01),
            1.0,
        ];

        let view_proj = camera.view_proj();
        let inv_view_proj = view_proj.inverse();
        let frame_u = FrameUniforms {
            view_proj: view_proj.to_cols_array_2d(),
            inv_view_proj: inv_view_proj.to_cols_array_2d(),
            light_view_proj: light_vp.to_cols_array_2d(),
            camera_pos: [camera.eye_position().x, camera.eye_position().y, camera.eye_position().z, 1.0],
            sun_dir: [sun_dir.x, sun_dir.y, sun_dir.z, if self.shadows_enabled { 1.0 } else { 0.0 }],
            sun_color: [sun_rgb[0], sun_rgb[1], sun_rgb[2], 1.0],
            sky_color: [sky_rgb[0], sky_rgb[1], sky_rgb[2], 1.0],
            ground_color: [
                lighting.ground_color[0] * w_mult,
                lighting.ground_color[1] * w_mult,
                lighting.ground_color[2] * w_mult,
                1.0,
            ],
            fog_params: [240.0, 680.0, scene_time, f32::from(u8::from(vision.appeal_enabled))],
            point_light_meta: [
                pl_count as f32,
                night_glow,
                lightning,
                crate::clouds::ground_cloud_shadow_strength(world.weather, lighting.night_factor),
            ],
            season_tint,
            weather_extra: [snow_cover, height_fog_density, lighting.night_factor, sun_vis],
            point_lights_pos,
            point_lights_col,
        };
        self.queue
            .write_buffer(&self.frame_buffer, 0, bytemuck::bytes_of(&frame_u));

        self.instance_staging.clear();
        self.instance_staging.push(InstanceRaw {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            tint: [1.0, 1.0, 1.0, 0.0],
        });

        let mut main_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut water_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(64);
        let mut shadow_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut overlay_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(16);
        let mut highlighted = SelectionInstances::default();
        let mut planned = SelectionInstances::default();

        // 1. 地形分块与半透明水体分块视锥裁剪（水体不投射黑色实心阴影，保留河床光照）
        let mut visible_chunks = 0usize;
        for entry in &self.chunk_entries {
            let in_main = main_frustum.intersects_aabb(entry.aabb_min, entry.aabb_max);
            if in_main {
                if let Some(mesh) = entry.mesh.as_ref() {
                    visible_chunks += 1;
                    main_draws.push(InstancedDraw { mesh, instances: 0..1 });
                }
                if let Some(wmesh) = entry.water_mesh.as_ref() {
                    water_draws.push(InstancedDraw { mesh: wmesh, instances: 0..1 });
                }
            }
            if let Some(mesh) = entry.mesh.as_ref()
                && shadow_frustum.as_ref().is_some_and(|s| s.intersects_aabb(entry.aabb_min, entry.aabb_max))
            {
                shadow_draws.push(InstancedDraw { mesh, instances: 0..1 });
            }
        }

        //使用旗帜和炉火自身的王国及祝福模型。
        for prop in &world.props {
            let cell=prop.pos.floor().as_ivec3();
            if !self.mining_cut.entity_visible(cell) { continue; }
            let model = Mat4::from_translation(prop.pos)
                * Mat4::from_rotation_y(prop.yaw)
                * Mat4::from_scale(Vec3::splat(prop.scale));
            let instance = InstanceRaw {
                model: model.to_cols_array_2d(),
                tint: vision.probe.tint(cell,[1.0,1.0,1.0,0.0]),
            };
            if let Some(uri) = &prop.hearth_uri {
                if let Some(mesh) = models.entity_mesh(uri) {
                    push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
                }
            } else {
                let mesh = models.prop_mesh(prop.kind, world.player_kingdom(prop.owner), world.town(prop.owner).banner_buff);
                push_bucket(&mut self.instance_staging, &[instance], mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        // 2b. 原版 4 支战斗小队的 3D 战术旗帜实景模型与放置预览虚影（party_command_marker_1..4.qb）
        for (pi, party) in world.town(world.viewer).parties.iter().enumerate() {
            let Some(pos) = party.order.target_pos() else { continue; };
            let cell = pos.floor().as_ivec3();
            if !self.mining_cut.entity_visible(cell) { continue; }
            if !main_frustum.intersects_sphere(pos + Vec3::Y * 1.5, 3.0)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(pos + Vec3::Y * 1.5, 3.0))
            {
                continue;
            }
            let mat = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(0.11));
            let mesh = models.party_banner_mesh(pi);
            if let Some(color) = selection.color(SelectedTarget::Party(pi as u8)) {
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
        let harvest_buckets = &mut self.harvest_buckets;
        harvest_buckets.resize_with(models.harvest_models.len(), Vec::new);
        for bucket in harvest_buckets.iter_mut() { bucket.clear(); }
        for &index in &self.scene.nodes.visible {
            let node = &world.harvest_nodes[index];
            let model = Mat4::from_translation(node.pos)
                * Mat4::from_rotation_y(node.yaw)
                * Mat4::from_scale(Vec3::splat(node.scale));
            let b_idx = harvest_bucket(node.kind, node.depleted);
            let tint = vision.probe.tint(node.cell, [1.0, 1.0, 1.0, 0.0]);
            harvest_buckets[b_idx].push(InstanceRaw {
                model: model.to_cols_array_2d(),
                tint,
            });
            if let Some(color) = selection.item_color(SelectedTarget::HarvestNode(node.id), tint) {
                highlighted.push(models.harvest_mesh(node.kind, node.depleted, world.season), model, color);
            }
        }
        for (i, &(kind, depleted)) in models.harvest_models.iter().enumerate() {
            if harvest_buckets[i].is_empty() { continue; }
            let mesh = models.harvest_mesh(kind, depleted, world.season);
            push_bucket(&mut self.instance_staging, &harvest_buckets[i], mesh, &mut main_draws, &mut shadow_draws);
        }

        // 4. 农田耕地垄/沟渠 + 全部在田作物实例化合批
        let mut plantable_dirt_bucket: Vec<InstanceRaw> = Vec::new();
        let mut furrow_dirt_bucket: Vec<InstanceRaw> = Vec::new();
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
            let (crop, stage) = match plot.state {
                FarmPlotState::Growing { crop, stage, .. } => (crop, stage),
                FarmPlotState::Mature { crop, .. } => (crop, world.crops.get(crop).mature_stage()),
                FarmPlotState::Withered { crop } => (crop, world.crops.get(crop).mature_stage() + 1),
                _ => continue,
            };
            let yaw = (((plot.cell.x * 73 + plot.cell.z * 31) & 3) as f32) * std::f32::consts::FRAC_PI_2;
            let crop_mat = Mat4::from_translation(p + Vec3::Y * models.crop_model(crop).origin_y)
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::splat(world.crops.get(crop).model_scale));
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
        for ((crop, stage), bucket) in crop_buckets {
            push_bucket(
                &mut self.instance_staging,
                &bucket,
                models.crop_model(crop).stage(stage),
                &mut main_draws,
                &mut shadow_draws,
            );
        }

        // 4b. 已砌筑的建筑实体网格（按 AABB 主视锥与阴影视锥裁剪）、脚手架、木梯与全部家具实例化合批
        for (&id, mesh) in &self.building_meshes {
            let in_main = main_frustum.intersects_aabb(mesh.model_min, mesh.model_max);
            if in_main {
                main_draws.push(InstancedDraw { mesh, instances: 0..1 });
                if let Some(color) = selection.color(SelectedTarget::Building(id)) {
                    highlighted.push(mesh, Mat4::IDENTITY, color);
                }
            }
            if shadow_frustum.as_ref().is_some_and(|s| s.intersects_aabb(mesh.model_min, mesh.model_max)) {
                shadow_draws.push(InstancedDraw { mesh, instances: 0..1 });
            }
        }

        let mut scaf_body_bucket: Vec<InstanceRaw> = Vec::new();
        let mut scaf_top_bucket: Vec<InstanceRaw> = Vec::new();
        let mut ladder_bucket: Vec<InstanceRaw> = Vec::new();
        for site in &world.buildings {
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
                //施工预览和建成的站板共用朝向、尺寸与原版模型。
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
                    planned.push(&models.ladder_segment, mat, [0.52, 0.9, 1.0, 0.47]);
                    continue;
                }
                ladder_bucket.push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 1.0, 1.0, 0.0],
                });
            }
        }
        //悬停预览和已下单的梯节共用同一组变换，完工后切换到实体与阴影批次。
        let ladders = world.standalone_ladders.iter().map(|l| (Some(l.id), l.base, l.normal_xz, l.height, Some(l.built.as_slice())))
            .chain(ladder_preview.map(|(base, normal, height)| (None, base, normal, height, None)));
        for (lad_id, base, normal, height, built) in ladders {
            let rotation = Mat4::from_rotation_y((normal.x as f32).atan2(normal.y as f32));
            let lad_hl = lad_id.and_then(|id| selection.color(SelectedTarget::StandaloneLadder(id)));
            for dy in 0..height {
                let cell = base + IVec3::Y * dy;
                if !self.mining_cut.entity_visible(cell) { continue; }
                let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if !main_frustum.intersects_sphere(pos, 1.8) && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(pos, 1.8)) { continue; }
                let mat = Mat4::from_translation(pos) * rotation * Mat4::from_scale(Vec3::splat(0.1));
                if let Some(color) = lad_hl {
                    highlighted.push(&models.ladder_segment, mat, color);
                }
                if built.is_some_and(|parts| parts[dy as usize]) {
                    ladder_bucket.push(InstanceRaw { model: mat.to_cols_array_2d(), tint: [1.0, 1.0, 1.0, 0.0] });
                } else {
                    planned.push(&models.ladder_segment, mat, [0.52, 0.9, 1.0, 0.47]);
                }
            }
        }
        push_bucket(&mut self.instance_staging, &scaf_body_bucket, &models.scaffold_body, &mut main_draws, &mut shadow_draws);
        push_bucket(&mut self.instance_staging, &scaf_top_bucket, &models.scaffold_top, &mut main_draws, &mut shadow_draws);
        push_bucket(&mut self.instance_staging, &ladder_bucket, &models.ladder_segment, &mut main_draws, &mut shadow_draws);

        let mut furn_buckets: HashMap<&str, Vec<InstanceRaw>> = HashMap::new();
        let fixtures = self.scene.furniture.visible.iter().filter_map(|&index| {
            let f = &world.furniture[index];
            if !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { return None; }
            let pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
            let variant = self.moving.bed_model(world, f).filter(|path| models.entity_mesh(path).is_some());
            let staged = !f.built && f.delivery == sh_sim::installation::Delivery::OnSite;
            Some((f.id, f.uri.as_str(), pos, f.cell, f.yaw, f.built, staged, variant, f.gizmo.map(|g| (f, g.kind))))
        });
        //剧情闸门和城内门使用相同的模型原点、骨架、开关效果及阴影。
        let gate = self.scene.doors.visible_gate.map(|(id, pos)| {
            (id, sh_sim::campaigns_visitors::DragonGuard::GATE_URI, pos, pos.floor().as_ivec3(), 0.0, true, false, None, None)
        });
        for (id, uri, pos, cell, yaw, built, staged, variant, gizmo) in fixtures.chain(gate) {
            let scale = assets.catalog.get(uri).map(|e| e.scale).unwrap_or(0.1);
            let mat = Mat4::from_translation(pos)
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            let tint = if built {
                vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0])
            } else if staged {
                [0.54, 0.96, 0.67, 0.46]
            } else {
                [0.45, 0.85, 1.0, 0.42]
            };
            let highlight = selection.item_color(SelectedTarget::Furniture(id), tint);
            if built && let Some((open, start)) = self.scene.doors.by_id.get(&id).and_then(|door| door.action)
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
            if built && let Some((f, kind)) = gizmo && let Some(model) = models.gizmo_models.get(&kind) {
                model.visit(models, f, mat, scene_time, |mesh, transform| {
                    if let Some(color) = highlight { highlighted.push(mesh, transform, color); }
                    let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket(&mut self.instance_staging, &[raw], mesh, &mut main_draws, &mut shadow_draws);
                });
                continue;
            }
            if built && let Some(device) = models.workshop_models.get(uri) {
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
            furn_buckets.entry(uri).or_default().push(InstanceRaw {
                model: mat.to_cols_array_2d(),
                tint,
            });
        }
        //模板、拖动预览和施工中尚未安装的配件按完工时相同的格线对齐。
        let planned_transform = |uri: &str, center: Vec3, yaw: f32| {
            let pos = world.resources.fixture_position(uri, center, yaw);
            let scale = assets.catalog.get(uri).map_or(0.1, |e| e.scale);
            Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(yaw), pos)
        };
        if let Some(template) = template {
            let tint = if template.valid { [0.60, 0.90, 1.0, 0.58] } else { [1.0, 0.28, 0.24, 0.68] };
            if let Some(mesh) = template.mesh {
                planned.push(mesh, Mat4::from_translation(template.origin.as_vec3()), tint);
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
            let pos = prev.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let mat = planned_transform(&prev.uri, pos, prev.yaw);
            let color = if prev.problem.is_some() { [1.0, 0.23, 0.16, 0.68] } else { [0.35, 0.92, 1.0, 0.55] };
            if let Some(mesh) = models.entity_mesh(&prev.uri) { planned.push(mesh, mat, color); }
        }
        for (uri, bucket) in furn_buckets {
            if let Some(mesh) = models.entity_mesh(uri) {
                push_bucket(&mut self.instance_staging, &bucket, mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        // 5. 地面/仓库掉落物 + 居民怀抱中的物资，按实际出现的 ResourceId 稀疏合批
        let mut res_bucket_idx: HashMap<u16, usize> = HashMap::new();
        let mut res_buckets: Vec<(ResourceId, Vec<InstanceRaw>)> = Vec::new();
        let mut push_res_instance = |kind: ResourceId, raw: InstanceRaw| {
            let bidx = *res_bucket_idx.entry(kind.0).or_insert_with(|| {
                let i = res_buckets.len();
                res_buckets.push((kind, Vec::new()));
                i
            });
            res_buckets[bidx].1.push(raw);
        };
        let mut creature_buckets: HashMap<&str, Vec<InstanceRaw>> = HashMap::new();
        for &index in &self.scene.items.visible {
            let item = &world.dropped_items[index];
            let r_scale = world.resources.get(item.kind).scale;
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
                Vec3::splat(world.resources.get(kind).scale), Quat::from_rotation_y(yaw), pos,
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
            let model = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(world.resources.get(kind).scale));
            push_res_instance(kind, InstanceRaw {
                model: model.to_cols_array_2d(), tint: vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]),
            });
        }

        //同批物品使用原版工作台的统一落点和物品自身的模型比例。
        for order in world.workshops.iter().flat_map(|w| &w.orders).filter(|o| o.laid > 0 || !o.products.is_empty()) {
            let Some((cell, base, yaw)) = self.ingredient_surface(world, assets, order) else { continue; };
            if !main_frustum.intersects_sphere(base, 1.5)
                && !shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(base, 1.5)) { continue; }
            let table = Mat4::from_translation(base) * Mat4::from_rotation_y(yaw);
            let lifting = order.bench_id.is_none() && !order.products.is_empty()
                && world.citizens.iter().any(|c| matches!(c.task, sh_sim::CitizenTask::CraftHandling(action) if action.lifting(order.id)));
            let skip = usize::from(lifting);
            for item in order.worktop_items().skip(skip) {
                let rid = item.resource_id();
                let model = table * Mat4::from_scale(Vec3::splat(world.resources.get(rid).scale));
                push_res_instance(rid, InstanceRaw { model: model.to_cols_array_2d(), tint: vision.probe.tint(cell, [1.0, 1.0, 1.0, 0.0]) });
            }
        }

        // 6. 居民与旅人骨骼部件合批 + carry 怀抱资源/伤员 + mainHand 全职业 17 种工具与 5 槽装备
        let mut tpl_buckets: Vec<Vec<Vec<InstanceRaw>>> = models
            .citizen_templates
            .iter()
            .map(|t| (0..t.parts.len()).map(|_| Vec::new()).collect())
            .collect();
        let mut tool_buckets: [Vec<InstanceRaw>; HeldTool::COUNT] = std::array::from_fn(|_| Vec::new());

        // 若有伤员处于被抬行状态，预计算对应救援者的 carry 骨骼世界矩阵，使伤员精准贴合双臂不再穿地
        let any_carried = self.moving.citizens.iter().any(|v| v.pose.anim_state == sh_sim::AnimState::Carried);
        let rescuer_carry_mats: HashMap<u32, Mat4> = if any_carried {
            let mut map = HashMap::new();
            for vis in &self.moving.citizens {
                let rescuer = &world.citizens[vis.index];
                if let sh_sim::CitizenTask::Rescue { target_citizen_id, stage: 1, .. } = rescuer.task {
                    let rtpl = &models.citizen_templates[vis.template];
                    let rmat = Mat4::from_translation(vis.pose.pos)
                        * Mat4::from_rotation_y(vis.pose.yaw)
                        * Mat4::from_scale(Vec3::splat(rtpl.render_scale));
                    let carry = models.sample_citizen_carry_matrix_for(rtpl.rig_kind, &vis.pose, rmat);
                    map.insert(target_citizen_id, carry);
                }
            }
            map
        } else {
            HashMap::new()
        };

        //单份餐食和其他按路径加载的实体共用模型缓存与绘制批次。
        let mut equip_buckets: HashMap<(&str, u8), Vec<InstanceRaw>> = HashMap::new();
        struct PreparedCitizen<'a> {
            in_main: bool,
            tpl_idx: usize,
            highlight: Option<[f32; 4]>,
            part_mats: Vec<Mat4>,
            carry: Option<(ResourceId, Option<&'a str>, Mat4)>,
            tools: [Option<(HeldTool, Mat4)>; 2],
            equips: Vec<(&'a str, u8, Mat4)>,
        }
        let prep_one = |visible: &prepare::VisibleCitizen| -> PreparedCitizen<'_> {
            let citizen = &world.citizens[visible.index];
            let pose = visible.pose;
            let in_main = visible.main;
            let tpl_idx = visible.template;
            let tpl = &models.citizen_templates[tpl_idx];
            let rig_kind = tpl.rig_kind;
            let entity_mat = if let Some(carry) = visible.grabbed {
                carry * Mat4::from_scale(Vec3::splat(tpl.render_scale))
            } else if pose.anim_state == sh_sim::AnimState::Carried
                && let Some(&carry_world) = rescuer_carry_mats.get(&citizen.id)
            {
                carry_world * Mat4::from_translation(Vec3::new(0.0, -3.5, 0.0))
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
            let part_mats = tpl
                .parts
                .iter()
                .map(|part| models.sample_armed_part(rig_kind, &pose, entity_mat, &part.bone_name, shot))
                .collect();
            let carry = visible.carry.map(|id| {
                let mat = if pose.anim_state == sh_sim::AnimState::Promote
                    && pose.anim_time >= citizen.promotion_clip(&world.resources).main_hand
                {
                    models.sample_citizen_hand_matrix_for(rig_kind, &pose, entity_mat)
                } else {
                    models.sample_citizen_carry_matrix_for(rig_kind, &pose, entity_mat)
                };
                (id, citizen.held_variant(world), mat)
            });

            //使用与预加载相同的槽位选择，默认装备和领到的装备只绘制一件。
            let mut equips = Vec::new();
            for (qb, mode, bone) in crate::citizen_models::equipment_parts(
                world, citizen, rig_kind, pose.anim_state, carry.is_some(),
            ) {
                if models.equipment_mesh(qb, mode).is_some() {
                    let mat = models.sample_armed_part(rig_kind, &pose, entity_mat, bone, shot);
                    equips.push((qb, mode, mat));
                }
            }
            let tool = citizen.held_tool
                .filter(|t| !matches!(t, HeldTool::Blade | HeldTool::Bow | HeldTool::Mace))
                .map(|tool| (tool, models.sample_citizen_hand_matrix_for(rig_kind, &pose, entity_mat)));
            //凿刻和研磨都有独立的副手工具，跟随副手骨骼运动。
            let offhand = match citizen.held_tool {
                Some(HeldTool::MasonHammer) => Some(HeldTool::Chisel),
                Some(HeldTool::Pestle) => Some(HeldTool::Mortar),
                _ => None,
            }.map(|item| (item, models.sample_citizen_part_matrix_for(rig_kind, &pose, entity_mat, "offHand")));
            PreparedCitizen {
                in_main,
                tpl_idx,
                highlight,
                part_mats,
                carry,
                tools: [tool, offhand],
                equips,
            }
        };
        let visible = &self.moving.citizens;
        let prepared: Vec<PreparedCitizen<'_>> = if visible.len() >= 128 {
            visible.par_iter().map(prep_one).collect()
        } else {
            visible.iter().map(prep_one).collect()
        };

        let mut visible_citizens = 0usize;
        for prep in prepared {
            if prep.in_main {
                visible_citizens += 1;
            }
            let tpl = &models.citizen_templates[prep.tpl_idx];
            for (part_idx, (part, mat)) in tpl.parts.iter().zip(prep.part_mats).enumerate() {
                if let Some(color) = prep.highlight {
                    highlighted.push(&part.mesh, mat, color);
                }
                tpl_buckets[prep.tpl_idx][part_idx].push(InstanceRaw {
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

        // 渲染来访旅人实体（复用对应外观模板并支持真实骨骼动画与选中描边）
        for &(t_idx, pose, tpl_idx) in &self.moving.travelers {
            let traveler = &world.travelers[t_idx];
            let tpl = &models.citizen_templates[tpl_idx];
            let entity_mat = Mat4::from_translation(pose.pos)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(tpl.render_scale));
            let hl = selection.color(SelectedTarget::Traveler(traveler.id));
            for (part_idx, part) in tpl.parts.iter().enumerate() {
                let mat = models.sample_citizen_part_matrix_for(tpl.rig_kind, &pose, entity_mat, &part.bone_name);
                if let Some(color) = hl {
                    highlighted.push(&part.mesh, mat, color);
                }
                tpl_buckets[tpl_idx][part_idx].push(InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint: [1.0, 0.98, 0.92, 0.0],
                });
            }
        }

        for ((qb, mode), instances) in &equip_buckets {
            if let Some(mesh) = models.equipment_mesh(qb, *mode) {
                push_bucket(&mut self.instance_staging, instances, mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        for (tpl_idx, part_buckets) in tpl_buckets.into_iter().enumerate() {
            for (part_idx, instances) in part_buckets.into_iter().enumerate() {
                let mesh = &models.citizen_templates[tpl_idx].parts[part_idx].mesh;
                push_bucket(&mut self.instance_staging, &instances, mesh, &mut main_draws, &mut shadow_draws);
            }
        }

        // 6b. 敌对怪物（含全系 Boss/泰坦与主手武器）、野生动物、牧场牲畜、防守工事与猎人实体捕兽夹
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
            let qb = m.kind.qb_path_for_biome(world.biome);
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
        res_buckets.sort_by_key(|(rid, _)| rid.0);
        for (rid, bucket) in &res_buckets {
            push_bucket(
                &mut self.instance_staging,
                bucket,
                models.resource_mesh(*rid),
                &mut main_draws,
                &mut shadow_draws,
            );
        }
        for idx in 0..HeldTool::COUNT {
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
                if !self.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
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
        //主墓室毁坏后，墓碑和围栏仍按各自所在的格子判断可见性。
        for camp in world.camp_scenery() {
            for (index, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 { continue; }
                let pos = camp.prop_world_pos(&world.terrain, index);
                if !self.mining_cut.entity_visible(pos.floor().as_ivec3()) { continue; }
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
        // 工程师自动箭塔与捕兽夹实景模型（按 is_turret 区分 turnip_shooter.qb 与 clamp_trap.qb）
        for def in &world.defenses {
            let p = Vec3::from_array(def.pos);
            if !self.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
            if main_frustum.intersects_sphere(p + Vec3::new(0.0, 1.0, 0.0), 3.0)
                || shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p + Vec3::new(0.0, 1.0, 0.0), 3.0))
            {
                let (model_path, scale) = if def.is_turret { (STRUCTURE_MODEL, 0.11) } else { (CLAMP_TRAP_MODEL, 0.10) };
                let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(scale));
                creature_buckets
                    .entry(model_path)
                    .or_default()
                    .push(InstanceRaw {
                        model: mat.to_cols_array_2d(),
                        tint: [1.0, 1.0, 1.0, 0.0],
                    });
            }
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
        for visitor in world.campaigns.visits.actors().chain(world.campaigns.titan.guests()) {
            let (qb, position, scale) = (visitor.qb, visitor.position, visitor.scale);
            let pos = Vec3::from_array(position);
            if !self.mining_cut.entity_visible(pos.floor().as_ivec3())
                || !main_frustum.intersects_sphere(pos + Vec3::Y, 3.0)
            {
                continue;
            }
            let look = world.camp_center - pos;
            let model = Mat4::from_translation(pos)
                * Mat4::from_rotation_y(visitor.yaw.unwrap_or_else(|| look.x.atan2(look.z)))
                * Mat4::from_scale(Vec3::splat(scale));
            let tint = [1.0, 1.0, 1.0, 0.0];
            if let Some(rc) = models.rigged_creature(qb) {
                let batches = rigged_buckets.entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                for (part, instances) in rc.parts.iter().zip(batches) {
                    let time = if visitor.yaw.is_none() || qb.contains("/npc/dragonborn/") { world.sim_time + pos.x } else { visitor.time };
                    let mat = rc.sample_part_matrix(model, &part.bone_name, time, visitor.moving, visitor.gesturing);
                    instances.push(InstanceRaw { model: mat.to_cols_array_2d(), tint });
                }
            } else {
                creature_buckets.entry(qb).or_default().push(InstanceRaw { model: model.to_cols_array_2d(), tint });
            }
        }
        for &(slot, pose) in &self.moving.wildlife {
            let w = slot.get(&world.wild_critters, &world.flight_removals.wildlife);
            let p = pose.pos;
            let guardian = world.campaigns.visits.guarding_cat() == Some(w.id);
            let scratch = if guardian { world.campaigns.visits.cat_attack(world.sim_time) } else { None };
            let entity_mat = Mat4::from_translation(p)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(match w.kind {
                    sh_sim::CritterKind::Jacko if guardian => world.guardian_form().scale.expect("守护形态需要实体大小"),
                    sh_sim::CritterKind::ShopPet(id, _) => world.resources.get(id).scale,
                    kind => kind.render_scale(&world.resources, w.growth_left),
                }));
            let qb = w.qb_path(world);
            let hl = selection.color(SelectedTarget::WildCritter(w.id));
            if let Some(rc) = models.rigged_creature(qb) {
                let parts_b = rigged_buckets
                    .entry(qb)
                    .or_insert_with(|| (0..rc.parts.len()).map(|_| Vec::new()).collect());
                //居民开始观察后动物继续表演，非循环动作到达末帧就恢复普通待机。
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
                        rc.sample_part_matrix(entity_mat, &part.bone_name, pose.anim_time, w.moving, false)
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
        particles.collect_instances(&self.mining_cut);
        self.sky_clouds.collect_instances(
            scene_time,
            camera.target,
            world.terrain.size_y(),
            world.weather,
            &lighting,
            particles.geometry.shaded(),
        );
        particles.geometry.stage(&mut self.instance_staging);

        let mark_draws = self.mark_renderer.update(&self.device, &self.queue, map_marks);
        let ov_start = self.instance_staging.len() as u32;
        //施工中的建筑和待安装的配件共用半透明蓝图。
        for site in &world.buildings {
            if self.edited_site == Some(site.id) && site.phase == ConstructionPhase::Designing { continue; }
            if site.phase == ConstructionPhase::Completed {
                continue;
            }
            if !main_frustum.intersects_aabb(site.origin.as_vec3() - Vec3::ONE, (site.origin + site.size).as_vec3() + Vec3::ONE) { continue; }
            let target = SelectedTarget::Building(site.id);
            let tint = if site.phase == ConstructionPhase::Designing { [0.58, 0.88, 1.0, 0.55] }
                else if selection.selected == Some(target) { [0.48, 0.82, 1.0, 0.38] } else { [0.52, 0.85, 1.0, 0.25] };
            if let Some(mesh) = self.blueprint_meshes.get(&site.id) {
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
        for camp in &world.enemy_camps {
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
        for party in &world.town(world.viewer).parties {
            if let Some(fp) = party.order.target_pos() {
                let c = party.color_rgb;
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
            overlay_draws.push(InstancedDraw {
                mesh: &self.highlight_box,
                instances: ov_start..ov_end,
            });
        }
        if draft.is_some() && let Some(ref mesh) = self.draft_preview_mesh {
            let d_idx = self.instance_staging.len() as u32;
            self.instance_staging.push(InstanceRaw {
                model: Mat4::IDENTITY.to_cols_array_2d(),
                tint: [0.55, 0.90, 1.0, 0.42],
            });
            overlay_draws.push(InstancedDraw {
                mesh,
                instances: d_idx..(d_idx + 1),
            });
        }

        overlay_draws.extend(planned.append(&mut self.instance_staging));
        let selection_draws = highlighted.append(&mut self.instance_staging);
        if self.instance_staging.len() > self.instance_capacity {
            self.instance_capacity = self.instance_staging.len().next_power_of_two();
            self.instance_buffer = create_instance_buffer(&self.device, self.instance_capacity);
        }
        self.queue.write_buffer(
            &self.instance_buffer,
            0,
            bytemuck::cast_slice(&self.instance_staging),
        );

        let shadow_dc = if self.shadows_enabled { shadow_draws.len() } else { 0 };
        self.stats = RenderStats {
            visible_chunks,
            total_chunks: self.chunk_entries.len(),
            visible_citizens,
            visible_hostiles,
            draw_calls: main_draws.len() + water_draws.len() + shadow_dc + overlay_draws.len()
                + mark_draws + selection_draws.len() + usize::from(!selection_draws.is_empty()) + 1,
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("vulkan_frame_encoder"),
            });

        // Pass 1：阴影深度图（关闭阴影时完全跳过通道，零深度清空与零绘制开销）
        if self.shadows_enabled {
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
                pass.draw_indexed(0..draw.mesh.index_count, 0, draw.instances.clone());
            }
        }

        // Pass 2：主体素场景 + 粒子 + 堆场与框选高亮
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
                pass.draw_indexed(0..draw.mesh.index_count, 0, draw.instances.clone());
            }

        }
        if !water_draws.is_empty() {
            self.post.copy_depth(&mut encoder, &self.depth);
        }
        {
            //在同一颜色和深度附件上继续绘制透明物体。
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water_and_effects"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: self.post.color(), resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth_view,
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None, occlusion_query_set: None,
            });
            if !water_draws.is_empty() {
                pass.set_pipeline(&self.water_pipeline);
                pass.set_bind_group(1, self.post.water(), &[]);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in &water_draws {
                    if draw.mesh.index_count == 0 { continue; }
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..draw.mesh.index_count, 0, draw.instances.clone());
                }
            }

            if !overlay_draws.is_empty() {
                pass.set_pipeline(&self.overlay_pipeline);
                pass.set_bind_group(0, &self.frame_bind_group, &[]);
                pass.set_vertex_buffer(1, self.instance_buffer.slice(..));
                for draw in &overlay_draws {
                    pass.set_vertex_buffer(0, draw.mesh.vertex_buffer.slice(..));
                    pass.set_index_buffer(draw.mesh.index_buffer.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..draw.mesh.index_count, 0, draw.instances.clone());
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
                            store: if self.post_effects[1] { wgpu::StoreOp::Store } else { wgpu::StoreOp::Discard },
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
        self.selection_renderer.draw(&mut encoder, self.post.color(), &self.depth_view, &self.frame_bind_group, &self.instance_buffer, &selection_draws);
        self.post.draw(&self.queue, &mut encoder, &color_view, self.post_effects);

        // Pass 3：原生纯 Rust egui UI（使用原版 Stonehearth 贴图素材）
        //文字、裁剪区和绘制顶点都沿用该帧布局采用的像素密度。
        let pixels_per_point = egui_output.pixels_per_point;
        let tris = egui_ctx.tessellate(egui_output.shapes, pixels_per_point);
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [self.config.width, self.config.height],
            pixels_per_point,
        };
        self.egui_renderer
            .update_buffers(&self.device, &self.queue, &mut encoder, &tris, &screen_desc);
        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("egui_ui_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &color_view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            self.egui_renderer
                .render(&mut pass.forget_lifetime(), &tris, &screen_desc);
        }
        self.queue.submit(std::iter::once(encoder.finish()));
        for id in &egui_output.textures_delta.free {
            self.egui_renderer.free_texture(id);
        }
        let suboptimal = frame_tex.suboptimal;
        frame_tex.present();
        if suboptimal {
            self.surface.configure(&self.device, &self.config);
        }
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
    main_draws.push(InstancedDraw { mesh, instances: start..end });
    shadow_draws.push(InstancedDraw { mesh, instances: start..end });
}

fn create_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("vulkan_instance_buffer"),
        size: (capacity * std::mem::size_of::<InstanceRaw>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn build_snapped_light_vp(focus: Vec3, sun_dir: Vec3, extent: f32) -> Mat4 {
    let up = if sun_dir.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
    let light_view = Mat4::look_at_rh(focus + sun_dir * 220.0, focus, up);
    let light_proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 10.0, 480.0);
    let mut vp = light_proj * light_view;

    let half_tex = SHADOW_MAP_SIZE as f32 * 0.5;
    let origin = vp * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
    let tx = origin.x * half_tex;
    let ty = origin.y * half_tex;
    let dx = (tx.round() - tx) / half_tex;
    let dy = (ty.round() - ty) / half_tex;
    vp.w_axis.x += dx;
    vp.w_axis.y += dy;
    vp
}
