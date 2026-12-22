//! IronVoxel 的体素核心。区块只保存数据，命中和表面规则由调用方提供。

//供宿主展示实际链接的引擎版本。
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod ai;
pub mod animation;
mod chunk;
pub mod coords;
pub mod ecs;
pub mod economy;
mod grid;
pub mod loading;
pub mod maps;
pub mod mesh;
pub mod modding;
pub mod model;
pub mod navigation;
pub mod physics;
pub mod profile;
mod ray;
pub mod region;
pub mod runtime;
pub mod spatial;
pub mod stream;
mod world;

pub use chunk::{CHUNK_SIZE, CHUNK_VOLUME, Chunk, cell_index};
pub use grid::ChunkGrid;
pub use maps::{MapId, SimulationRate, WorldManager};
pub use ray::{VoxelRayHit, trace_cells};
pub use world::{World, WorldId};
