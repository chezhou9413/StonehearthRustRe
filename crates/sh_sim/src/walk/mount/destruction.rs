use std::collections::{BTreeMap, HashSet};
use glam::{IVec3, Vec3};
use crate::{ConstructionPhase, GameWorld, VoxelMaterial, VoxelWorld};

impl GameWorld {
    //爆心到方块中心之间的水、基岩和其他实体会截断冲击，避免隔着受保护的墙掏空背面。
    pub(super) fn blast_drake_blocks(&mut self, owner: u8, pos: Vec3, radius: f32) -> bool {
        let min = (pos - radius).floor().as_ivec3();
        let max = (pos + radius).floor().as_ivec3();
        let mut cells = Vec::new();
        for y in min.y..=max.y {
            for z in min.z..=max.z {
                for x in min.x..=max.x {
                    let p = IVec3::new(x, y, z);
                    let delta = p.as_vec3() + 0.5 - pos;
                    if delta.length_squared() > radius * radius || !self.terrain.fixture_support_at(p) { continue; }
                    if VoxelWorld::trace_cells(pos, delta, delta.length(), |c| {
                        if c == p { return false; }
                        let mat = self.terrain.get(c.x, c.y, c.z);
                        mat.is_water() || mat == VoxelMaterial::Bedrock
                            || mat.is_air() && self.terrain.is_blocked(c.x, c.y, c.z)
                            || self.terrain.window_at(c).is_some() || self.terrain.door_cells.contains_key(&c)
                    }).is_none() { cells.push(p); }
                }
            }
        }
        !self.break_drake_blocks(owner, cells.into_iter()).is_empty()
    }

    //天然地形走开挖差分，已完工建筑按所有者分组拆格。施工中的体素仍由工单持有。
    pub(super) fn break_drake_blocks(&mut self, owner: u8, cells: impl Iterator<Item = IVec3>) -> HashSet<IVec3> {
        let mut ground = Vec::new();
        let mut sites = BTreeMap::<u32, HashSet<IVec3>>::new();
        for p in cells {
            let mat = self.terrain.get(p.x, p.y, p.z);
            if mat == VoxelMaterial::Bedrock || self.construction_at(p) { continue; }
            if mat.is_solid() {
                if self.props.iter().any(|prop| {
                    let (a, b) = prop.kind.bounds(prop.pos.floor().as_ivec3());
                    let above = p + IVec3::Y;
                    above.cmpge(a).all() && above.cmplt(b).all()
                }) { continue; }
                ground.push(p);
            } else if let Some(site) = self.buildings_at(p).find(|s| s.voxels.iter().any(|v| v.placed && v.world_cell == p))
                && site.owner == owner && site.phase == ConstructionPhase::Completed && !self.ceremony_in_building(site.id) {
                sites.entry(site.id).or_default().insert(p);
            }
        }
        let mut broken = HashSet::new();
        let safe = self.check_removal(&ground.iter().copied().collect()).is_ok();
        for p in ground {
            if !safe && self.check_removal(&HashSet::from([p])).is_err() { continue; }
            if self.set_terrain_voxel(p, VoxelMaterial::Air) { broken.insert(p); }
        }
        for (id, mut part) in sites {
            if self.check_removal(&part).is_err() {
                part.retain(|&p| self.check_removal(&HashSet::from([p])).is_ok());
            }
            if part.is_empty() { continue; }
            let i = self.building_index(id).unwrap();
            broken.extend(&part);
            self.burn_structure(i, part);
        }
        broken
    }
}
