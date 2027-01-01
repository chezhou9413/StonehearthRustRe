use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3, Vec3};
use sh_assets::building_template::{BuildVoxelKind, WallView};
use sh_assets::catalog::CatalogEntry;
use sh_sim::{ConstructionSite, PlacedFurniture};

use super::BuildingVision;
use crate::map_marks::MiningCut;

impl BuildingVision {
    //已建房屋和编辑草图共用同一套墙面剖切规则。
    pub(crate) fn visible(self, camera: IVec2, cell: IVec3, kind: BuildVoxelKind, wall: WallView) -> bool {
        match (self, kind) {
            (Self::Normal, _) => true,
            //独立墙块和墙上装饰也可能标为各自构件的底层，平面视图只保留楼面和通道。
            (Self::Flat, _) => matches!(kind, BuildVoxelKind::Floor | BuildVoxelKind::Road | BuildVoxelKind::Stairs),
            (_, BuildVoxelKind::Roof) => false,
            (Self::Xray, BuildVoxelKind::Wall | BuildVoxelKind::Column) => {
                let [nx, nz] = wall.normal;
                let delta = camera - IVec2::new(cell.x, cell.z);
                i32::from(nx) * delta.x + i32::from(nz) * delta.y <= 0
            }
            _ => true,
        }
    }
}

//缓存每栋建筑实际隐藏的体素，显示网格、蓝图和点选共用相同结果。
#[derive(Default)]
pub struct BuildingCut {
    pub whole_buildings: bool,
    pub visibility_revision: u64,
    sites: HashMap<u32, SiteCut>,
}

#[derive(Default)]
struct SiteCut {
    key: Option<(BuildingVision, IVec2, u64, bool)>,
    editing: bool,
    hidden: HashSet<IVec3>,
}

impl BuildingCut {
    //移除已经拆掉的工地遮罩。
    pub fn retain(&mut self, world: &sh_sim::GameWorld) {
        let before = self.sites.len();
        self.sites.retain(|&id, _| world.building_index(id).is_some());
        if before != self.sites.len() { self.visibility_revision += 1; }
    }

    //相机越过建筑墙面或地形视图改变时才重算遮罩。
    pub fn update(
        &mut self,
        site: &ConstructionSite,
        mode: BuildingVision,
        eye: Vec3,
        ground: &MiningCut,
        editing: bool,
    ) -> bool {
        let cut = self.sites.entry(site.id).or_default();
        //改建草图接管原房屋的绘制和点选，保留模拟世界中的实体与碰撞。
        if editing {
            if cut.editing && !site.mesh_dirty { return false; }
            cut.editing = true;
            cut.key = None;
            cut.hidden = site.voxels.iter().map(|v| v.world_cell).collect();
            self.visibility_revision += 1;
            return true;
        }
        cut.editing = false;
        let min = IVec2::new(site.origin.x, site.origin.z);
        let max = min + IVec2::new(site.size.x, site.size.z) - IVec2::ONE;
        let camera = if mode == BuildingVision::Xray {
            IVec2::new(eye.x.floor() as i32, eye.z.floor() as i32)
                .clamp(min - IVec2::ONE, max + IVec2::ONE)
        } else {
            IVec2::ZERO
        };
        let key = Some((mode, camera, ground.visibility_revision, self.whole_buildings));
        if key == cut.key && !site.mesh_dirty {
            return false;
        }
        cut.key = key;
        //切面没有碰到这栋楼时复用整栋网格，原本被遮住的楼层才需要恢复。
        if mode == BuildingVision::Normal && (self.whole_buildings || ground.unrestricted()
            || ground.clip_height().is_some_and(|h| site.origin.y + site.size.y - 1 <= h)) {
            let changed = !cut.hidden.is_empty();
            cut.hidden.clear();
            if changed { self.visibility_revision += 1; }
            return changed;
        }
        let mut changed = site.mesh_dirty && !cut.hidden.is_empty();
        if site.mesh_dirty { cut.hidden.clear(); }
        for v in &site.voxels {
            let cell = v.world_cell;
            let keep = (self.whole_buildings || ground.entity_visible(cell))
                && mode.visible(camera, cell, v.kind, v.wall);
            changed |= if keep { cut.hidden.remove(&cell) } else { cut.hidden.insert(cell) };
        }
        if changed { self.visibility_revision += 1; }
        changed
    }

    //返回当前网格生成与施工蓝图使用的隐藏格。
    pub fn cells(&self, id: u32) -> &HashSet<IVec3> {
        &self.sites[&id].hidden
    }

    //射线只在碰到现有建筑方块时查询该格是否隐藏。
    pub fn hidden(&self, world: &sh_sim::GameWorld, cell: IVec3) -> bool {
        world.buildings_at(cell).any(|site| self.sites.get(&site.id).is_some_and(|s| s.hidden.contains(&cell)))
    }

    //门窗和壁挂配件随所在墙面显隐，室内可移动家具保留在视野内。
    pub fn fixture_visible(&self, f: &PlacedFurniture, entry: Option<&CatalogEntry>) -> bool {
        f.building_id.is_none_or(|id| self.planned_fixture_visible(id, f.cell, entry))
    }

    //规划中的门窗与最终安装的实体共用墙体剖切规则。
    pub fn planned_fixture_visible(&self, id: u32, cell: IVec3, entry: Option<&CatalogEntry>) -> bool {
        let Some(site) = self.sites.get(&id) else {
            return true;
        };
        if site.editing { return false; }
        if !entry.is_some_and(|e| e.is_portal || e.is_wall_mounted) {
            return true;
        }
        match site.key.map(|k| k.0) {
            Some(BuildingVision::Flat) => false,
            Some(BuildingVision::Xray) => {
                ![IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z]
                    .iter()
                    .any(|&side| {
                        (0..=1).any(|dy| site.hidden.contains(&(cell + side + IVec3::Y * dy)))
                    })
            }
            _ => true,
        }
    }
}
