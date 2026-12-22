use super::files::{self, Browser};
use crate::map::{Level, objects::Shape};
use egui::{Color32, Rect, TextureId, epaint::{ClippedPrimitive, Mesh, Primitive}};
use glam::{Mat4, Vec3};
use ironvoxel::model::parse_qb;
use ironvoxel_io::project::Game;
use ironvoxel_render::{display::Display, viewport::{self, Block, Viewport}};
use std::sync::Arc;

//只在切换模型时解码，旋转相机复用同一组体素。
pub(super) struct Library {
    paths: Vec<String>,
    filter: String,
    selected: String,
    model: Result<Model, String>,
}

struct Model {
    blocks: Arc<[Block]>,
    center: Vec3,
    extent: Vec3,
    parts: usize,
    yaw: f32,
    pitch: f32,
    zoom: f32,
}

impl Library {
    //复用工程文件索引，不遍历用户的外部素材目录。
    pub fn new(files: &Browser) -> Self {
        let paths = files.paths.iter().filter(|s| s.ends_with(".qb")).cloned().collect();
        Self { paths, filter: String::new(), selected: String::new(), model: Err(String::new()) }
    }

    //没有模型的工程隐藏模型页签。
    pub fn is_empty(&self) -> bool { self.paths.is_empty() }

    //保留上次选择，支持按文件名和目录快速过滤。
    pub fn draw(&mut self, ctx: &egui::Context, game: &Game, level: &mut Level) -> Result<bool, String> {
        let mut placed = Ok(false);
        egui::SidePanel::left("models").default_width(332.0).show(ctx, |ui| {
            ui.add_space(8.0);
            ui.heading(format!("体素模型    {}", self.paths.len()));
            ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("搜索名称或目录"));
            ui.separator();
            let next = files::choose(ui, &self.paths, &self.filter, &self.selected, f32::INFINITY);
            if let Some(path) = next.or_else(|| self.selected.is_empty().then(|| self.paths[0].clone())) {
                self.model = Model::load(game, &path);
                self.selected = path;
            }
        });
        egui::CentralPanel::default().show(ctx, |ui| {
            ui.label(&self.selected);
            match &mut self.model {
                Ok(model) => {
                    if ui.button("放入当前场景").clicked() {
                        let name = std::path::Path::new(&self.selected).file_stem().unwrap().to_string_lossy().into_owned();
                        let min = model.center - (model.extent - Vec3::ONE) * 0.5;
                        let cells = model.blocks.iter().map(|b| {
                            let [r, g, b_, _] = b.color;
                            ((Vec3::from_array(b.center) - min).round().as_ivec3(), [r, g, b_])
                        }).collect();
                        let shape = Arc::new(Shape { size: model.extent.as_ivec3(), cells });
                        placed = level.add_object(&self.selected, name, shape).map(|_| true);
                    }
                    model.draw(ui);
                }
                Err(e) => { ui.colored_label(Color32::LIGHT_RED, e.as_str()); }
            }
        });
        placed
    }
}

impl Model {
    //保留部件偏移与模型坐标方向，以所有非空体素的包围盒为旋转中心。
    fn load(game: &Game, name: &str) -> Result<Self, String> {
        let bytes = std::fs::read(Browser::path(game, name)?).map_err(|e| e.to_string())?;
        let qb = parse_qb(&bytes).map_err(|e| format!("无法读取 QB 模型 {e:?}"))?;
        let mut blocks = Vec::new();
        let mut min = Vec3::splat(f32::INFINITY);
        let mut max = Vec3::splat(f32::NEG_INFINITY);
        for part in &qb.matrices {
            let [sx, sy, _] = part.size;
            for (i, &color) in part.voxels.iter().enumerate() {
                if color[3] == 0 { continue; }
                let i = i as u32;
                let local = Vec3::new((i % sx) as f32, (i / sx % sy) as f32, (i / sx / sy) as f32);
                let mut pos = part.pos.as_vec3() + local + Vec3::splat(0.5);
                if !qb.z_axis_right_handed { pos.z = -pos.z; }
                min = min.min(pos);
                max = max.max(pos);
                blocks.push(Block { center: pos.to_array(), size: [1.0; 3], color });
            }
        }
        if blocks.is_empty() { return Err("模型没有可见体素".into()); }
        Ok(Self { blocks: blocks.into(), center: (min + max) * 0.5, extent: max - min + Vec3::ONE,
            parts: qb.matrices.len(), yaw: 0.65, pitch: 0.48, zoom: 1.0 })
    }

    //操作只改变预览相机，不把模型内容写回工程。
    fn draw(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.button("重置视角").clicked() { self.yaw = 0.65; self.pitch = 0.48; self.zoom = 1.0; }
            let [x, y, z] = self.extent.to_array();
            ui.label(format!("{x} × {y} × {z}    {} 个部件    {} 个体素", self.parts, self.blocks.len()));
            ui.separator();
            ui.label("拖动旋转    滚轮缩放");
        });
        let (rect, response) = ui.allocate_exact_size(ui.available_size(), egui::Sense::drag());
        if !rect.is_positive() { return; }
        if response.dragged() {
            self.yaw -= response.drag_delta().x * 0.01;
            self.pitch = (self.pitch + response.drag_delta().y * 0.01).clamp(-1.55, 1.55);
        }
        if response.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            self.zoom = (self.zoom * (-scroll * 0.004).exp()).clamp(0.26, 4.0);
        }
        let aspect = rect.aspect_ratio();
        let width = self.extent.length() * 1.08 * aspect.max(1.0) * self.zoom;
        let camera = viewport::camera(self.center, width, aspect, self.yaw, self.pitch);
        let callback = Arc::new(Preview { camera, blocks: self.blocks.clone() });
        ui.painter().add(egui::PaintCallback { rect, callback });
    }
}

//离屏绘制复用引擎视口，只有尺寸变化才重新绑定纹理。
struct Preview {
    camera: Mat4,
    blocks: Arc<[Block]>,
}

struct Target {
    viewport: Viewport,
    size: [u32; 2],
    texture: TextureId,
}

//先生成三维画面，再把它作为普通界面图片参与裁剪和合成。
pub(crate) fn prepare(display: &Display, encoder: &mut wgpu::CommandEncoder, renderer: &mut egui_wgpu::Renderer,
    tris: &mut [ClippedPrimitive], scale: f32) {
    for part in tris {
        let Primitive::Callback(cb) = &part.primitive else { continue };
        let Some(preview) = cb.callback.downcast_ref::<Preview>() else { continue };
        let rect = cb.rect;
        let size = [rect.width(), rect.height()].map(|n| (n * scale).round().clamp(1.0, 4096.0) as u32);
        let device = &display.device;
        let target = renderer.callback_resources.remove::<Target>();
        let (mut viewport, previous) = match target {
            Some(t) => (t.viewport, Some((t.texture, t.size))),
            None => (Viewport::new(device, size), None),
        };
        let tex = viewport.draw(device, &display.queue, encoder, size, preview.camera, &preview.blocks);
        let texture = if let Some((id, old)) = previous {
            if size != old {
                renderer.update_egui_texture_from_wgpu_texture(device, tex, wgpu::FilterMode::Linear, id);
            }
            id
        } else {
            renderer.register_native_texture(device, tex, wgpu::FilterMode::Linear)
        };
        renderer.callback_resources.insert(Target { viewport, size, texture });
        let mut mesh = Mesh::with_texture(texture);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
        part.primitive = Primitive::Mesh(mesh);
    }
}
