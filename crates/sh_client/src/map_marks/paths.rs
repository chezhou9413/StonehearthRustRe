use super::MiningCut;
use crate::ui::SelectedTarget;
use bytemuck::{Pod, Zeroable};
use egui::{Color32, Context, LayerId};
use glam::Vec3;
use sh_sim::GameWorld;

//共享相邻箭头的端点，颜色属于到达该点的一步，透明点标记一段路线的起点。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PathPoint {
    pos: [f32; 3],
    color: [u8; 4],
}

//复用跨帧的路径数据和显存，普通路线与选中路线共用一次绘制。
pub(crate) struct PathRenderer {
    points: Vec<PathPoint>,
    buffer: wgpu::Buffer,
    corners: wgpu::Buffer,
    screen: egui::Vec2,
    pipeline: wgpu::RenderPipeline,
    colors: [[u8; 4]; 2],
}

impl PathRenderer {
    //沿用场景相机和界面颜色格式，在界面底层绘制，不受场景深度遮挡。
    pub(crate) fn new(device: &wgpu::Device, layout: &wgpu::PipelineLayout, format: wgpu::TextureFormat) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("citizen_paths"),
            source: wgpu::ShaderSource::Wgsl(include_str!("paths.wgsl").into()),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("citizen_paths"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("path_vs"),
                compilation_options: Default::default(),
                buffers: &[
                    wgpu::VertexBufferLayout {
                        array_stride: size_of::<PathPoint>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: size_of::<PathPoint>() as u64,
                        step_mode: wgpu::VertexStepMode::Instance,
                        attributes: &wgpu::vertex_attr_array![1 => Float32x3, 2 => Unorm8x4],
                    },
                    wgpu::VertexBufferLayout {
                        array_stride: size_of::<[f32; 4]>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &wgpu::vertex_attr_array![3 => Float32x2, 4 => Float32x2],
                    },
                ],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("path_fs"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let colors = [[90, 225, 255, 175], [255, 211, 82, 225]].map(|[r, g, b, a]| {
            let mut rgba = Color32::from_rgba_unmultiplied(r, g, b, a).to_array();
            if format.is_srgb() {
                for c in &mut rgba[..3] { *c = (egui::ecolor::linear_f32_from_gamma_u8(*c) * 255.0).round() as u8; }
            }
            rgba
        });
        let corners = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("citizen_path_corners"),
            size: size_of::<[[f32; 4]; 3]>() as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { points: Vec::new(), buffer: Self::buffer(device, 256), corners, screen: egui::Vec2::ZERO, pipeline, colors }
    }

    //按可容纳的路径点数分配实例缓冲。
    fn buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("citizen_path_steps"),
            size: (capacity * size_of::<PathPoint>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    //只收集己方活动炉民的路径，选中炉民或队伍的箭头最后叠加。
    pub(crate) fn draw_citizen_paths(&mut self, ctx: &Context, world: &GameWorld, cut: &MiningCut,
        selected: Option<SelectedTarget>, device: &wgpu::Device, queue: &wgpu::Queue, frame: &wgpu::BindGroup) {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::draw_citizen_paths"));
        let screen = ctx.screen_rect();
        self.points.clear();
        for highlighted in [false, true] {
            if highlighted && !matches!(selected, Some(SelectedTarget::Citizen(_) | SelectedTarget::Party(_))) { break; }
            let color = self.colors[highlighted as usize];
            for c in &world.citizens {
                if c.path.is_empty() || c.owner != world.viewer || c.golem.is_some() || c.is_incapacitated() { continue; }
                let focused = match selected {
                    Some(SelectedTarget::Citizen(id)) => c.id == id,
                    Some(SelectedTarget::Party(id)) => c.party == Some(id),
                    _ => false,
                };
                if focused != highlighted { continue; }
                self.points.reserve(c.path.len() + 1);
                let mut connected = false;
                let mut segment = |start: Vec3, end: Vec3, visible: bool| {
                    if visible {
                        if !connected { self.points.push(PathPoint { pos: start.to_array(), color: [0; 4] }); }
                        self.points.push(PathPoint { pos: end.to_array(), color });
                    }
                    connected = visible;
                };
                let mut from = c.pos;
                for &cell in &c.path {
                    let to = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                    let start = std::mem::replace(&mut from, to);
                    let delta = to - start;
                    let distance = delta.abs().max_element();
                    if distance < 1.5 {
                        segment(start, to, delta.length_squared() >= 0.01 && cut.entity_visible(cell));
                        continue;
                    }
                    //联机传来的长直线按格展开，剖面只保留可见段。
                    let count = distance.round() as u32;
                    let step = delta / count as f32;
                    let mut prev = start;
                    for i in 1..=count {
                        let end = start + step * i as f32;
                        segment(prev, end, cut.entity_visible(end.floor().as_ivec3()));
                        prev = end;
                    }
                }
            }
        }
        if self.points.is_empty() { return; }
        //屏幕尺寸和三角形方向对所有箭头相同，仅在窗口或界面缩放改变时上传。
        if self.screen != screen.size() {
            self.screen = screen.size();
            let [w, h] = [screen.width() * 0.5, screen.height() * 0.5];
            let corners = [[w, h, 1.0, 0.0], [w, h, -1.0, 1.0], [w, h, -1.0, -1.0]];
            queue.write_buffer(&self.corners, 0, bytemuck::cast_slice(&corners));
        }
        let bytes = bytemuck::cast_slice(&self.points);
        if bytes.len() as u64 > self.buffer.size() {
            self.buffer = Self::buffer(device, self.points.len().next_power_of_two());
        }
        queue.write_buffer(&self.buffer, 0, bytes);
        let batch = PathBatch {
            pipeline: self.pipeline.clone(),
            frame: frame.clone(),
            buffer: self.buffer.clone(),
            corners: self.corners.clone(),
            count: (self.points.len() - 1) as u32,
        };
        ctx.layer_painter(LayerId::background()).add(egui_wgpu::Callback::new_paint_callback(screen, batch));
    }
}

//界面回调只保留本帧使用的显存引用，不再拼接和复制三角形网格。
struct PathBatch {
    pipeline: wgpu::RenderPipeline,
    frame: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    corners: wgpu::Buffer,
    count: u32,
}

impl egui_wgpu::CallbackTrait for PathBatch {
    //复用界面的绘制通道，避免为路线单独切换渲染目标。
    fn paint(&self, _: egui::epaint::PaintCallbackInfo, pass: &mut wgpu::RenderPass<'static>, _: &egui_wgpu::CallbackResources) {
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.frame, &[]);
        //同一缓冲错开一个点读取，分别得到每步的起点和终点。
        pass.set_vertex_buffer(0, self.buffer.slice(..));
        pass.set_vertex_buffer(1, self.buffer.slice(size_of::<PathPoint>() as u64..));
        pass.set_vertex_buffer(2, self.corners.slice(..));
        pass.draw(0..3, 0..self.count);
    }
}
