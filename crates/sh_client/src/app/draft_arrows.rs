use sh_assets::i18n as lang;
use std::collections::HashMap;
use egui::{Color32, Context, LayerId, Mesh, Pos2};
use glam::{Mat4, Quat, Vec2, Vec3};
use sh_assets::AssetDatabase;

use crate::build_editor::handles::{Handle, Operation};

//从 OBJ 读取建筑手柄，顶点按渲染脚本缩放到世界单位。
struct Arrow {
    points: Vec<Vec3>,
    faces: Vec<[usize; 3]>,
}

impl Arrow {
    //箭头资源使用正向顶点序号及三角面、四角面，贴图和材质由控件颜色代替。
    fn load(assets: &AssetDatabase, name: &str) -> Result<Self, String> {
        let path = format!("stonehearth/data/models/ui/{name}.obj");
        let data = assets.vfs.read_string(&path).map_err(|e| e.to_string())?;
        let mut points = Vec::new();
        let mut faces = Vec::new();
        for (line, row) in data.lines().enumerate() {
            let bad = || lang::trf("client.app.i_don_t_think_so", &[format_args!("{path}"), format_args!("{}", line + 1)]);
            let mut fields = row.split_ascii_whitespace();
            match fields.next() {
                Some("v") => {
                    let mut read = || fields.next()?.parse::<f32>().ok();
                    let v = Vec3::new(read().ok_or_else(bad)?, read().ok_or_else(bad)?, read().ok_or_else(bad)?);
                    points.push(v * 0.1);
                }
                Some("f") => {
                    let mut indices = fields.map(|s| {
                        s.split('/').next()?.parse::<usize>().ok()?.checked_sub(1).filter(|&i| i < points.len())
                    });
                    let a = indices.next().flatten().ok_or_else(bad)?;
                    let mut b = indices.next().flatten().ok_or_else(bad)?;
                    for c in indices {
                        let c = c.ok_or_else(bad)?;
                        faces.push([a, b, c]);
                        b = c;
                    }
                }
                _ => {}
            }
        }
        if faces.is_empty() { return Err(lang::trf("client.app.drawing_face", &[format_args!("{path}")])); }
        Ok(Self { points, faces })
    }

    //和常显材质一样独立于地形深度，按相机投影和三角面深度绘制明暗。
    fn draw(&self, ctx: &Context, vp: Mat4, center: Vec3, rotation: Quat, rgb: [u8; 3], hovered: bool) {
        let screen = ctx.screen_rect();
        let size = Vec2::new(screen.width(), screen.height());
        let mut projected = Vec::with_capacity(self.points.len());
        for &p in &self.points {
            let q = rotation * p;
            let clip = vp * (q + center).extend(1.0);
            if clip.w < 0.05 || clip.z < 0.0 || clip.z > clip.w { return; }
            let p = screen_point(clip.truncate() / clip.w, size);
            projected.push((Pos2::new(p.x, p.y), clip.w, q));
        }
        let mut order = Vec::with_capacity(self.faces.len());
        for &[a,b,c] in &self.faces {
            let (u, v, w) = (projected[a], projected[b], projected[c]);
            if (v.0 - u.0).rot90().dot(w.0 - u.0) <= 0.0 { continue; }
            let normal = (v.2 - u.2).cross(w.2 - u.2).normalize_or_zero();
            let light = (normal.dot(Vec3::new(0.37, 0.82, 0.43)) * 0.35 + 0.84).max(0.48);
            order.push((u.1 + v.1 + w.1, light, [a, b, c]));
        }
        order.sort_unstable_by(|a,b| b.0.total_cmp(&a.0));
        let mut mesh = Mesh::default();
        for (_, light, face) in order {
            let [r,g,b] = rgb.map(|v| (v as f32 * light + if hovered { 46.0 } else { 0.0 }) as u8);
            let color = Color32::from_rgb(r,g,b);
            let i = mesh.vertices.len() as u32;
            for j in face { mesh.colored_vertex(projected[j].0, color); }
            mesh.add_triangle(i, i + 1, i + 2);
        }
        ctx.layer_painter(LayerId::background()).add(egui::Shape::mesh(mesh));
    }
}

//按需加载各自的网格，读不到资源时记录具体路径。
#[derive(Default)]
pub(super) struct Arrows {
    models: HashMap<&'static str, Option<Arrow>>,
}

impl Arrows {
    //方向提示和拖动手柄共用同一份箭头模型。
    fn model(&mut self, assets: &AssetDatabase, name: &'static str) -> Option<&Arrow> {
        self.models.entry(name).or_insert_with(|| match Arrow::load(assets, name) {
            Ok(model) => Some(model),
            Err(e) => { log::error!("{}", lang::trf("client.app.could_read_building_arrows", &[format_args!("{name}"), format_args!("{e}")])); None }
        }).as_ref()
    }

    //墙块改向后的绿色提示不参与手柄拾取。
    pub fn wall_normal(&mut self, ctx: &Context, assets: &AssetDatabase, vp: Mat4, hint: crate::ui_build::WallHint) {
        let rotation = Quat::from_rotation_arc(Vec3::Y, hint.normal.as_vec3());
        if let Some(model) = self.model(assets, "arrowRoof") {
            model.draw(ctx, vp, hint.center, rotation, [0, 255, 0], false);
        }
    }

    //用颜色和朝向区分移动、调高、山墙和拉伸控件。
    pub fn draw(&mut self, ctx: &Context, assets: &AssetDatabase, vp: Mat4, handles: &[Handle], hover: Option<usize>) {
        use Operation::*;
        for (i, &h) in handles.iter().enumerate() {
            let (name, color) = match h.op {
                Direct(_) => continue,
                Move => ("arrowMove", [51,66,200]),
                Push => ("arrowDoubleHoriz", [51,66,200]),
                Extrude if h.axis.y != 0 => ("arrowDoubleVert", [255,192,32]),
                Extrude => ("arrowDoubleHoriz", [255,192,32]),
                Lift => ("arrowDoubleVert", [56,206,131]),
                Height => ("arrowDoubleVert", [31,159,213]),
                Stretch => ("arrowDoubleHoriz", [191,44,177]),
                Offset => ("arrowRoof", [143,43,192]),
            };
            let rotation = if h.axis.x != 0 { Quat::from_rotation_y(std::f32::consts::FRAC_PI_2) } else { Quat::IDENTITY };
            if let Some(model) = self.model(assets, name) { model.draw(ctx, vp, h.center, rotation, color, hover == Some(i)); }
        }
    }
}

//物理像素拾取和界面绘制采用各自的视口宽高，兼容界面缩放。
fn screen_point(p: Vec3, size: Vec2) -> Vec2 {
    Vec2::new(p.x + 1.0, 1.0 - p.y) * 0.5 * size
}

//沿箭杆投影做命中检测。相机退远后仍保留便于操作的最小点击宽度。
pub(super) fn pick(handles: &[Handle], vp: Mat4, size: Vec2, mouse: Vec2) -> Option<usize> {
    handles.iter().enumerate().filter_map(|(i, h)| {
        let center = vp * h.center.extend(1.0);
        if center.w < 0.05 || center.z < 0.0 || center.z > center.w { return None; }
        let project = |p| screen_point(vp.project_point3(p), size);
        let width = (0.46 * vp.y_axis.truncate().length().max(vp.x_axis.truncate().length())
            * size.y * 0.5 / center.w).max(6.0);
        let distance = |dir: Vec3, start, end| {
            let a = project(h.center + dir * start);
            let v = project(h.center + dir * end) - a;
            let t = ((mouse - a).dot(v) / v.length_squared().max(0.001)).clamp(0.0, 1.0);
            mouse.distance(a + v * t)
        };
        let d = match h.op {
            Operation::Move => distance(Vec3::X, -1.55, 1.55).min(distance(Vec3::Z, -1.55, 1.55)),
            Operation::Offset => distance(Vec3::Y, 0.0, 1.1),
            Operation::Extrude => distance(h.axis.as_vec3(), -0.42, 1.16),
            _ => distance(h.axis.as_vec3(), -1.16, 1.16),
        };
        (d <= width).then_some((i, d))
    }).min_by(|a,b| a.1.total_cmp(&b.1)).map(|v| v.0)
}
