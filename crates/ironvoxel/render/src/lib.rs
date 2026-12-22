//! IronVoxel 图形运行时。负责窗口事件循环、图形设备、场景管线和网格上传。
pub mod camera;
pub mod display;
pub mod lighting;
pub mod mesh;
pub mod optics;
pub mod pipeline;
#[cfg(windows)]
pub mod play;
pub mod post;
mod reflection;
pub mod scene;
pub mod terrain;
pub mod timing;
pub mod viewport;

pub use display::run;
pub use mesh::{GpuMesh, InstancedDraw};

//场景、阴影、水面与体积光使用同一套帧参数。
pub const SCENE_SHADER: &str = concat!(include_str!("shader.wgsl"), "\n", include_str!("optics.wgsl"));

//游戏根据自己的图形设置选择渲染通道。
#[derive(Clone, Copy)]
pub struct Effects {
    pub ssao: bool,
    pub bloom: bool,
    pub smaa: bool,
    pub sharpness: f32,
    pub volume: bool,
    pub reflections: bool,
    pub mirror: bool,
}
