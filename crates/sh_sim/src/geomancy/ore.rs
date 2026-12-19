use glam::IVec3;
use crate::GameWorld;
use crate::voxel_world::VoxelMaterial;

impl GameWorld {
    //召唤矿脉使用同样的主矿体和分支形状，地形变化仍通过施法入口结算。
    pub(super) fn summon_ore(&mut self, cell: IVec3, mat: VoxelMaterial, count: [u32; 2],
        length: [u32; 2], radius: i32, lode: [u32; 2]) -> bool
    {
        let height = self.resources.construction_rules().mine_cell_height;
        let origin = cell - IVec3::Y * (height - 1);
        let slices = crate::voxel_world::ore::network(&mut self.rng_state, height, count, length, radius, lode);
        let mut placed = false;
        for slice in slices {
            for y in slice.lo.y..=slice.hi.y {
                for z in slice.lo.z..=slice.hi.z {
                    for x in slice.lo.x..=slice.hi.x {
                        let p = origin + IVec3::new(x, y, z);
                        let old = self.terrain.get(p.x, p.y, p.z);
                        if old.is_solid() {
                            //原版按矿带和地形是否相交结算，重复命中同种矿石仍消耗召唤石。
                            placed |= self.cast_cell(p, mat, None) || old == mat;
                        }
                    }
                }
            }
        }
        placed
    }
}
