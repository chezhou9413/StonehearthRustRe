use super::SavedWorldBlob;
use glam::IVec3;
use ironvoxel::{ChunkGrid, MapId, stream::RegionKey};
use ironvoxel_io::regions::{RegionStore, Revision};
use sh_assets::i18n as lang;
use std::path::Path;

pub(super) type Edit = ([i32; 3], u8, Option<[u8; 3]>);

//槽名在存档入口统一校验，分区目录不采用外部存档中的任意路径。
pub(super) fn store(dir: &Path, slot: &str, seed: u32) -> RegionStore {
    RegionStore::new(&dir.join(format!("{slot}.regions")), MapId::HOME, seed.into())
}

//改动在后台按坐标排序，相同的地图不因哈希表遍历顺序而产生新文件。
pub(super) fn write(storage: &RegionStore, blob: &SavedWorldBlob) -> Result<Vec<Revision>, String> {
    blob.voxel_diffs
        .pages()
        .map(|(key, page)| {
            let mut edits: Vec<Edit> =
                page.iter().map(|(&i, &(mat, color))| (key.cell(i).unwrap().to_array(), mat as u8, color)).collect();
            edits.sort_unstable_by_key(|e| e.0);
            storage.snapshot(key, &edits).map_err(diagnostic)
        })
        .collect()
}

//应用前核对区域顺序、坐标、重复格与材质，防止错误地形进入导航或水流模拟。
pub(super) fn read(
    storage: &RegionStore,
    grid: ChunkGrid,
    revisions: &[Revision],
    mut apply: impl FnMut(IVec3, crate::voxel_world::VoxelMaterial, Option<[u8; 3]>),
) -> Result<(), String> {
    use crate::voxel_world::VoxelMaterial;
    let invalid = || lang::tr("sim.save.invalid_region").to_owned();
    let mut previous = None;
    for &revision @ (key, number) in revisions {
        if number == 0 || previous.is_some_and(|last| last >= key) {
            return Err(invalid());
        }
        previous = Some(key);
        let edits: Vec<Edit> = storage.read(revision).map_err(diagnostic)?;
        let mut prior = None;
        for (cell, material, color) in edits {
            let pos = IVec3::from_array(cell);
            let voxel = VoxelMaterial::from_u8(material);
            if !grid.contains(pos)
                || RegionKey::at(pos) != key
                || prior.is_some_and(|p| p >= cell)
                || voxel as u8 != material
            {
                return Err(invalid());
            }
            prior = Some(cell);
            apply(pos, voxel, color);
        }
    }
    Ok(())
}

//保留区域文件名和读写失败位置。
pub(super) fn diagnostic(reason: String) -> String {
    lang::trf("sim.save.region_io", &[format_args!("{reason}")])
}
