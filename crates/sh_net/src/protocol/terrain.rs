use ironvoxel::stream::RegionBatch;
use sh_assets::i18n as lang;
use sh_sim::{GameWorld, VoxelMaterial, hydrology, world::TerrainEdits};

//每个局部格号关联材质、水量和地标色。入房、常规增量和慢连接追赶使用同一格式。
pub type Batch = RegionBatch<(u8, u8, Option<[u8; 3]>)>;

//同一帧采样水量，地形与经营增量按发送顺序应用。
pub(crate) fn capture(world: &GameWorld, cells: &TerrainEdits) -> Vec<Batch> {
    cells.batches(|p, &(mat, color)| {
        let mass = if mat.is_water() { hydrology::stored_mass(world, p) } else { 0 };
        (mat as u8, mass, color)
    })
}

//校验整批区域、材质和水量后才交给本机地形与水文系统。
pub(crate) fn apply(world: &mut GameWorld, pages: &[Batch]) -> Result<(), String> {
    let grid = world.terrain.grid();
    RegionBatch::apply(
        pages,
        |cell, &(raw, mass, _)| {
            let mat = VoxelMaterial::from_u8(raw);
            grid.contains(cell)
                && mat as u8 == raw
                && mass <= hydrology::MAX_WATER_MASS
                && (mat.is_water() || mass == 0)
        },
        |cell, &(raw, mass, color)| {
            let mat = VoxelMaterial::from_u8(raw);
            hydrology::apply_voxel_level(world, cell, mat, mass);
            if world.terrain.set_landmark_color(cell, color) {
                world.voxel_diffs.insert(cell, (mat, color));
            }
        },
    )
    .map_err(|key| format!("{} {:?}", lang::tr("sim.save.invalid_region"), key.0))
}
