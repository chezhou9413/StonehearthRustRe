use super::MiningCut;
use crate::camera::OrbitCamera;
use crate::ui::SelectedTarget;
use crate::world_overlays::project_to_screen;
use egui::{Color32, Context, LayerId, Mesh, Pos2, Shape};
use glam::Vec3;
use sh_sim::GameWorld;

//在界面底层绘制己方炉民路线，避开场景深度测试，选中路线最后叠加。
pub(crate) fn draw_citizen_paths(ctx: &Context, world: &GameWorld, camera: &OrbitCamera,
    cut: &MiningCut, selected: Option<SelectedTarget>) {
    let screen = ctx.screen_rect();
    let vp = camera.view_proj();
    let _timing = sh_assets::profile::function(concat!(module_path!(), "::draw_citizen_paths"));
    let mut normal = Mesh::default();
    let mut highlighted = Mesh::default();
    for c in &world.citizens {
        if c.owner != world.viewer || c.golem.is_some() || c.is_incapacitated() || c.path.is_empty() {
            continue;
        }
        let focused = match selected {
            Some(SelectedTarget::Citizen(id)) => c.id == id,
            Some(SelectedTarget::Party(id)) => c.party == Some(id),
            _ => false,
        };
        let (mesh, color) = if focused {
            (&mut highlighted, Color32::from_rgba_unmultiplied(255, 211, 82, 225))
        } else {
            (&mut normal, Color32::from_rgba_unmultiplied(90, 225, 255, 175))
        };
        let mut from = c.pos;
        let mut prev = project_to_screen(vp, from, screen);
        for &cell in &c.path {
            let to = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let start = std::mem::replace(&mut from, to);
            let delta = to - start;
            //本机逐格路径直接复用前一个投影，客机收到的长直线再按格拆分。
            let count = delta.abs().max_element().round() as u32;
            if count <= 1 {
                let next = project_to_screen(vp, to, screen);
                if let (Some(a), Some(b)) = (prev, next) && delta.length_squared() >= 0.01 && cut.entity_visible(cell) {
                    path_arrow(mesh, a, b, color);
                }
                prev = next;
                continue;
            }
            let step = delta / count as f32;
            for i in 1..=count {
                let target = start + step * i as f32;
                let next = project_to_screen(vp, target, screen);
                if let (Some(a), Some(b)) = (prev, next) && cut.entity_visible(target.floor().as_ivec3()) {
                    path_arrow(mesh, a, b, color);
                }
                prev = next;
            }
        }
    }
    let painter = ctx.layer_painter(LayerId::background());
    for mesh in [normal, highlighted] {
        if !mesh.indices.is_empty() { painter.add(Shape::mesh(mesh)); }
    }
}

//按投影后的行进方向画三角形，低视角仍保留宽度，近距离限制箭头尺寸。
fn path_arrow(mesh: &mut Mesh, a: Pos2, b: Pos2, color: Color32) {
    let delta = b - a;
    let length = delta.length();
    if length < 1.0 { return; }
    let dir = delta / length;
    let size = length.min(48.0);
    let center = a + delta * 0.5;
    let half = dir * (size * 0.325);
    let side = dir.rot90() * (size * 0.17).max(1.25);
    let i = mesh.vertices.len() as u32;
    mesh.colored_vertex(center + half, color);
    mesh.colored_vertex(center - half + side, color);
    mesh.colored_vertex(center - half - side, color);
    mesh.add_triangle(i, i + 1, i + 2);
}
