use glam::IVec3;
use sh_assets::vanilla::landmarks::LandmarkSpawn;

use crate::{GameWorld, HarvestKind, scheduler::place_owned_resource};

//同一颜色的标记可能散布在不同高度，原格和画刷转向都要保留。
pub(crate) struct Marker {
    pub cell: IVec3,
    pub color: [u8; 3],
    pub angle: i32,
}

impl GameWorld {
    //树种和采收物都由房主按权重抽取。只有一项时不消耗随机数。
    pub(crate) fn roll_landmark_drop<T: Copy>(&mut self, items: &[(u32, T)]) -> Option<T> {
        if let [(_, value)] = items { return Some(*value); }
        let total: u64 = items.iter().map(|(weight, _)| u64::from(*weight)).sum();
        if total == 0 { return None; }
        let mut ticket = (u64::from(self.next_rand_u32()) * total) >> 32;
        items.iter().find_map(|&(weight, value)| {
            if ticket < u64::from(weight) { return Some(value); }
            ticket -= u64::from(weight);
            None
        })
    }

    //先写完整地形，再让树干、摆件和水石登记碰撞。读档和客机从实体快照恢复，不重复抽取。
    pub(crate) fn place_landmark_entities(&mut self, owner: u8, markers: impl IntoIterator<Item = Marker>) -> bool {
        let Some(data) = self.resources.vanilla.clone() else { return false; };
        let mut changed = false;
        for Marker { cell, color, angle } in markers {
            if cell.y < 1 || self.terrain.is_blocked(cell.x, cell.y, cell.z)
                || self.furniture.iter().any(|f| f.built && f.cell == cell) { continue; }
            let spec = &data.landmarks.entities[&color];
            let Some(spawn) = self.roll_landmark_drop(&spec.choices) else { continue; };
            if spec.chance < 1.0 && self.next_rand_f32() >= spec.chance { continue; }
            let degrees = match spec.facing {
                Some(offset) => (angle + offset).rem_euclid(360),
                None => (self.next_rand_u32() >> 30) as i32 * 90,
            };
            let yaw = (degrees as f32).to_radians();
            match spawn {
                LandmarkSpawn::Flora(species) => {
                    let flora = &data.landmarks.flora[usize::from(species)];
                    let collision = flora.collision[(degrees / 90) as usize];
                    let kind = HarvestKind::Flora { species, tree: flora.tree, collision };
                    changed |= self.try_spawn_harvest_node(kind, cell, yaw, flora.scale);
                }
                LandmarkSpawn::Item(id) => {
                    place_owned_resource(self, id, cell, None, Some(owner));
                    changed = true;
                }
                LandmarkSpawn::Fixture(id) => {
                    let item = self.resources.get(id);
                    let blocks = item.meta.furniture.as_ref().is_some_and(|s| s.blocks_walk);
                    self.dev_instant_place_furniture(owner, item.uri.clone(), cell, yaw, blocks);
                    changed = true;
                }
            }
        }
        changed
    }
}
