use glam::{IVec3, Vec3};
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
                LandmarkSpawn::Ruin => {
                    let ruin = spec.ruin.as_ref().expect("遗迹场景需要构件定义");
                    let part = &ruin.rotations[(degrees / 90) as usize];
                    let center = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                    let camp = crate::EnemyCamp {
                        id: self.alloc_entity_id(), owner, kind: crate::CampKind::Ruin(color),
                        name: ruin.name.clone(), center, props: vec![crate::CampProp {
                            qb_path: part.model.clone(), offset: [0.0; 3], yaw, scale: part.scale,
                            hp: part.health, max_hp: part.health,
                        }],
                        raid_timer: 0.0, raid_interval: 0.0, crypt: None, peaceful_truce: false,
                        reward_gold: 0, stores: Vec::new(), stolen_loot: Vec::new(),
                    };
                    camp.set_camp_piece(&mut self.terrain, &data, 0, true);
                    self.campaigns.crypt_ruins.push(camp);
                    changed = true;
                }
                LandmarkSpawn::Wolf { sight, health } => {
                    let pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                    let mut wolf = self.make_hostile(crate::MonsterKind::Wolf, pos, 0);
                    wolf.yaw = yaw;
                    wolf.hp = health;
                    wolf.max_hp = health;
                    wolf.guard = Some(crate::combat::Guard { leash: sight, leave: None });
                    self.hostiles.push(wolf);
                    changed = true;
                }
                LandmarkSpawn::Flora(species) => {
                    let flora = &data.landmarks.flora[usize::from(species)];
                    let kind = HarvestKind::flora(species, flora, yaw);
                    if self.harvest_footprint_free(kind, cell) {
                        self.insert_harvest_node(kind, cell, yaw, flora.scale);
                        changed = true;
                    }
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
