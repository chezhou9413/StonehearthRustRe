use sh_assets::i18n::ExpectText as _;
mod selection;
mod thumbnail;
mod diagnostics;
pub(crate) mod display;
mod buildings;
pub(crate) mod scene;
mod prepare;
mod decorations;
mod animation;
mod reaction;
mod rescue;
pub(crate) mod doors;
mod titan;
mod atmosphere;
mod sea;
mod wall_shadow;
mod terrain_cut;
mod layers;
use ironvoxel_render::lighting::{self as light_tiles, WallShadow};
pub(crate) use selection::EntitySelection;
use selection::{SelectionInstances, SelectionRenderer};
use crate::ui::SelectedTarget;
use std::collections::HashMap;
use ironvoxel_render::terrain::{Terrain, Views};
pub use ironvoxel_render::GpuMesh;
use ironvoxel_render::{InstancedDraw, post, scene::{DrawList, FrameUniforms, Scene, SceneOptions}};
use ironvoxel_render::camera::build_snapped_light_vp;


use glam::{IVec3, Mat4, Quat, Vec3};
use rayon::prelude::*;
use sh_assets::AssetDatabase;
use sh_sim::{
    ConstructionPhase, CropId, FarmPlotState, GameWorld, HeldTool,
    PropKind, ResourceId,
};


use crate::camera::{Frustum, OrbitCamera};
use crate::settings::GraphicsSettings;
use crate::mesh::{
    InstanceRaw, build_chunk_mesh, build_draft_mesh, has_terrain_surface,
    build_unit_box_mesh,
};
use crate::model_cache::{FARM_SOIL_LIFT, FARM_SOIL_SCALE, ModelCache};
use crate::vfx::ParticleSystem;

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
    pub fixture_ceiling: i32,
    pub mesh: Option<&'a GpuMesh>,
    pub origin: IVec3,
    pub valid: bool,
}

impl TemplateGhost<'_> {
    //按结构的切面筛掉楼上配件，保留图纸原下标用于标记冲突。
    pub(crate) fn visible_fixtures(&self) -> impl Iterator<Item = (usize, &sh_assets::building_template::BlueprintFixture)> {
        self.bp.fixtures.iter().enumerate().filter(|(_, f)| f.local_pos.y < self.fixture_ceiling)
    }
}

//任务专仓只在加载扩展并接取实物委托后请求模型。
const QUEST_CHEST: &str = "stonehearth_ace/entities/containers/quest/quest_storage.qb";

//安装预览保留未通过检查的落点，便于显示具体受阻范围。
#[derive(Clone)]
pub struct FurniturePreview {
    pub(crate) model: crate::ui_mods::placement::Model,
    pub uri: String,
    pub cell: glam::IVec3,
    pub extra: Vec<IVec3>,
    pub variants: Vec<(String, f32)>,
    pub yaw: f32,
    pub problem: Option<&'static str>,
}

impl FurniturePreview {
    //普通家具共用一种模型，混合围栏按预览顺序取各段模型。
    pub fn pieces(&self) -> impl Iterator<Item = (&str, IVec3, f32)> + '_ {
        self.cells().enumerate().map(|(i, cell)| {
            if i == 0 || self.variants.is_empty() { return (self.uri.as_str(), cell, self.yaw); }
            let (uri, yaw) = &self.variants[i - 1];
            (uri.as_str(), cell, *yaw)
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
    pub terrain: ironvoxel::profile::TerrainStats,
    pub visible_citizens: usize,
    pub visible_hostiles: usize,
    pub draw_calls: usize,
    //主线程每帧用于本地模拟、界面、网格同步和渲染提交的毫秒数。
    pub phase_ms: [f32; 4],
}


//地形、居民、物品与特效共用硬件实例化渲染器。
pub struct VulkanRenderer {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub config: wgpu::SurfaceConfiguration,
    pub gpu_name: String,
    pub(crate) diagnostics: diagnostics::Diagnostics,
    pub activity_overlays: crate::activity_overlays::ActivityOverlays,
    pub stats: RenderStats,
    graphics: GraphicsSettings,
    gpu: Scene,
    gpu_timer: Option<ironvoxel_render::timing::GpuTimer>,
    instance_staging: Vec<InstanceRaw>,
    harvest_buckets: Vec<Vec<InstanceRaw>>,
    highlighted_vines: (Option<u32>, u64, std::collections::HashSet<u32>),
    //跨帧复用点光源候选缓冲。
    light_cands: Vec<(f32, [f32; 4], [f32; 4], Option<(usize, ResourceId)>)>,
    mark_renderer: crate::map_marks::MarkRenderer,
    path_renderer: crate::map_marks::PathRenderer,
    selection_renderer: SelectionRenderer,
    pub mining_cut: crate::map_marks::MiningCut,
    pub building_cut: crate::terrain_vision::BuildingCut,
    pub(crate) scene: scene::SceneIndex,
    decorations: HashMap<u32, decorations::Plan>,
    moving: prepare::MovingObjects,
    titan: titan::TitanScene,
    terrain: Terrain,
    layers: Option<layers::LayerView>,
    released_chunks: Vec<usize>,
    cut_meshes: terrain_cut::CutMeshes,
    pub(crate) edited_site: Option<u32>,
    pub(crate) show_designs: bool,
    draft_preview_mesh: Option<GpuMesh>,
    sky_clouds: crate::clouds::SkyCloudLayer,
    highlight_box: GpuMesh,
    pub egui_renderer: egui_wgpu::Renderer,
}

impl VulkanRenderer {
    //未开工的方案只在设计器内显示。编辑副本已经绘制时不再显示原方案。
    pub(crate) fn plan_visible(&self, site: &sh_sim::ConstructionSite) -> bool {
        site.phase != ConstructionPhase::Designing || (self.show_designs && self.edited_site != Some(site.id))
    }

    //将路线插在界面背景层，保持姓名和操作面板在箭头上方。
    pub(crate) fn draw_citizen_paths(&mut self, ctx: &egui::Context, world: &GameWorld, selected: Option<crate::ui::SelectedTarget>) {
        self.path_renderer.draw_citizen_paths(ctx, world, &self.mining_cut, selected,
            &self.device, &self.queue, &self.gpu.frame_bind_group);
    }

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
        let display::Display { device, queue, surface, config, gpu_name, diagnostics, egui_renderer } = display;
        let output_format = config.format;
        let format = post::SCENE_FORMAT;
        let activity_overlays = crate::activity_overlays::ActivityOverlays::new(&device,&queue,assets,format)?;

        let load_table = |name: &str, length: usize| {
            use sh_assets::i18n as lang;
            let path = format!("stonehearth/data/horde/textures/smaa/smaa_{name}.raw");
            let bytes = assets.read_media(&path).map_err(|e| lang::trf("client.renderer.load_failed", &[format_args!("{path}"), format_args!("{e}")]))?;
            if bytes.len() != length {
                return Err(lang::trf("client.renderer.anti_servature_search_table_size", &[format_args!("{path}"), format_args!("{}", bytes.len())]));
            }
            Ok(bytes)
        };
        let options = SceneOptions { size: graphics.scene_size(config.width, config.height), shadow_size: graphics.shadow_size(), effects: graphics.into() };
        let gpu = Scene::new(&device, &queue, output_format, options, sh_sim::voxel_world::SETTLEMENT_WIDTH, Some(&load_table))?;
        let mark_renderer = crate::map_marks::MarkRenderer::new(&device, &gpu.main_layout, format);
        let path_renderer = crate::map_marks::PathRenderer::new(&device, &gpu.main_layout, output_format);
        let [width, height] = options.size;
        let selection_renderer = SelectionRenderer::new(&device, &gpu.main_layout, &gpu.shader, format, width, height);
        let highlight_box = GpuMesh::upload(&device, &build_unit_box_mesh(0.02), "highlight_box");
        Ok(Self {
            activity_overlays,
            gpu_timer: ironvoxel_render::timing::GpuTimer::new(&device),
            device,
            queue,
            surface,
            config,
            gpu_name,
            diagnostics,
            stats: RenderStats::default(),
            graphics,
            gpu,
            instance_staging: Vec::new(),
            harvest_buckets: Vec::new(),
            highlighted_vines: Default::default(),
            light_cands: Vec::with_capacity(64),
            mark_renderer,
            path_renderer,
            selection_renderer,
            mining_cut: Default::default(),
            building_cut: Default::default(),
            scene: Default::default(),
            decorations: HashMap::new(),
            moving: Default::default(),
            titan: titan::TitanScene::load(assets)?,
            terrain: Terrain::default(),
            layers: None,
            released_chunks: Vec::new(),
            cut_meshes: Default::default(),
            edited_site: None,
            show_designs: false,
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
        self.graphics = graphics;
        let size = graphics.scene_size(self.config.width, self.config.height);
        let options = SceneOptions { size, shadow_size: graphics.shadow_size(), effects: graphics.into() };
        if self.gpu.resize(&self.device, options) {
            self.selection_renderer.resize(&self.device, size[0], size[1]);
        }
    }

    //传递地形变更，取得当前镜头后再按可见区域上传网格。
    pub fn sync_dirty_chunks(&mut self, world: &mut GameWorld) {
        let _timing = sh_assets::profile::subsystem("client.renderer.topographic_grid", concat!(module_path!(), "::sync_dirty_chunks"));
        let width = world.terrain.size_x().max(world.terrain.size_z()) as usize;
        self.gpu.ensure_terrain(&self.device, width);
        //屋顶遮蔽也影响晴天室内的明暗，只上传有变化的高度区间。
        let (first, heights) = world.terrain.take_skyline();
        if !heights.is_empty() {
            self.queue.write_buffer(&self.gpu.skyline_buffer, first as u64 * 4, bytemuck::cast_slice(heights));
        }
        if self.terrain.invalidate(world.terrain.map()) {
            self.cut_meshes = Default::default();
            self.released_chunks.clear();
        } else {
            world.terrain.pack_materials(self.released_chunks.drain(..));
            self.cut_meshes.invalidate(world.terrain.dirty_chunks());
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

    //提交场景和界面，加载画面下同时检查本次取景需要的地形是否就绪。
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
        entering: bool,
        clean_frame: bool,
        egui_output: egui::FullOutput,
        egui_ctx: &egui::Context,
    ) -> Result<bool, wgpu::SurfaceError> {
        let _timing = sh_assets::profile::subsystem("client.renderer.render_submission", concat!(module_path!(), "::render_frame"));
        let frame_tex = self.ui_surface().begin(&egui_output)?;
        //反馈截图跳过工具预览、场景标记和选中效果，保留地形、特效与光照。
        let (selection, furn_preview, camp_preview, ladder_preview, party_banner_preview, template, draft) =
            if clean_frame { (EntitySelection { hovered: None, selected: None }, None, None, None, None, None, None) }
            else { (selection, furn_preview, camp_preview, ladder_preview, party_banner_preview, template, draft) };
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
        let (recoil, blast_flash) = crate::vfx::orbital::recoil(world, camera.eye_position());
        let view_proj = projection * recoil * camera.view_matrix();
        let view_frustum = Frustum::from_view_proj(view_proj);
        let shadow_frustum = need_shadow.then(|| Frustum::from_view_proj(light_vp));
        let profiling = sh_assets::profile::enabled();
        let mesh_start = profiling.then(std::time::Instant::now);
        let views = Views {
            scene: &view_frustum,
            shadow: shadow_frustum.as_ref(),
            mirror: reflect && self.graphics.mirror_enabled(),
            focus: camera.target,
            preload_radius: (camera.distance * 2.5).clamp(256.0, 512.0),
        };
        {
            let _timing = sh_assets::profile::subsystem("client.renderer.topographic_grid", concat!(module_path!(), "::terrain"));
            let palette = assets.palette(world.biome, sh_assets::palette::Season::Spring);
            if world.terrain.has_layers() {
                let id = world.terrain.map().id();
                if self.layers.as_ref().is_none_or(|l| l.world != id) {
                    self.layers = layers::LayerView::new(&world.terrain);
                }
                if let Some(layers) = &mut self.layers {
                    layers.update(&world.terrain, camera.target, camera.eye_position(), &self.device, &self.queue, view_proj,
                        need_shadow.then_some(light_vp), palette);
                }
            } else {
                self.layers = None;
            }
            self.terrain.sync(&self.device, &self.queue, world.terrain.map(), views,
                |chunk| has_terrain_surface(&world.terrain, chunk, &self.mining_cut),
                |_, chunk| build_chunk_mesh(world, chunk, palette, &self.mining_cut, false),
                |i| {
                    self.cut_meshes.release(i);
                    self.released_chunks.push(i);
                },
            );
        }
        let ready = !entering || self.terrain.view_ready(world.terrain.map(), views);
        self.sync_cut_meshes(world, assets, views);
        let mut terrain_stats = self.terrain.stats();
        if let Some(start) = mesh_start { terrain_stats.mesh_ms = start.elapsed().as_secs_f32() * 1000.0; }
        let eye = camera.eye_position();
        //以一个模型体素约占两个像素为分界，分辨率和视场角变化时自动调整。
        let pixels = projection.y_axis.y * self.gpu.depth.height() as f32 * 0.5;
        let depth = view_proj.row(3);
        let distant = |pos: Vec3, scale: f32| depth.dot(pos.extend(1.0)) > pixels * scale * 0.5;
        let (mirror_height, reflection_mix) = if reflect {
            let water = self.cut_meshes.water(self.terrain.water(), world, &self.mining_cut, &view_frustum);
            self.gpu.optics.surface(water, eye, egui_ctx.input(|i| i.stable_dt))
        } else { (-1.0, -1.0) };
        let main_frustum = view_frustum.with_mirror(mirror_height);
        let equipment = self.prepare_models(
            world, motion, assets, models, &main_frustum, shadow_frustum.as_ref(), sun_dir,
            furn_preview, template.as_ref(), draft.map_or(&[][..], |d| d.fixtures.as_slice()),
        );
        self.prepare_decorations(world, assets, models);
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
        //口焰和落点共用本帧的遮挡结果，旁观者按插值后的龙头位置绘制。
        let mut flames = Vec::new();
        for &id in world.walkers.keys() {
            let Some(m) = motion.walker_mount(world, id) else { continue };
            let Some(fire) = m.flame(world) else { continue };
            if !view_frustum.intersects_sphere(fire.origin, fire.range + fire.radius) { continue; }
            add_light(fire.origin, 5.0, [1.0, 0.31, 0.045, 1.55 * flicker], None);
            add_light(fire.origin + fire.dir * (fire.length - 0.4).max(0.0), 7.5, [1.0, 0.19, 0.03, 1.9 * flicker], None);
            flames.push((fire, m.ride_time));
        }
        for b in &world.fireballs {
            add_light(b.pos, 6.0, [1.0, 0.23, 0.035, 2.1 * flicker], None);
        }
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
            if !f.built || !f.has_fuel(&world.resources) { continue; }
            let lit = f.is_lamp_lit(is_dark, &world.terrain);
            let entry = assets.catalog.get(&f.uri);
            let workshop = particles.workshop_lights(motion, f);
            //切层时灯光和已发出的粒子跟随灯具显隐，镜头外的灯仍能照亮画面。
            if lit {
                if !self.mining_cut.entity_visible(f.cell)
                    || !self.building_cut.fixture_visible(f, entry) { continue; }
                self.scene.visible_lamps.insert(f.id);
            }
            let pos = if lit || workshop.is_some() {
                world.resources.fixture_position(&f.uri, f.pos, f.yaw)
            } else { f.pos };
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
        crate::vfx::orbital::lights(world, |pos, radius, color| add_light(pos, radius, color, None));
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
                light_walls[i] = wall_shadow::measure(world, index, id, pos);
            }
        }
        let (light_tiles, references) = light_tiles::project(&point_lights_pos[..pl_count], view_proj, projection, camera.near);
        sh_assets::profile::count("client.renderer.number_selected_points_light", pl_count);
        sh_assets::profile::count("client.renderer.number_point_light_source_partitions", light_tiles::SIDE * light_tiles::SIDE);
        sh_assets::profile::count("client.renderer.partition_light_source_references", references);
        drop(light_time);
        let night_glow = if cavern { 1.05 } else { (0.18 + lighting.night_factor * 1.05).clamp(0.0, 1.25) };
        //落雷事件同时驱动地面闪光和雷声。
        let lightning = if cavern || hidden_weather { 0.0 } else { particles.lightning };
        let snow_cover = if !cavern && !hidden_weather && vision.mode == crate::terrain_vision::TerrainMode::Normal
            && vision.building == crate::terrain_vision::BuildingVision::Normal {
            world.snow_amount()
        } else { 0.0 };
        let (sight_step, sight_blend) = self.scene.atmosphere.sight(world, &self.queue, &self.gpu.sight_texture);
        let mut frame_u = FrameUniforms {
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
            point_light_meta: [pl_count as f32, night_glow, lightning.max(blast_flash), cloud_shadow],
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
            grid_instance: if !clean_frame && map_marks.voxel_grid { u32::MAX } else { 0 },
            tile_scale: [light_tiles::SIDE as f32 / self.gpu.depth.width() as f32, light_tiles::SIDE as f32 / self.gpu.depth.height() as f32],
            light_tiles,
            effects: [fog as u32, shafts as u32, self.graphics.enhanced_lighting as u32],
            reflection_mix,
            ..FrameUniforms::camera(view_proj, projection, eye, mirror_height)
        };

        self.instance_staging.clear();
        let terrain_tint = if clean_frame || !self.show_designs { 1.0 }
            else if !world.ace_enabled() { 0.84 }
            else if self.graphics.enable_building_filter { 0.72 } else { 1.0 };
        self.instance_staging.push(InstanceRaw {
            model: Mat4::IDENTITY.to_cols_array_2d(),
            tint: [terrain_tint, terrain_tint, terrain_tint, 0.0],
        });

        let mut main_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut water_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(64);
        let mut translucent_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(64);
        let mut shadow_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(512);
        let mut overlay_draws: Vec<InstancedDraw<'_>> = Vec::with_capacity(16);
        let mut highlighted = SelectionInstances::default();
        let mut planned = SelectionInstances::default();

        //按网格的真实边界裁剪地形和水面，水面不投射实心阴影。
        let mut visible_chunks = 0usize;
        if let Some(layers) = &self.layers {
            let layer = layers.mesh.draws(IVec3::ZERO, &mut self.instance_staging, &mut shadow_draws);
            visible_chunks += layer.len();
            main_draws.extend(layer);
        }
        let base = |i: usize| self.mining_cut.uses_base(world.terrain.chunks()[i].coord.y);
        for mesh in self.terrain.solids().iter().filter_map(|(&i, mesh)| base(i).then_some(mesh)).chain(self.cut_meshes.solids()) {
            if main_frustum.intersects_aabb(mesh.model_min, mesh.model_max) {
                visible_chunks += 1;
                main_draws.push(InstancedDraw::new(mesh, 0..1));
            }
            if shadow_frustum.as_ref().is_some_and(|s| s.intersects_aabb(mesh.model_min, mesh.model_max)) {
                shadow_draws.push(InstancedDraw::new(mesh, 0..1));
            }
        }
        for mesh in self.cut_meshes.water(self.terrain.water(), world, &self.mining_cut, &view_frustum) {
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
        if let Some((pi, pos)) = party_banner_preview
            && let Some(party) = world.town(world.viewer).parties.get(pi as usize) {
            let mat = Mat4::from_translation(pos) * Mat4::from_scale(Vec3::splat(0.11));
            let rgb = party.color_rgb;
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
        let batch_count = models.harvest_batch_count();
        harvest_buckets.resize_with(batch_count * 2, Vec::new);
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
            let far = distant(node.pos, node.scale) && models.distant_tree(b_idx).is_some();
            harvest_buckets[if far { batch_count + b_idx } else { b_idx }].push(InstanceRaw {
                model: model.to_cols_array_2d(),
                tint,
            });
            let highlight = vine.filter(|_| self.highlighted_vines.2.contains(&node.id)).unwrap_or(node.id);
            if let Some(color) = selection.item_color(SelectedTarget::HarvestNode(highlight), tint)
                && let Some(mesh) = models.harvest_batch_mesh(b_idx) {
                highlighted.push(mesh, *model, color);
            }
        }
        for (i, instances) in harvest_buckets.iter().enumerate() {
            if instances.is_empty() { continue; }
            let Some(mesh) = (if i < batch_count { models.harvest_batch_mesh(i) }
                else { models.distant_tree(i - batch_count) }) else { continue };
            push_bucket(&mut self.instance_staging, instances, mesh, &mut main_draws, &mut shadow_draws);
        }

        //合并田垄、沟渠和作物的绘制批次。
        let mut soil_buckets: [[Vec<InstanceRaw>; 2]; 2] = Default::default();
        let mut fertilizer_buckets: HashMap<usize, Vec<InstanceRaw>> = HashMap::new();
        let mut crop_buckets: HashMap<(CropId, u8, bool), Vec<InstanceRaw>> = HashMap::new();

        for &index in &self.scene.plots.visible {
            let plot = &world.farm_plots[index];
            let p = plot.world_center();
            if plot.state == FarmPlotState::Untilled { continue; }
            let furrow = plot.state == FarmPlotState::TilledFurrow;
            let far = distant(p, FARM_SOIL_SCALE);
            let bucket = &mut soil_buckets[furrow as usize][far as usize];
            let dirt_mat = Mat4::from_translation(p + Vec3::Y * FARM_SOIL_LIFT)
                * Mat4::from_scale(Vec3::splat(FARM_SOIL_SCALE));
            if let Some(color) = selection.color(SelectedTarget::FarmZone(plot.zone_id)) {
                let soil = if furrow { &models.farm_furrow_dirt } else { &models.farm_plantable_dirt };
                highlighted.push(soil.mesh(far), dirt_mat, color);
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
            let scale = world.crops.get(crop).model_scale * scale;
            let crop_mat = Mat4::from_translation(p + Vec3::Y * models.crop_model(crop).origin_y)
                * Mat4::from_rotation_y(yaw)
                * Mat4::from_scale(Vec3::splat(scale));
            crop_buckets.entry((crop, stage, distant(p, scale))).or_default().push(InstanceRaw {
                model: crop_mat.to_cols_array_2d(),
                tint: vision.probe.tint(plot.cell, [1.0, 1.0, 1.0, 0.0]),
            });
        }
        for (model, buckets) in [&models.farm_plantable_dirt, &models.farm_furrow_dirt].into_iter().zip(&soil_buckets) {
            for (bucket, far) in buckets.iter().zip([false, true]) {
                push_bucket(&mut self.instance_staging, bucket, model.mesh(far), &mut main_draws, &mut shadow_draws);
            }
        }
        for (mesh, bucket) in fertilizer_buckets {
            push_bucket(&mut self.instance_staging, &bucket, &models.fertilizer_meshes[mesh], &mut main_draws, &mut shadow_draws);
        }
        for ((crop, stage, far), bucket) in crop_buckets {
            push_bucket(
                &mut self.instance_staging,
                &bucket,
                models.crop_model(crop).stage(stage, far),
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
                let Some(trap) = f.fishery() else { continue };
                if trap.installed && !f.reserved_by.and_then(|id| world.citizens.by_id(id))
                    .is_some_and(|c| c.anim_state == sh_sim::AnimState::FishWait) { continue; }
                let rule = &world.resources.activities.fishing[&f.uri];
                let ready = trap.due.is_some_and(|n| n <= world.tick_count);
                let tint = vision.probe.tint(f.cell, [1.0, 1.0, 1.0, 0.0]);
                let rotation = Quat::from_rotation_y(f.yaw);
                let basket = trap.water.as_vec3() + Vec3::new(0.5, if ready { 0.9 } else { 0.3 }, 0.5);
                let positions = if trap.installed { [basket, f.pos] } else { [f.pos, basket] };
                for (qb, pos) in rule.models.iter().zip(positions) {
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
                    let pos = origin + axis * Vec3::from_array(loc.offset);
                    for (k, part) in stage.parts.iter().enumerate() {
                        if stage.random && k != (f.id as usize + n) % stage.parts.len() { continue; }
                        let Some(mesh) = models.equipment_mesh(&part.model, ModelCache::PLANTER_PART) else { continue };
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
            if built && variant.is_none() && let Some(plan) = self.decorations.get(&id) {
                plan.draw(mat, models, tint, scene_time, &mut self.instance_staging, &mut main_draws);
            }
            if built && variant.is_none() && let Some((open, start)) = self.scene.doors.by_id.get(&id).and_then(|door| door.action)
                && let Some(model) = models.door_models.get(uri)
                && let Some(pose) = model.pose(open, scene_time - start)
            {
                for part in &model.parts {
                    let transform = mat * pose(&part.bone_name);
                    if let Some(color) = highlight { highlighted.push_pair(&part.mesh, part.translucent.as_ref(), transform, color); }
                    let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket_split(&mut self.instance_staging, &[raw], &part.mesh, part.translucent.as_ref(),
                        &mut main_draws, &mut translucent_draws, &mut shadow_draws);
                }
                continue;
            }
            if built && variant.is_none() && let Some((f, kind)) = gizmo && let Some(model) = models.gizmo_models.get(&kind) {
                model.visit(models, f, mat, scene_time, |mesh, clear, transform| {
                    if let Some(color) = highlight { highlighted.push_pair(mesh, clear, transform, color); }
                    let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                    push_bucket_split(&mut self.instance_staging, &[raw], mesh, clear,
                        &mut main_draws, &mut translucent_draws, &mut shadow_draws);
                });
                continue;
            }
            if built && variant.is_none() && let Some(device) = models.workshop_models.get(uri) {
                let work = motion.bench(id).map(|b| b.age);
                if device.moving(work.is_some()) {
                    for part in &device.parts {
                        let transform = mat * device.transform(&part.bone_name, work, scene_time);
                        if let Some(color) = highlight { highlighted.push_pair(&part.mesh, part.translucent.as_ref(), transform, color); }
                        let raw = InstanceRaw { model: transform.to_cols_array_2d(), tint };
                        push_bucket_split(&mut self.instance_staging, &[raw], &part.mesh, part.translucent.as_ref(),
                            &mut main_draws, &mut translucent_draws, &mut shadow_draws);
                    }
                    continue;
                }
            }
            let uri = variant.unwrap_or(uri);
            let clear_mesh = models.entity_translucent_mesh(uri);
            if let Some(color) = highlight && let Some(mesh) = models.entity_mesh(uri) {
                highlighted.push_pair(mesh, clear_mesh, mat, color);
            }
            if !built {
                if let Some(mesh) = models.entity_mesh(uri) { planned.push_pair(mesh, clear_mesh, mat, tint); }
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
        //设计中的实体写入场景深度，门窗与家具不会透过外墙叠在一起。
        let mut designed = SelectionInstances::default();
        let plan_tint = [0.88, 0.87, 0.84, 0.0];
        let design_tint = |uri: &str| {
            if world.resources.find(uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref())
                .is_some_and(|spec| spec.door.is_some()) { [1.05, 0.86, 0.54, 0.0] }
            else { plan_tint }
        };
        let mut blueprint = None;
        if let Some(template) = template {
            let tint = if template.valid { plan_tint } else { [1.5, 0.28, 0.22, 0.0] };
            if let Some(mesh) = template.mesh {
                blueprint = Some((mesh, Mat4::from_translation(template.origin.as_vec3()), tint));
            }
            for (index, fx) in template.visible_fixtures() {
                let pos = (template.origin + fx.local_pos).as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if let Some(mesh) = models.entity_mesh(&fx.uri) {
                    let mat = planned_transform(&fx.uri, pos, (fx.rotation_deg as f32).to_radians());
                    designed.push_pair(mesh, models.entity_translucent_mesh(&fx.uri), mat,
                        if template.bp.meta.fixture_conflicts.binary_search(&index).is_ok() { [2.4, 0.09, 0.06, 0.0] }
                        else if template.valid { design_tint(&fx.uri) } else { tint });
                }
            }
        }
        if let Some(draft) = draft {
            let ceiling = if draft.fixtures.is_empty() { i32::MAX } else { draft.ceiling() };
            for (index, fixture) in draft.fixtures.iter().enumerate() {
                if !draft.visible_fixture(fixture, ceiling) { continue; }
                let pos = fixture.local_pos.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                if !main_frustum.intersects_sphere(pos, 3.0) { continue; }
                let mat = planned_transform(&fixture.uri, pos, (fixture.rotation_deg as f32).to_radians());
                if let Some(mesh) = models.entity_mesh(&fixture.uri) {
                    let tint = if draft.fixture_conflicts.as_ref().is_some_and(|set| set.contains(&index)) {
                        [2.4, 0.09, 0.06, 0.0]
                    } else { design_tint(&fixture.uri) };
                    designed.push_pair(mesh, models.entity_translucent_mesh(&fixture.uri), mat, tint);
                }
            }
        }
        if let Some(prev) = furn_preview {
            let color = if prev.problem.is_some() { [1.0, 0.23, 0.16, 0.68] } else { [0.35, 0.92, 1.0, 0.55] };
            for (uri, cell, yaw) in prev.pieces() {
                use crate::ui_mods::placement::Model;
                let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                let (mesh, scale) = match prev.model {
                    Model::Fixture => (models.entity_mesh(uri), 1.0),
                    Model::Landmark => (models.landmark_mesh(uri), 1.0),
                    Model::Item(kind) => (models.loaded_resource_mesh(kind), world.resources.get(kind).iconic_scale),
                    Model::Qb(s) => (models.entity_mesh(uri), s),
                };
                let Some(mesh) = mesh else { continue };
                if !matches!(prev.model, Model::Fixture) {
                    let transform = Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(scale));
                    planned.push(mesh, transform, color);
                    continue;
                }
                let tint = if world.resources.find(uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref())
                    .is_some_and(|spec| spec.door.is_some()) && prev.problem.is_none() { [1.4, 1.08, 0.55, 0.90] } else { color };
                planned.push_pair(mesh, models.entity_translucent_mesh(uri), planned_transform(uri, pos, yaw), tint);
            }
        }
        for (uri, slot) in furn_buckets {
            if let Some(mesh) = models.entity_mesh(uri) {
                push_bucket_split(&mut self.instance_staging, &batches[slot], mesh,
                    models.entity_translucent_mesh(uri), &mut main_draws, &mut translucent_draws, &mut shadow_draws);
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
            if let Some(color) = color && let Some(mesh) = models.loaded_resource_mesh(item.kind) {
                highlighted.push(mesh, model, color);
            }
            push_res_instance(
                item.kind,
                InstanceRaw {
                    model: model.to_cols_array_2d(),
                    tint: vision.probe.tint(item.cell, [1.0, 1.0, 1.0, 0.0]),
                },
            );
        }

        //将物品底面中心落在货位上，跟随容器转向、光照和选中轮廓。
        for &(index, kind, slot) in &self.moving.storage_items {
            let Some(mesh) = models.loaded_resource_mesh(kind) else { continue };
            let f = &world.furniture[index];
            let center = ((mesh.model_min + mesh.model_max) * 0.5).with_y(mesh.model_min.y);
            let scale = world.resources.get(kind).iconic_scale / 0.1;
            let model = slot * Mat4::from_scale(Vec3::splat(scale)) * Mat4::from_translation(-center);
            let tint = vision.probe.tint(f.cell, [1.0, 1.0, 1.0, 0.0]);
            if let Some(color) = selection.item_color(SelectedTarget::Furniture(f.id), tint) {
                highlighted.push(mesh, model, color);
            }
            push_res_instance(kind, InstanceRaw { model: model.to_cols_array_2d(), tint });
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
        buckets.resize_with(models.body.meshes.len(), Default::default);
        let mut push_body = |id: usize, instance: InstanceRaw, main: bool, shadow: bool| {
            if buckets[id].push(instance, main, shadow) { active_bodies.push(id); }
        };
        let mut tool_buckets: [Vec<InstanceRaw>; HeldTool::COUNT] = std::array::from_fn(|_| Vec::new());


        //单份餐食和其他按路径加载的实体共用模型缓存与绘制批次。
        let mut equip_buckets: HashMap<(&str, u8), Vec<InstanceRaw>> = HashMap::new();
        struct PreparedCitizen<'a> {
            root: Mat4,
            reused: bool,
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

            //回应玩家和被救起会在预加载后切换姿态，只有这些角色需要重选手持装备。
            let adjusted;
            let parts = if reaction.is_some() || citizen.rescue_reserved_by.is_some() {
                adjusted = crate::citizen_models::equipment_parts(world, citizen, rig_kind, pose.anim_state, carry.is_some())
                    .collect::<Vec<_>>();
                adjusted.as_slice()
            } else { &equipment[visible.equipment.clone()] };
            let mut equips = Vec::with_capacity(parts.len());
            for &(qb, mode, bone) in parts {
                if models.equipment_mesh(qb, mode).is_some() {
                    let transform = if bone == "pavise" {
                        Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
                            * Mat4::from_translation(Vec3::Z * 0.65) * Mat4::from_scale(Vec3::splat(0.12))
                    } else { attachment(bone) };
                    equips.push((qb, mode, transform));
                }
            }
            //配方定义的工具和静态职业工具不能同时出现在同一只手中。
            let grinding = citizen.held_tool == Some(HeldTool::Pestle) && parts.iter().any(|p| p.2 == "offHand");
            let mut use_held_tool = work.is_none() && reaction.is_none() && !grinding;
            if let Some((action, age)) = work {
                let mut main_hand = false;
                for (qb, bone) in crate::citizen_models::work_parts(world, citizen, action, age) {
                    main_hand |= bone == "mainHand";
                    if grinding && matches!(bone, "mainHand" | "offHand") { continue; }
                    if models.equipment_mesh(qb, 0).is_some() {
                        equips.push((qb, 0, attachment(bone)));
                    }
                }
                use_held_tool = !grinding && !main_hand && action.attachments.iter().any(|a|
                    matches!(a.tool, sh_assets::vanilla::recipes::work::Tool::MainHand));
            }
            let tool = citizen.held_tool.filter(|t| use_held_tool && citizen.kit_tool(world, *t).is_none())
                .filter(|t| models.tool_meshes[*t as usize].is_some())
                .map(|tool| (tool, attachment("mainHand")));
            //凿刻和研磨都有独立的副手工具，跟随副手骨骼运动。
            let offhand = match citizen.held_tool.filter(|_| work.is_none() && reaction.is_none() && !grinding) {
                Some(HeldTool::MasonHammer) => Some(HeldTool::Chisel),
                Some(HeldTool::Pestle) => Some(HeldTool::Mortar),
                _ => None,
            }.map(|item| (item, attachment("offHand")));
            PreparedCitizen {
                root: entity_mat,
                reused,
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
        for ((prep, body), citizen) in prepared.into_iter().zip(matrices.iter()).zip(visible) {
            //动态实例的材质不使用自发光通道，标记浸水角色供镜像通道剔除。
            let p = citizen.pose.pos.floor().as_ivec3();
            let wet = citizen.pose.swimming || world.terrain.get(p.x, p.y, p.z).is_water();
            let tint = [1.0, 1.0, 1.0, if wet { 2.0 } else { 0.0 }];
            reused += usize::from(prep.reused);
            if citizen.main {
                visible_citizens += 1;
            }
            let tpl = &models.citizen_templates[prep.tpl_idx];
            if let Some(r) = prep.pat
                && let Some(hand) = reaction::pat(r, camera, models, tpl, prep.root, &body.parts)
            {
                push_bucket(&mut self.instance_staging, &hand, &self.highlight_box, &mut main_draws, &mut shadow_draws);
            }
            //被举起的角色随挂点移动，原站位不能代表最终的投影位置。
            let attached = citizen.grabbed.is_some();
            let far = prep.highlight.is_none() && !attached && distant(citizen.pose.pos, tpl.render_scale);
            for (part, &local) in tpl.parts.iter().zip(&body.parts) {
                let mat = prep.root * local;
                if let Some(color) = prep.highlight {
                    highlighted.push(&models.body.meshes[part.mesh], mat, color);
                }
                let mesh = if far { models.body.distant[part.mesh] } else { part.mesh };
                push_body(mesh, InstanceRaw {
                    model: mat.to_cols_array_2d(),
                    tint,
                }, citizen.main || attached, citizen.shadow || (attached && need_shadow));
            }
            for (qb, mode, emat) in prep.equips {
                if let Some(color) = prep.highlight && let Some(mesh) = models.equipment_mesh(qb, mode) {
                    highlighted.push(mesh, emat, color);
                }
                equip_buckets.entry((qb, mode)).or_default().push(InstanceRaw {
                    model: emat.to_cols_array_2d(),
                    tint,
                });
            }
            if let Some((res_id, serving, carry_mat)) = prep.carry {
                let instance = InstanceRaw { model: carry_mat.to_cols_array_2d(), tint };
                if let Some(qb) = serving {
                    if let Some(color) = prep.highlight && let Some(mesh) = models.entity_mesh(qb) {
                        highlighted.push(mesh, carry_mat, color);
                    }
                    creature_buckets.entry(qb).or_default().push(instance);
                } else {
                    if let Some(color) = prep.highlight && let Some(mesh) = models.loaded_resource_mesh(res_id) {
                        highlighted.push(mesh, carry_mat, color);
                    }
                    push_res_instance(res_id, instance);
                }
            }
            for (tool, hand_mat) in prep.tools.into_iter().flatten() {
                if let Some(color) = prep.highlight && let Some(mesh) = &models.tool_meshes[tool as usize] {
                    highlighted.push(mesh, hand_mat, color);
                }
                tool_buckets[tool as usize].push(InstanceRaw {
                    model: hand_mat.to_cols_array_2d(),
                    tint,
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
                }, true, need_shadow);
            }
        }

        //每城只显示一只伙伴，骑乘和盘旋共用骨架与描边。
        if let Some(rig) = &models.mounts[world.mount_slot() as usize] {
            let time = egui_ctx.input(|i| i.time as f32);
            let scale = world.mount_spec().unwrap().scale;
            for player in &world.players {
                let id = player.player_id as usize;
                let Some(m) = motion.companion(world, player) else { continue };
                if !self.mining_cut.entity_visible(m.pos.floor().as_ivec3())
                    || !main_frustum.intersects_sphere(m.pos, 14.0) { continue; }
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
                    let root = crate::motion::rider_root(m, world.mount_spec().unwrap())
                        * Mat4::from_scale(Vec3::splat(tpl.render_scale));
                    for part in &tpl.parts {
                        push_body(part.mesh, InstanceRaw {
                            model: (root * bones(&part.bone_name)).to_cols_array_2d(),
                            tint: [1.0, 0.98, 0.92, 0.0],
                        }, true, need_shadow);
                    }
                }
            }
        }

        //漫步幽灵复用居民骨架和半透明通道，按玩家旗色染色，不写深度或投影。
        for (player, pose) in motion.ghosts(world) {
            if !self.mining_cut.entity_visible(pose.pos.floor().as_ivec3())
                || !main_frustum.intersects_sphere(pose.pos + Vec3::Y, 1.8) { continue; }
            let tpl = &models.citizen_templates[player.player_id as usize % sh_sim::APPEARANCE_PRESETS.len()];
            let root = if let Some(m) = motion.walker_mount(world, player.player_id).filter(|m| m.ridden) {
                crate::motion::rider_root(m, world.mount_spec().unwrap())
            } else {
                Mat4::from_translation(pose.pos) * Mat4::from_rotation_y(pose.yaw)
            };
            let transform = root * Mat4::from_scale(Vec3::splat(tpl.render_scale));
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
        //让同轮廓的发色、肤色和服装变体在实例缓冲中相邻，保留各自的主画面颜色。
        if need_shadow { active_bodies.sort_unstable_by_key(|&id| models.body.shadow_mesh[id]); }
        for &id in active_bodies.iter() {
            let silhouette = &models.body.meshes[models.body.shadow_mesh[id]];
            buckets[id].submit(&mut self.instance_staging, &models.body.meshes[id], silhouette, &mut main_draws, &mut shadow_draws);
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
                    if let Some(wmesh) = models.equipment_mesh(wqb, 0) {
                        let wmat = sample(bone);
                        if let Some(color) = hl {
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
            let Some(mesh) = models.loaded_resource_mesh(*rid) else { continue };
            push_bucket(
                &mut self.instance_staging,
                &res_buckets[rid.0 as usize],
                mesh,
                &mut main_draws,
                &mut shadow_draws,
            );
        }
        for (bucket, mesh) in tool_buckets.iter().zip(&models.tool_meshes) {
            if let Some(mesh) = mesh {
                push_bucket(&mut self.instance_staging, bucket, mesh, &mut main_draws, &mut shadow_draws);
            }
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
        //有骨架的生物按部件合批，静态模型只提交一次，选中轮廓复用相同变换。
        let natural = [1.0, 1.0, 1.0, 0.0];
        let mut draw = |qb, model: Mat4, tint, highlight, pose| {
            let pose: Option<crate::creature_models::CreaturePose<'_>> = pose;
            if let Some(pose) = pose {
                let batches = rigged_buckets.entry(qb)
                    .or_insert_with(|| (0..pose.rig.parts.len()).map(|_| Vec::new()).collect());
                for (part, batch) in pose.rig.parts.iter().zip(batches) {
                    let mat = pose.matrix(model, &part.bone_name);
                    if let Some(color) = highlight { highlighted.push(&part.mesh, mat, color); }
                    batch.push(InstanceRaw { model: mat.to_cols_array_2d(), tint });
                }
            } else {
                if let Some(color) = highlight && let Some(mesh) = models.entity_mesh(qb) {
                    highlighted.push(mesh, model, color);
                }
                creature_buckets.entry(qb).or_default().push(InstanceRaw { model: model.to_cols_array_2d(), tint });
            }
        };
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
                let action = asleep.then_some((&spec.sleep, scene_time + yaw, true));
                draw(wolf.qb_path(), transform, natural, None, Some(rc.pose(scene_time, true, false, action)));
            }
        }
        //选中队伍或个人时，标出点名的猎物和正在进攻的构件。
        let selected_order = match selection.selected {
            Some(SelectedTarget::Party(index)) => world.town(world.viewer).parties.get(index as usize).map(|p| (p.order, p.target_id)),
            Some(SelectedTarget::Citizen(id)) => world.citizens.by_id(id).filter(|c| c.owner == world.viewer)
                .map(|c| world.current_order(c)),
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
                let locked = matches!(selected_order, Some((sh_sim::PartyOrder::Siege { camp: id, part, .. }, _))
                    if id == camp.id && part.is_none_or(|p| p == index) && camp.attackable_piece(&assets.vanilla, index));
                let color = selection.color(SelectedTarget::EnemyCampPiece(camp.id, index))
                    .or_else(|| locked.then_some([1.0, 0.32, 0.12, 1.0]));
                draw(prop.qb_path.as_str(), mat, tint, color, None);
            }
        }
        //模型和挂点共用插值姿态，纯效果实体不绘制同名的占位模型。
        for proj in motion.flights.iter().filter(|p| p.ended_ago.is_none()) {
            let Some(mesh) = models.flights[&proj.kind].mesh.as_deref() else { continue; };
            let (p, rotation) = (proj.pos, proj.rotation);
            if !self.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
            draw(mesh, Mat4::from_rotation_translation(rotation, p), natural, None, None);
        }
        //模型枢轴在箭尾、箭身沿飞行方向伸出，所以要沿反方向回拉，只让箭头尖埋进地里。
        for stuck in &motion.stuck {
            let Some(visual) = models.flights.get(&stuck.kind) else { continue; };
            let Some(mesh) = visual.mesh.as_deref() else { continue; };
            if stuck.planted_at > scene_time || !world.terrain_visible(stuck.pos)
                || !self.mining_cut.entity_visible(stuck.pos.floor().as_ivec3()) { continue; }
            let dir = stuck.rotation * Vec3::Z;
            let embed = if dir.y < 0.0 { (stuck.embed / -dir.y).min(visual.reach * 0.5) } else { 0.0 };
            let at = stuck.pos - dir * (visual.reach - embed).max(0.0);
            draw(mesh, Mat4::from_rotation_translation(stuck.rotation, at), natural, None, None);
        }
        //猎夹和饲料堆共用地面定位与主视野、阴影可见性判断。
        let ground_point = |cell: IVec3| {
            if !self.mining_cut.entity_visible(cell) { return None; }
            let p = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            (main_frustum.intersects_sphere(p, 1.8)
                || shadow_frustum.as_ref().is_some_and(|s| s.intersects_sphere(p, 1.8))).then_some(p)
        };
        //触发后的猎夹保留实际猎物，空夹仅切换模型。
        for tz in &world.trapping_zones {
            let tz_hl = selection.color(SelectedTarget::TrappingZone(tz.id));
            for tr in &tz.traps {
                let Some(p) = ground_point(tr.cell) else { continue };
                let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(0.10));
                draw(world.trapping_model(tr.armed), mat, natural, tz_hl, None);
                let Some(animal) = tr.caught else { continue };
                let qb = animal.kind.wild_model(world);
                let (yaw, time) = animal.struggle_pose(world, scene_time);
                let scale = animal.kind.render_scale(&world.resources, 0.0);
                let base = Mat4::from_translation(p) * Mat4::from_rotation_y(yaw) * Mat4::from_scale(Vec3::splat(scale));
                let pose = models.rigged_creature(qb).map(|rc| {
                    let action = rc.pet_actions.get("idle_look_around").map(|(clip, looping)| (clip, time, *looping));
                    rc.pose(time, false, false, action)
                });
                draw(qb, base, natural, tz_hl, pose);
            }
        }
        //投喂后使用散落饲料的地面模型，吃完最后一份时随牧场状态消失。
        for (zone, feed) in world.pasture_zones.iter().flat_map(|zone| zone.feed_piles.iter().map(move |f| (zone, f))) {
            let Some(p) = ground_point(feed.cell) else { continue };
            let Some(def) = zone.definition(&world.resources) else { continue };
            let qb = feed.food(def).model.as_str();
            let mat = Mat4::from_translation(p) * Mat4::from_scale(Vec3::splat(0.10));
            draw(qb, mat, natural, selection.color(SelectedTarget::PastureZone(zone.id)), None);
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
            let animation = models.rigged_creature(qb).map(|rc| {
                let clip = if let Some(action) = visitor.celebration {
                    Some((&action.animation, time * action.speed, !visitor.gesturing))
                } else {
                    visitor.action.map(|state| {
                        let (clip, looping, _) = models.anim_for_state(crate::model_cache::CitizenRigKind::HumanMale, state);
                        (clip, time, looping)
                    })
                };
                rc.pose(time, visitor.moving, visitor.gesturing, clip)
            });
            draw(qb, model, natural, highlight, animation);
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
            let locked = world.town(world.viewer).orders.marked_prey.contains(&w.id)
                || matches!(selected_order, Some((sh_sim::PartyOrder::Hunt(_), Some(id))) if id == w.id);
            let hl = selection.color(SelectedTarget::WildCritter(w.id))
                .or_else(|| locked.then_some([1.0, 0.32, 0.12, 1.0]));
            let animation = models.rigged_creature(qb).map(|rc| {
                let gasping = matches!(w.kind, sh_sim::CritterKind::Aquatic { dry, .. } if dry > 0);
                let action = if guardian {
                    scratch.and_then(|state| rc.melee.get(&state)).map(|clip| (clip, pose.anim_time, false))
                } else {
                    w.pet_combat().and_then(|p| p.attack_anim.as_ref()).and_then(|a| {
                        let clip = rc.melee.get(&a.state).or(rc.anim_attack.as_ref())?;
                        let age = (1.0 - a.remaining / a.duration).clamp(0.0, 1.0);
                        Some((clip, age * clip.duration_sec(), false))
                    }).or_else(|| rc.summon_clip(w, world, pose.anim_time)).or_else(|| {
                        let name = w.lure_animation().or_else(|| w.pet.and_then(|pet| pet.animation()));
                        rc.pet_clip(name, pose.anim_time, false)
                    })
                };
                rc.pose(pose.anim_time, pose.anim_state == sh_sim::AnimState::Walk, gasping, action)
            });
            draw(qb, entity_mat, natural, hl, animation);
        }
        for &(index, pose) in &self.moving.livestock {
            let l = &world.livestock[index];
            let stage = l.stage(&world.resources);
            let entity_mat = Mat4::from_translation(pose.pos)
                * Mat4::from_rotation_y(pose.yaw)
                * Mat4::from_scale(Vec3::splat(stage.scale));
            let qb = stage.model(l.id, l.renewal_left > 0.0, world.biome);
            let hl = selection.color(SelectedTarget::Livestock(l.id));
            let animation = models.rigged_creature(qb).map(|rc| {
                let action = rc.pet_clip(l.animation(), pose.anim_time, l.eating());
                rc.pose(pose.anim_time, l.moving, false, action)
            });
            draw(qb, entity_mat, natural, hl, animation);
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
        particles.collect_instances(&self.mining_cut, &self.scene.visible_lamps, &flames, world);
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
            sea::collect(world, motion, &view_frustum, egui_ctx.input(|i| i.time as f32), particles.geometry.shaded());
        }
        particles.orbital(world, models, &view_frustum, &mut self.instance_staging, &mut main_draws);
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
        //后续实例都是贴地标记、设计稿和施工预览，统一在裁剪空间与实体表面分层。
        frame_u.preview_start = ov_start;
        //保留施工进度的半透明标记，已保存的设计与编辑中的草图共用实体材质。
        for site in world.unfinished_buildings() {
            if !self.plan_visible(site) { continue; }
            if !main_frustum.intersects_aabb(site.origin.as_vec3() - Vec3::ONE, (site.origin + site.size).as_vec3() + Vec3::ONE) { continue; }
            let target = SelectedTarget::Building(site.id);
            let designing = site.phase == ConstructionPhase::Designing;
            let tint = if designing { plan_tint }
                else if selection.selected == Some(target) { [0.48, 0.82, 1.0, 0.38] } else { [0.52, 0.85, 1.0, 0.25] };
            for mesh in self.scene.buildings.planned(site.id) {
                if designing { designed.push(mesh, Mat4::IDENTITY, tint); }
                else { planned.push(mesh, Mat4::IDENTITY, tint); }
                if let Some(color) = selection.color(target) { highlighted.push_preview(mesh, Mat4::IDENTITY, color); }
            }
            for fx in site.fixtures.iter().filter(|f| !f.placed && self.mining_cut.entity_visible(f.cell)) {
                let entry = assets.catalog.get(&fx.uri);
                if !self.building_cut.planned_fixture_visible(site.id, fx.cell, entry) { continue; }
                if let Some(mesh) = models.entity_mesh(&fx.uri) {
                    let pos = fx.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                    let mat = planned_transform(&fx.uri, pos, fx.yaw);
                    let extra = models.entity_translucent_mesh(&fx.uri);
                    let fixture_tint = if fx.delivered_to_site() { [0.54, 0.96, 0.67, 0.46] } else { tint };
                    if designing { designed.push_pair(mesh, extra, mat, design_tint(&fx.uri)); }
                    else { planned.push_pair(mesh, extra, mat, fixture_tint); }
                    if let Some(color) = selection.color(target) {
                        highlighted.push_preview(mesh, mat, color);
                        if let Some(extra) = extra { highlighted.push_preview(extra, mat, color); }
                    }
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
            blueprint = Some((mesh, Mat4::IDENTITY, plan_tint));
        }
        //仅给当前蓝图的体素表面描线，家具、标记和其他工地沿用原来的着色。
        if let Some((mesh, model, tint)) = blueprint {
            let index = self.instance_staging.len() as u32;
            if map_marks.voxel_grid { frame_u.grid_instance = index; }
            self.instance_staging.push(InstanceRaw { model: model.to_cols_array_2d(), tint });
            main_draws.push(InstancedDraw::new(mesh, index..index + 1));
        }

        main_draws.extend(designed.append(&mut self.instance_staging));
        overlay_draws.extend(planned.append(&mut self.instance_staging));
        let selection_clip = highlighted.scissor(view_proj, self.gpu.depth.width(), self.gpu.depth.height());
        let selection_draws = if selection_clip.is_some() {
            highlighted.append(&mut self.instance_staging)
        } else { Vec::new() };
        let upload_time = sh_assets::profile::system("client.renderer.upload_scene_examples");
        self.gpu.upload(&self.device, &self.queue, &frame_u, &self.instance_staging);
        drop(upload_time);

        let shadow_dc = if need_shadow { shadow_draws.len() } else { 0 };
        let reflection_source = reflect && !water_draws.is_empty();
        self.stats = RenderStats {
            visible_chunks,
            total_chunks: world.terrain.chunks().len(),
            terrain: terrain_stats,
            visible_citizens,
            visible_hostiles,
            draw_calls: main_draws.len() + water_draws.len() + translucent_draws.len() + shadow_dc + overlay_draws.len()
                + mark_draws + selection_draws.len() + usize::from(!selection_draws.is_empty()) + 1
                + usize::from(reflection_source) + 2 * usize::from(volume),
            phase_ms: self.stats.phase_ms,
        };

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("scene_frame_encoder"),
            });

        let sample_gpu = profiling || self.diagnostics.sample_due();
        if sample_gpu && let Some(timer) = &mut self.gpu_timer {
            match timer.begin(&mut encoder, &self.queue) {
                Ok(ms) => self.stats.terrain.gpu_ms = ms,
                Err(e) => {
                    log::warn!("{e}");
                    self.gpu_timer = None;
                }
            }
        }
        let draws = DrawList {
            main: &main_draws, shadow: need_shadow.then_some(shadow_draws.as_slice()),
            water: &water_draws, translucent: &translucent_draws,
            overlays: if clean_frame { &[] } else { &overlay_draws }, view_proj, sky: sky_rgb,
            mirror_height: frame_u.camera_pos[3], volume, reflection_source,
        };
        self.stats.draw_calls += self.gpu.draw(&mut encoder, draws,
            |pass, frame| if !clean_frame { self.mark_renderer.draw(pass, frame); },
            |pass, pipelines| particles.geometry.draw(pass, pipelines),
        );

        if !clean_frame {
            self.activity_overlays.draw(&mut encoder, self.gpu.post.color(), &self.gpu.depth_view);
        }
        if !clean_frame && let Some(clip) = selection_clip {
            self.selection_renderer.draw(&mut encoder, self.gpu.post.color(), &self.gpu.depth_view,
                &self.gpu.frame_bind_group, &self.gpu.instance_buffer, &selection_draws, clip);
        }
        self.gpu.post.draw(&self.queue, &mut encoder, &color_view, self.graphics.into(), projection, [self.config.width, self.config.height]);

        if sample_gpu && let Some(timer) = &self.gpu_timer { timer.end(&mut encoder); }
        self.ui_surface().present(egui_ctx, egui_output, encoder, frame_tex, &color_view, wgpu::LoadOp::Load);
        if sample_gpu && !self.diagnostics.failed() && let Some(timer) = &mut self.gpu_timer { timer.submitted(); }
        Ok(ready)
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

//半透明材质（水、玻璃）的实例共用同一批实例数据，但单独绘制且不投射实心阴影。
fn push_bucket_split<'a>(
    staging: &mut Vec<InstanceRaw>,
    bucket: &[InstanceRaw],
    mesh: &'a GpuMesh,
    translucent: Option<&'a GpuMesh>,
    main_draws: &mut Vec<InstancedDraw<'a>>,
    translucent_draws: &mut Vec<InstancedDraw<'a>>,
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
    if let Some(translucent) = translucent {
        translucent_draws.push(InstancedDraw::new(translucent, start..end));
    }
}
