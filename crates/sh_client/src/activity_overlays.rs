use sh_assets::i18n as lang;
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, HarvestKind};
use wgpu::util::{DeviceExt, TextureDataOrder};

use crate::camera::OrbitCamera;
use crate::model_cache::ModelCache;
use crate::ui::SelectedTarget;

mod atlas;
mod monitor;
pub(crate) use monitor::{BuildingAlerts, Notice};

const IMAGES: [&str; 8] = [
    "chop_overlay/chop",
    "harvest_plant_overlay/harvest",
    "mine_overlay/mine",
    "plant_crop_overlay/plant_crop",
    "clear_overlay/clear",
    "loot_overlay/loot",
    "undeploy_overlay/undeploy",
    "move_item_overlay/move",
];

//每个活动标记保存一个屏幕矩形、世界深度和素材层。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Sprite {
    bounds: [f32; 4],
    depth: f32,
    layer: u32,
}

//活动标记在场景透明阶段绘制，和地形、建筑及其他标记共享深度。
pub struct ActivityOverlays {
    pipeline: wgpu::RenderPipeline,
    material: wgpu::BindGroup,
    sprites: Vec<Sprite>,
    targets: Vec<(Vec2, f32, u32, SelectedTarget)>,
    alpha: Vec<u8>,
    atlas_size: wgpu::Extent3d,
    buffer: wgpu::Buffer,
}

impl ActivityOverlays {
    //按 overlay.material 的前景混合和背景透明度合成活动标记。
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetDatabase,
        format: wgpu::TextureFormat,
    ) -> Result<Self, String> {
        let (size, pixels) = atlas::load(assets)?;
        let texture = device.create_texture_with_data(
            queue,
            &wgpu::TextureDescriptor {
                label: Some(lang::tr("client.activity_overlays.active_tag_atlas")),
                size,
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            },
            TextureDataOrder::LayerMajor,
            &pixels,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor::default());
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(lang::tr("client.activity_overlays.world_activity_marker")),
            source: wgpu::ShaderSource::Wgsl(include_str!("activity_overlays.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(lang::tr("client.activity_overlays.activity_tags")),
            layout: None,
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Sprite>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0=>Float32x4,1=>Float32,2=>Uint32],
                }],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth32Float,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::LessEqual,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            primitive: Default::default(),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let material = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(lang::tr("client.activity_overlays.activity_marker_materials")),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });
        Ok(Self {
            pipeline,
            material,
            sprites: Vec::new(),
            targets: Vec::new(),
            alpha: pixels.chunks_exact(4).map(|p| p[3]).collect(),
            atlas_size: size,
            buffer: Self::instance_buffer(device, 1),
        })
    }

    //按实例容量分配可更新的顶点缓冲。
    fn instance_buffer(device: &wgpu::Device, count: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(lang::tr("client.activity_overlays.activity_tag_example")),
            size: (count * std::mem::size_of::<Sprite>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    //从任务状态采集锚点，以原场景像素投影，镜头距离和 HUD 缩放均不改变图标大小。
    pub fn prepare(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        world: Option<&GameWorld>,
        camera: &OrbitCamera,
        models: &ModelCache,
        viewport: Vec2,
        cut: &crate::map_marks::MiningCut,
        scene: &crate::renderer::scene::SceneIndex,
    ) {
        self.sprites.clear();
        self.targets.clear();
        let Some(world) = world else { return };
        let matrix = camera.view_proj();
        //节点宽高默认 64 像素，纵向偏移相对于下边，横向居中。
        let half = Vec2::splat(64.0) / viewport;
        let layer_for = |image, owner| atlas::order_layer(image, if world.players.len() > 1 { owner } else { None });
        let mut add = |anchor: Vec3, offset: f32, layer: u32, target| {
            let clip = matrix * anchor.extend(1.0);
            if clip.w <= 0.0 || clip.z < 0.0 || clip.z > clip.w {
                return;
            }
            let point = clip.truncate() / clip.w;
            let y = point.y + 2.0 * (32.0 + offset) / viewport.y;
            if point.x.abs() > 1.0 + half.x || y.abs() > 1.0 + half.y {
                return;
            }
            let center = Vec2::new(1.0 + point.x, 1.0 - y) * viewport * 0.5;
            self.targets.push((center, point.z, layer, target));
            self.sprites.push(Sprite {
                bounds: [point.x - half.x, y + half.y, point.x + half.x, y - half.y],
                depth: point.z,
                layer,
            });
        };
        for node in world.marked_harvest_nodes().filter(|node| cut.entity_visible(node.cell))
        {
            let Some(mesh) = models.harvest_mesh(node) else { continue };
            let height = (mesh.model_height + 4.0) * node.scale;
            let layer = if node.transplant_target().is_some() {
                7
            } else if node.uproot {
                6
            } else if node.clear_permanently {
                4
            } else {
                match node.kind {
                    HarvestKind::Flora { tree, .. } => u32::from(!tree),
                    HarvestKind::OakTree(_) | HarvestKind::EvilRoot | HarvestKind::Bramble(_) => 0,
                    HarvestKind::Boulder { .. } => 2,
                    HarvestKind::BerryBush | HarvestKind::GiftBerry | HarvestKind::Sugarbell | HarvestKind::Silkweed => 1,
                }
            };
            add(node.pos + Vec3::Y * height, -10.0, layer_for(layer, node.harvest_owner), SelectedTarget::HarvestNode(node.id));
        }
        //屠宰标记随动物移动，沿用收获斧头图层与纵向偏移。
        for a in world.livestock.iter().filter(|a| a.slaughter_marked) {
            let pos = Vec3::from_array(a.pos);
            if cut.entity_visible(pos.floor().as_ivec3()) {
                let owner = world.pasture_zones.iter().find(|z| z.id == a.pasture_id).map(|z| z.owner);
                add(pos + Vec3::Y * 1.9, -10.0, layer_for(0, owner), SelectedTarget::Livestock(a.id));
            }
        }
        for item in scene.marked_items.iter().map(|&i| &world.dropped_items[i])
            .filter(|item| (item.clear_requested_by.is_some() || item.stored_slot.is_none()) && cut.entity_visible(item.cell))
        {
            let Some(mesh) = world.decay_stage(item.kind, item.food).and_then(|d| d.model.as_deref())
                .and_then(|path| models.entity_mesh(path)).or_else(|| models.loaded_resource_mesh(item.kind))
                else { continue };
            let height = (mesh.model_height + 4.0) * world.resources.get(item.kind).iconic_scale;
            let layer = if item.clear_requested_by.is_some() { layer_for(4, item.clear_requested_by) }
                else { layer_for(5, item.loot_requested_by) };
            add(item.pos + Vec3::Y * height, -10.0, layer, SelectedTarget::DroppedItem(item.id));
        }
        for &(index, anchor) in &scene.marked_furniture {
            let f = &world.furniture[index];
            if cut.entity_visible(f.cell) {
                let layer = if f.opening_pile() { 1 } else if f.should_restock { 6 } else { 7 };
                add(anchor, -20.0, layer_for(layer, Some(f.owner)), SelectedTarget::Furniture(f.id));
            }
        }
        for zone in world.farm_zones.iter().filter(|zone| zone.owner == world.viewer && !zone.has_set_crop && zone.crop.is_none()) {
            if let Some(&(center, _)) = scene.farm_centers.get(&zone.id)
                && cut.entity_visible(center.floor().as_ivec3()) {
                add(center + Vec3::Y * 4.0, -50.0, layer_for(3, Some(zone.owner)), SelectedTarget::FarmZone(zone.id));
            }
        }
        for (site, notice) in scene.building_alerts.visible(world) {
            let anchor = site.center_world() + Vec3::Y * (site.size.y as f32 * 0.5 + 1.5);
            if cut.entity_visible(anchor.floor().as_ivec3()) {
                add(anchor, 5.0, atlas::layer(notice, site.owner), SelectedTarget::Building(site.id));
            }
        }
        if self.sprites.is_empty() {
            return;
        }
        self.sprites.sort_unstable_by(|a, b| b.depth.total_cmp(&a.depth));
        let bytes = bytemuck::cast_slice(&self.sprites);
        if bytes.len() as u64 > self.buffer.size() {
            self.buffer = Self::instance_buffer(device, self.sprites.len().next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
    }

    //任务图标在粒子之后单独写入场景颜色与深度，不进入粒子泛光附件。
    pub fn draw(&self, encoder: &mut wgpu::CommandEncoder, color: &wgpu::TextureView, depth: &wgpu::TextureView) {
        if self.sprites.is_empty() {
            return;
        }
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("activity_overlays"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color, resolve_target: None,
                ops: wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Load, store: wgpu::StoreOp::Store }),
                stencil_ops: None,
            }),
            timestamp_writes: None, occlusion_query_set: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.material, &[]);
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.draw(0..6, 0..self.sprites.len() as u32);
    }

    //按实际图案命中最前面的标记，透明边缘仍能点到下方实体。
    pub fn pick(&self, cursor: Vec2, mut depth: f32) -> Option<SelectedTarget> {
        let (w, h) = (self.atlas_size.width, self.atlas_size.height);
        let mut hit = None;
        for &(center, z, layer, target) in &self.targets {
            let d = cursor - center;
            if z > depth || d.abs().max_element() >= 32.0 { continue; }
            let uv = d / 64.0 + Vec2::splat(0.5);
            let x = ((uv.x * w as f32) as u32).min(w - 1);
            let y = ((uv.y * h as f32) as u32).min(h - 1);
            if self.alpha[((layer * h + y) * w + x) as usize] > 127 {
                hit = Some(target);
                depth = z;
            }
        }
        hit
    }
}
