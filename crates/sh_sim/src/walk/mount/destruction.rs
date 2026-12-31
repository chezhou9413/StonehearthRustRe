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
        !self.break_blocks(Some(owner), cells.into_iter()).is_empty()
    }

    //龙焰只能破坏自己的建筑，轨道炮没有阵营豁免。天然地形沿用开挖差分。
    pub(crate) fn break_blocks(&mut self, owner: Option<u8>, cells: impl Iterator<Item = IVec3>) -> HashSet<IVec3> {
        let mut ground = Vec::new();
        let mut sites = BTreeMap::<u32, HashSet<IVec3>>::new();
        for p in cells {
            let mat = self.terrain.get(p.x, p.y, p.z);
            if mat == VoxelMaterial::Bedrock || (mat.is_solid() || owner.is_some()) && self.construction_at(p) { continue; }
            if mat.is_solid() {
                if self.props.iter().any(|prop| {
                    let (a, b) = prop.kind.bounds(prop.pos.floor().as_ivec3());
                    let above = p + IVec3::Y;
                    above.cmpge(a).all() && above.cmplt(b).all()
                }) { continue; }
                ground.push(p);
            } else {
                for site in self.buildings_at(p) {
                    if owner.is_none_or(|o| site.owner == o && site.phase == ConstructionPhase::Completed)
                        && matches!(site.work_phase(), ConstructionPhase::Completed | ConstructionPhase::Building
                            | ConstructionPhase::PlacingFixtures | ConstructionPhase::TeardownScaffolding) {
                        sites.entry(site.id).or_default().insert(p);
                    }
                }
            }
        }
        let mut broken = HashSet::new();
        let mut allowed = ground.iter().copied().collect();
        self.protect_blast_supports(&mut allowed);
        for p in ground {
            if allowed.contains(&p) && self.set_terrain_voxel(p, VoxelMaterial::Air) { broken.insert(p); }
        }
        for (id, candidates) in sites {
            if self.ceremony_in_building(id) { continue; }
            let i = self.building_index(id).unwrap();
            //同一栋房只扫一遍实际砌块，不按每个命中格重复查整张蓝图。
            let mut part = self.buildings[i].voxels.iter()
                .filter(|v| v.placed && candidates.contains(&v.world_cell)).map(|v| v.world_cell).collect();
            self.protect_blast_supports(&mut part);
            if part.is_empty() { continue; }
            broken.extend(&part);
            if self.buildings[i].phase == ConstructionPhase::Completed {
                if owner.is_none() { self.buildings[i].original_ground.retain(|(p, _)| !part.contains(p)); }
                self.burn_structure(i, part);
            } else {
                self.blast_site(i, part);
            }
        }
        broken
    }
}
