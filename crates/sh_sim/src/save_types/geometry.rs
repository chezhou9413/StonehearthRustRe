use super::WorldDomainSnapshot;
use crate::building::{ConstructionPhase, SiteVoxel};
use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::building_template::{BuildMaterial, BuildVoxelKind, WallView};
use std::collections::HashMap;

//入房时按竣工建筑的原始顺序移交体素，存档和在建工地仍使用原结构。
#[derive(Debug, Clone)]
pub struct CompletedVoxels(Vec<Vec<SiteVoxel>>);

impl WorldDomainSnapshot {
    //已竣工的几何数据不参与后续增量比对，直接交给网络写线程。
    pub fn take_completed_voxels(&mut self) -> CompletedVoxels {
        CompletedVoxels(self.buildings.iter_mut().filter(|s| s.phase == ConstructionPhase::Completed)
            .map(|s| std::mem::take(&mut s.voxels)).collect())
    }

    //重建地图索引前将每栋建筑的体素放回原位，保留原有格子下标。
    pub fn restore_completed_voxels(&mut self, geometry: CompletedVoxels) -> Result<(), &'static str> {
        let mut rows = geometry.0.into_iter();
        for site in self.buildings.iter_mut().filter(|s| s.phase == ConstructionPhase::Completed) {
            if !site.voxels.is_empty() { return Err("sim.save_types.site_progress_mismatch"); }
            site.voxels = rows.next().ok_or("sim.save_types.site_progress_mismatch")?;
        }
        if rows.len() != 0 { return Err("sim.save_types.site_progress_mismatch"); }
        Ok(())
    }
}

//同一栋建筑的相同结构、颜色、材料和墙面只记录一次。
#[derive(Serialize, Deserialize)]
struct Geometry {
    palette: Vec<(u32, [f32; 3], BuildVoxelKind, BuildMaterial, WallView)>,
    cells: Vec<(IVec3, usize, bool, Option<u32>, f32)>,
}

impl Geometry {
    //按浮点位模式区分颜色，不量化蓝图或改变材质编号。
    fn pack(voxels: &[SiteVoxel]) -> Self {
        let mut palette = Vec::new();
        let mut indices = HashMap::new();
        let cells = voxels.iter().map(|v| {
            let key = (v.structure, v.color.map(f32::to_bits), v.kind as u8, v.mat, v.wall.normal, v.wall.base);
            let index = *indices.entry(key).or_insert_with(|| {
                palette.push((v.structure, v.color, v.kind, v.mat, v.wall));
                palette.len() - 1
            });
            (v.world_cell, index, v.placed, v.reserved_by, v.skip_until)
        }).collect();
        Self { palette, cells }
    }
}

impl Serialize for CompletedVoxels {
    //逐栋编码，临时调色板和格子列表只占一栋建筑的空间。
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(self.0.iter().map(|voxels| Geometry::pack(voxels)))
    }
}

impl<'de> Deserialize<'de> for CompletedVoxels {
    //在客机读线程校验调色板引用并还原方块。
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error;
        let sites = Vec::<Geometry>::deserialize(deserializer)?;
        let mut rows = Vec::with_capacity(sites.len());
        for site in sites {
            let mut voxels = Vec::with_capacity(site.cells.len());
            for (world_cell, index, placed, reserved_by, skip_until) in site.cells {
                let &(structure, color, kind, mat, wall) = site.palette.get(index)
                    .ok_or_else(|| D::Error::custom(sh_assets::i18n::tr("sim.save_types.site_progress_mismatch")))?;
                voxels.push(SiteVoxel { structure, world_cell, color, kind, mat, wall, placed, reserved_by, skip_until });
            }
            rows.push(voxels);
        }
        Ok(Self(rows))
    }
}
