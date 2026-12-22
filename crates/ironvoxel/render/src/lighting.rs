use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec4};
use std::ops::Range;

//行列各存两组位掩码，片元取交集就能得到所在分区的全部候选灯。
pub const SIDE: usize = 64;

//沿一个屏幕轴求视点到光球的两条切线。球跨过近裁剪面时保守覆盖全轴。
fn span(center: f32, depth: f32, radius: f32, focal: f32, near: f32) -> Range<usize> {
    if depth - radius <= near {
        return 0..SIDE;
    }
    let d = depth * depth - radius * radius;
    let extent = radius * (center * center + d * focal * focal).sqrt();
    let tile = |v: f32| (((v / d + 1.0) * (SIDE as f32 / 2.0)) as usize).min(SIDE - 1);
    tile(center * depth - extent)..tile(center * depth + extent) + 1
}

//只投影入选的光源，保留原来的近远顺序。屏幕纵轴从上向下增长。
pub fn project(lights: &[[f32; 4]], view_proj: Mat4, projection: Mat4, near: f32) -> ([[u32; 4]; SIDE], usize) {
    let mut masks = [[0; 4]; SIDE];
    let mut references = 0;
    for (i, &[x, y, z, radius]) in lights.iter().enumerate() {
        let p = view_proj * Vec4::new(x, y, z, 1.0);
        let cols = span(p.x, p.w, radius, projection.x_axis.x, near);
        let rows = span(-p.y, p.w, radius, projection.y_axis.y, near);
        let word = i / 32;
        let bit = 1u32 << (i % 32);
        references += cols.len() * rows.len();
        for mask in &mut masks[cols] {
            mask[word] |= bit;
        }
        for mask in &mut masks[rows] {
            mask[word + 2] |= bit;
        }
    }
    (masks, references)
}

//法线和灯芯到墙面的距离，以及以灯芯投影为原点的墙段中心和半尺寸。
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
pub struct WallShadow {
    pub plane: [f32; 4],
    pub bounds: [f32; 4],
}
