use egui::{Color32, Id, Rect, Response, Sense, TextureId, Ui, epaint::{ClippedPrimitive, Mesh, Primitive}};
use glam::{Mat4, Vec2, Vec3};
use ironvoxel_render::viewport::{self, Block, Viewport};
use sh_assets::native::abi::SceneView;
use std::sync::Arc;

//在模组回调内完成复制，绘制线程不持有 DLL 的内存。
struct View {
    matrix: Mat4,
    blocks: Vec<Block>,
}

//返回正数表示点击，负数表示悬停。右键旋转只改变当前客户端视角。
pub(super) unsafe fn show(ui: &mut Ui, id: Id, ptr: i64) -> Option<(Response, i64)> {
    let input = unsafe { (ptr as *const SceneView).as_ref()? };
    if input.blocks.is_null() || !(1..=65536).contains(&input.count)
        || !Vec3::from_array(input.focus).is_finite() || !input.yaw.is_finite()
        || !(0.05..=1.55).contains(&input.pitch) || !(0.1..=10000.0).contains(&input.width)
        || !(0.5..=4.0).contains(&input.aspect) { return None; }
    let height = (ui.available_width() / input.aspect).min(ui.ctx().screen_rect().height() * 0.56).max(1.0);
    let size = egui::vec2(height * input.aspect, height);
    let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), height));
    let rect = Rect::from_center_size(rect.center(), size);
    let response = ui.interact(rect, id, Sense::click_and_drag());
    if !ui.is_rect_visible(rect) { return Some((response, 0)); }
    let mut yaw = ui.data(|s| s.get_temp::<f32>(id)).unwrap_or(input.yaw);
    if response.double_clicked_by(egui::PointerButton::Secondary) {
        yaw = input.yaw;
        ui.data_mut(|s| s.remove::<f32>(id));
    } else if response.dragged_by(egui::PointerButton::Secondary) {
        yaw -= response.drag_delta().x * 0.011;
        ui.data_mut(|s| s.insert_temp(id, yaw));
    }
    let mut matrix = viewport::camera(input.focus.into(), input.width, input.aspect, yaw, input.pitch);
    let source = unsafe { std::slice::from_raw_parts(input.blocks, input.count) };
    let mut blocks = Vec::with_capacity(source.len());
    for b in source {
        let size = Vec3::from_array(b.size);
        if !size.is_finite() || size.min_element() <= 0.0 || !Vec3::from_array(b.center).is_finite() { return None; }
        let [red, green, blue] = b.rgb;
        blocks.push(Block { center: b.center, size: b.size, color: [red, green, blue, 255] });
    }
    //旋转后使远角留在视口内，拾取和绘制共用调整后的矩阵。
    if yaw != input.yaw {
        let extent = blocks.iter().map(|b| {
            let center = matrix.transform_point3(Vec3::from_array(b.center)).abs();
            let [x, y, z] = b.size;
            let radius = (matrix.x_axis.abs() * x + matrix.y_axis.abs() * y + matrix.z_axis.abs() * z) * 0.5;
            (center.x + radius.x).max(center.y + radius.y)
        }).fold(1.0_f32, f32::max);
        if extent > 1.0 {
            matrix = viewport::camera(input.focus.into(), input.width * extent, input.aspect, yaw, input.pitch);
        }
    }
    let mut hit = 0;
    if let Some(p) = response.hover_pos()
        && let Some(i) = viewport::pick(matrix, Vec2::new(p.x - rect.left(), p.y - rect.top()),
            Vec2::new(size.x, size.y), &blocks)
        && source[i].id != 0 {
        let group = source[i].id;
        hit = if response.clicked() { i64::from(group) } else { -i64::from(group) };
        for (item, block) in source.iter().zip(&mut blocks) {
            if item.id == group {
                for channel in &mut block.color[..3] { *channel = channel.saturating_add(43); }
            }
        }
    }
    ui.painter().add(egui::PaintCallback { rect, callback: Arc::new(View { matrix, blocks }) });
    Some((response, hit))
}

//每个可见视口独占一套缓冲，尺寸不变时沿用注册的纹理。
#[derive(Default)]
struct Targets(Vec<(Viewport, [u32; 2], TextureId)>);

//保留原来的裁剪和窗口层次，将视口替换成这帧的离屏纹理。
pub(crate) fn prepare(device: &wgpu::Device, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder,
    renderer: &mut egui_wgpu::Renderer, primitives: &mut [ClippedPrimitive], scale: f32) {
    let Targets(mut targets) = renderer.callback_resources.remove::<Targets>().unwrap_or_default();
    let mut count = 0;
    for part in primitives {
        let Primitive::Callback(callback) = &part.primitive else { continue };
        let Some(view) = callback.callback.downcast_ref::<View>() else { continue };
        let rect = callback.rect;
        let size = [rect.width(), rect.height()].map(|n| (n * scale).round().clamp(1.0, 4096.0) as u32);
        let register = |renderer: &mut egui_wgpu::Renderer, tex: &wgpu::TextureView|
            renderer.register_native_texture(device, tex, wgpu::FilterMode::Linear);
        let id = if let Some((target, old_size, id)) = targets.get_mut(count) {
            let tex = target.draw(device, queue, encoder, size, view.matrix, &view.blocks);
            if *old_size != size {
                renderer.free_texture(id);
                *id = register(renderer, tex);
                *old_size = size;
            }
            *id
        } else {
            let mut target = Viewport::new(device, size);
            let id = register(renderer, target.draw(device, queue, encoder, size, view.matrix, &view.blocks));
            targets.push((target, size, id));
            id
        };
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1.0, 1.0)), Color32::WHITE);
        part.primitive = Primitive::Mesh(mesh);
        count += 1;
    }
    for (_, _, id) in targets.drain(count..) { renderer.free_texture(&id); }
    if !targets.is_empty() { renderer.callback_resources.insert(Targets(targets)); }
}
