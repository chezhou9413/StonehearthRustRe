mod gpu;
mod landmarks;
mod mining;
mod paths;
mod pending;
mod ruler;
mod terrain;
mod zones;

pub use gpu::MarkRenderer;
pub(crate) use landmarks::TerrainPreviews;
pub(crate) use mining::{MiningShells, mining_preview};
pub(crate) use paths::PathRenderer;
pub use ruler::{draw_ruler, draw_split_ruler};
pub use terrain::MiningCut;
pub use zones::{FARM, PASTURE, STOCK, TRAP, zone_marks, zone_preview};
pub(crate) use zones::ZoneCache;

use bytemuck::{Pod, Zeroable};
use glam::{IVec2, IVec3, Vec3};

//各面的起始角、两个面内坐标轴与外法线。
const FACES: [(IVec3, IVec3, IVec3, IVec3); 6] = [
    (IVec3::Y, IVec3::X, IVec3::Z, IVec3::Y),
    (IVec3::ZERO, IVec3::Z, IVec3::X, IVec3::NEG_Y),
    (IVec3::X, IVec3::Z, IVec3::Y, IVec3::X),
    (IVec3::ZERO, IVec3::Y, IVec3::Z, IVec3::NEG_X),
    (IVec3::Z, IVec3::Y, IVec3::X, IVec3::Z),
    (IVec3::ZERO, IVec3::X, IVec3::Y, IVec3::NEG_Z),
];

//两条沿地面坐标轴标注的量尺。
#[derive(Clone, Copy)]
pub struct DragRuler {
    pub start: IVec2,
    pub end: IVec2,
    pub height: f32,
    pub min_side: i32,
    pub depth: Option<i32>,
}

//每个面以两个向量描述。低四位按左、右、前、后标边，第五位表示朝向三角形。
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct MarkFace {
    origin: [f32; 3],
    pub striped: u32,
    u: [f32; 3],
    pub edges: u32,
    v: [f32; 3],
    width: f32,
    fill: [u8; 4],
    line: [u8; 4],
}

impl MarkFace {
    //构造有独立面色、线色及可见外边的面片。
    fn new(origin: Vec3, u: Vec3, v: Vec3, edges: u32, paint: Paint) -> Self {
        Self {
            origin: origin.to_array(),
            u: u.to_array(),
            v: v.to_array(),
            striped: u32::from(paint.striped),
            edges,
            width: paint.width,
            fill: paint.fill,
            line: paint.line,
        }
    }
}

//地面标记和空间选区使用的 RGBA 顶点色与边宽。
#[derive(Clone, Copy)]
pub struct Paint {
    fill: [u8; 4],
    line: [u8; 4],
    width: f32,
    striped: bool,
}

impl Paint {
    //宽度为零的立体轮廓使用屏幕空间线宽。
    pub fn new(rgb: [u8; 3], fill: u8, line: u8, width: f32) -> Self {
        let [r, g, b] = rgb;
        Self {
            fill: [r, g, b, fill],
            line: [r, g, b, line],
            width,
            striped: false,
        }
    }

    //规划条纹每格重复，标记面透过一半、边线保持原色。
    pub fn designation(rgb: [u8; 3], alpha: u8) -> Self {
        let mut paint = Self::new(rgb, alpha / 2, alpha, 0.25);
        paint.striped = true;
        paint
    }
}

//被地形遮挡仍可见的淡色通道先画，其余标记使用场景深度。
#[derive(Default)]
pub struct MapMarks {
    pub(crate) voxel_grid: bool,
    pub(crate) through: Vec<MarkFace>,
    pub(crate) visible: Vec<MarkFace>,
}

impl MapMarks {
    //只画选区的外表面。相邻格的共面部分不描边，内凹转角仍保留边线。
    fn voxel_shell(&mut self, cells: impl Iterator<Item = IVec3>, contains: impl Fn(IVec3) -> bool,
        visible: Paint, through: Option<Paint>) {
        for p in cells {
            for (corner, u, v, n) in FACES {
                if contains(p + n) { continue; }
                let mut edges = 0;
                for (i, tangent) in [-u, u, -v, v].into_iter().enumerate() {
                    let side = p + tangent;
                    if !contains(side) || contains(side + n) { edges |= 1 << i; }
                }
                let origin = (p + corner).as_vec3();
                let (u, v) = (u.as_vec3(), v.as_vec3());
                if let Some(paint) = through {
                    self.through.push(MarkFace::new(origin, u, v, edges, paint));
                }
                self.visible.push(MarkFace::new(origin, u, v, edges, visible));
            }
        }
    }

    //按删除前后消失的体素并集绘制外轮廓，保留空洞和相邻房间的共墙。
    pub fn removal_faces(cells: &std::collections::HashSet<IVec3>) -> Vec<MarkFace> {
        let mut marks = Self::default();
        marks.voxel_shell(cells.iter().copied(), |p| cells.contains(&p),
            Paint::new([255, 0, 0], 56, 255, 0.09), None);
        marks.visible
    }

    //成片受阻区域只生成外表面，保留门洞与内凹的边缘。
    pub fn blocked_site(cells: &[IVec3]) -> Self {
        let set = cells.iter().copied().collect::<std::collections::HashSet<_>>();
        let mut marks = Self::default();
        marks.voxel_shell(set.iter().copied(), |p| set.contains(&p),
            Paint::new([255, 0, 0], 108, 255, 0.09),
            Some(Paint::new([255, 0, 0], 30, 155, 0.07)));
        marks
    }

    //按场景红色闪烁材质的五秒周期逐渐提亮，遮挡处保留淡色外轮廓。
    pub fn flash_site(&mut self, shell: &Self, elapsed: f32) {
        let red = (32.0 + 32.0 * (elapsed * 200.0 % 1000.0) / 250.0) as u8;
        let tint = |mut face: MarkFace| {
            face.fill[0] = red;
            face.line[0] = red.saturating_add(95);
            face
        };
        self.visible.extend(shell.visible.iter().copied().map(tint));
        self.through.extend(shell.through.iter().copied().map(tint));
    }

    //受阻的结构体素在墙后也保留淡红色轮廓。
    pub fn construction_issue(&mut self, cell: glam::IVec3) {
        let style = Paint::new([255, 65, 53], 75, 236, 0.12);
        let faint = Paint::new([255, 65, 53], 12, 100, 0.07);
        self.voxel_shell(std::iter::once(cell), |_| false, style, Some(faint));
    }

    //选框共用整数格角点，贴面偏移只作用于深度，避免边线伸进相邻体素。
    pub fn draft_box(&mut self, min: glam::IVec3, max: glam::IVec3, paint: Paint) {
        self.region_box(min.as_vec3(), (max + IVec3::ONE).as_vec3(), paint);
    }

    //配件保留小数边界，薄地毯的选框不会抬到桌面。
    pub fn region_box(&mut self, min: Vec3, end: Vec3, paint: Paint) {
        let size = end - min;
        for (corner, u, v, _) in FACES {
            self.visible.push(MarkFace::new(min + corner.as_vec3() * size,
                u.as_vec3() * size, v.as_vec3() * size, 15, paint));
        }
    }

    //用两个交叉的箭头面指示当前格的外法线，从侧面观察时仍能看清指向。
    pub fn face_normal(&mut self, cell: IVec3, normal: IVec3, solid: impl Fn(IVec3) -> bool) {
        let Some((corner, u, v, _)) = FACES.into_iter().find(|face| face.3 == normal) else { return };
        //关闭全图格线时仅标出落点旁同一平面上的可见格，不跨过墙角或悬空画格。
        if !self.voxel_grid {
            let grid = Paint::new([108, 118, 126], 0, 96, 0.025);
            for x in -2..=2 {
                for y in -2..=2 {
                    let p = cell + x * u + y * v;
                    if p != cell && solid(p) && !solid(p + normal) {
                        let origin = (p + corner).as_vec3() + normal.as_vec3() * 0.008;
                        self.visible.push(MarkFace::new(origin, u.as_vec3(), v.as_vec3(), 15, grid));
                    }
                }
            }
        }
        let (u, v, n) = (u.as_vec3(), v.as_vec3(), normal.as_vec3());
        let origin = (cell + corner).as_vec3() + n * 0.012;
        let rgb = [208, 177, 107];
        self.visible.push(MarkFace::new(origin, u, v, 15, Paint::new(rgb, 22, 180, 0.055)));
        let center = origin + (u + v) * 0.5;
        let ink = Paint::new(rgb, 185, 0, 0.0);
        for axis in [u, v] {
            self.visible.push(MarkFace::new(center - axis * 0.05, axis * 0.1, n * 0.5, 0, ink));
            self.visible.push(MarkFace::new(center + n * 0.5 - axis * 0.21, axis * 0.42, n * 0.32, 16, ink));
        }
    }

    //同一高度首尾相接的家具共用外框和箭头，混排围栏的缺口和拐角保留各自的边界。
    pub fn fixture_row<'a>(&mut self, pieces: impl Iterator<Item = (&'a sh_assets::vanilla::items::FurnitureSpec, IVec3, i32)>,
        invalid: bool) {
        let mut row: Option<(Vec3, Vec3, i32)> = None;
        for (spec, cell, degrees) in pieces {
            let (lo, hi) = spec.exact_bounds(degrees);
            let (min, end) = (cell.as_vec3() + lo, cell.as_vec3() + hi);
            if spec.door.is_some() {
                self.door_facing(min, end, degrees, invalid);
                continue;
            }
            if spec.placement_arrow_degrees != 0 {
                self.fixture_footprint(min, end, degrees + spec.placement_arrow_degrees, invalid);
                continue;
            }
            if let Some((a, b, angle)) = row {
                let along_x = a.z == min.z && b.z == end.z && (b.x == min.x || end.x == a.x);
                let along_z = a.x == min.x && b.x == end.x && (b.z == min.z || end.z == a.z);
                if angle == degrees && a.y == min.y && (along_x || along_z) {
                    row = Some((a.min(min), b.max(end), angle));
                    continue;
                }
                self.fixture_footprint(a, b, angle, invalid);
            }
            row = Some((min, end, degrees));
        }
        if let Some((min, end, degrees)) = row {
            self.fixture_footprint(min, end, degrees, invalid);
        }
    }

    //底框与箭头共用旋转后的真实边缘，格内分隔线由地形绘制。
    pub fn fixture_footprint(&mut self, base: Vec3, end: Vec3, degrees: i32, invalid: bool) {
        let front = sh_assets::vanilla::fixtures::wall_normal(degrees).as_vec3();
        let right = Vec3::Y.cross(front);
        let size = (end - base).with_y(0.0);
        let border = if invalid { Paint::new([255, 55, 38], 38, 235, 0.0) }
            else { Paint::new([100, 149, 159], 20, 170, 0.0) };
        self.visible.push(MarkFace::new(base, Vec3::X * size.x, Vec3::Z * size.z, 15, border));
        //箭头从正面中点向外，单格家具的箭头不伸到相邻列。
        let center = base + size * 0.5 + front * (size.dot(front.abs()) * 0.5 + 0.12);
        let width = (size.dot(right.abs()) * 0.82).min(1.4);
        let color = if invalid { [255, 85, 50] } else { [219, 170, 72] };
        self.visible.push(MarkFace::new(center - right * (width * 0.5), right * width, front * 0.72,
            16, Paint::new(color, 245, 0, 0.0)));
    }

    //门的正面用金色箭头，背面用蓝色短横。两侧门框即使在低视角下也能区分。
    pub fn door_facing(&mut self, min: Vec3, end: Vec3, degrees: i32, invalid: bool) {
        let front = sh_assets::vanilla::fixtures::wall_normal(degrees).as_vec3();
        let side = Vec3::Y.cross(front);
        let size = end - min;
        let width = size.dot(side.abs());
        let base = min + size.with_y(0.0) * 0.5;
        for (sign, color) in [(1.0, [255, 196, 38]), (-1.0, [80, 195, 255])] {
            let rgb = if invalid { [255, 65, 42] } else { color };
            let dir = front * sign;
            let edge = base + dir * (size.dot(front.abs()) * 0.5 + 0.025);
            self.visible.push(MarkFace::new(edge - side * (width * 0.5), side * width, Vec3::Y * size.y,
                15, Paint::new(rgb, 34, 245, 0.09)));
            let floor = edge + Vec3::Y * 0.035 + dir * 0.16;
            let (length, mask) = if sign > 0.0 { (1.15, 16) } else { (0.24, 15) };
            self.visible.push(MarkFace::new(floor - side * 0.8, side * 1.6, dir * length, mask,
                Paint::new(rgb, 242, 255, 0.04)));
        }
    }

    //在同一高度绘制矩形，边掩码可去掉与同区域邻格之间的接缝。
    pub fn ground(&mut self, min: IVec2, max: IVec2, y: f32, edges: u32, paint: Paint) {
        let size = (max - min + IVec2::ONE).as_vec2();
        self.visible.push(MarkFace::new(
            Vec3::new(min.x as f32, y, min.y as f32),
            Vec3::X * size.x,
            Vec3::Z * size.y,
            edges,
            paint,
        ));
    }
}
