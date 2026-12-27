use sh_assets::i18n::ExpectText as _;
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

    //地标中的发光点独立于城镇人口，随城镇存档同步。
    pub fn landmark_lights(&self, owner: u8) -> &[[f32; 3]] {
        &self.town(owner).story.gm.night_lights
    }

    //入夜后居民和渲染器按同一序号取位置，跨午夜仍然指向原来的一群萤火虫。
    pub fn night_swarm(&self, owner: u8, index: usize) -> Option<Vec3> {
        let day = self.calendar.total_day().wrapping_sub(u32::from(self.calendar.hour < 12.0));
        let seed = self.world_seed ^ day.wrapping_mul(2654435761) ^ u32::from(owner).rotate_left(16);
        let roll = seed.wrapping_add(index as u32).wrapping_mul(747796405).rotate_left(11);
        let angle = (roll & 65535) as f32 * std::f32::consts::TAU / 65536.0;
        let r = 16.0 + (roll >> 16) as f32 / 4096.0;
        let at = self.player_camp(owner) + Vec3::new(angle.cos(), 0.0, angle.sin()) * r;
        let y = self.terrain.surface_y(at.x.floor() as i32, at.z.floor() as i32)?;
        Some(Vec3::new(at.x, (y + 1) as f32, at.z))
    }

    //野兽只驻守一天，巢穴被拆除后不再补充。
    pub(crate) fn step_landmark_guards(&mut self, owner: u8) {
        if self.game_mode == crate::embark::GameModeKind::Peaceful { return; }
        let now = self.calendar.elapsed_days as f32 * 24.0 + self.calendar.hour;
        for i in 0..self.campaigns.crypt_ruins.len() {
            let camp = &mut self.campaigns.crypt_ruins[i];
            if camp.owner != owner || camp.raid_interval == 0.0 || camp.raid_timer > now { continue; }
            let crate::CampKind::Ruin(color) = camp.kind else { continue };
            let spec = &self.resources.vanilla.as_ref().unwrap().landmarks.entities[&color];
            let Some(unit) = spec.ruin.as_ref().and_then(|r| r.guard) else { continue };
            let leave = now + camp.raid_interval;
            camp.raid_timer = leave;
            let center = camp.center;
            let mut beast = self.make_hostile(crate::gm::waves::battle_kind(unit), center, 0, None);
            beast.guard = Some(crate::combat::Guard { leash: 24.0, leave: Some(leave) });
            self.hostiles.push(beast);
        }
    }

    //先写完整地形，再让树干、摆件和水石登记碰撞。读档和客机从实体快照恢复，不重复抽取。
    pub(crate) fn place_landmark_entities(&mut self, caster: Option<u8>, markers: impl IntoIterator<Item = Marker>) -> bool {
        let Some(data) = self.resources.vanilla.clone() else { return false; };
        let owner = caster.unwrap_or(0);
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
                LandmarkSpawn::NightLight => {
                    let pos = (cell.as_vec3() + Vec3::splat(0.5)).to_array();
                    self.town_mut(owner).story.gm.night_lights.push(pos);
                    changed = true;
                }
                LandmarkSpawn::Ruin => {
                    let ruin = spec.ruin.as_ref().expect_text("sim.geomancy.relic_scene_needs_definition_building");
                    let part = &ruin.rotations[(degrees / 90) as usize];
                    let center = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                    let camp = crate::EnemyCamp {
                        id: self.alloc_entity_id(), owner, kind: crate::CampKind::Ruin(color),
                        name: ruin.name.clone(), center, props: vec![crate::CampProp {
                            qb_path: part.model.clone(), offset: [0.0; 3], yaw, scale: part.scale,
                            hp: part.health, max_hp: part.health,
                        }],
                        raid_timer: 0.0, raid_interval: if ruin.guard.is_some() { 24.0 } else { 0.0 }, crypt: None, peaceful_truce: false,
                        reward_gold: 0, store_slots: Vec::new(), stolen_loot: Vec::new(),
                    };
                    camp.set_camp_piece(&mut self.terrain, &data, 0, true);
                    self.campaigns.crypt_ruins.push(camp);
                    if ruin.guard.is_some() { self.step_landmark_guards(owner); }
                    changed = true;
                }
                LandmarkSpawn::Wolf { sight, health } => {
                    let pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
                    let mut wolf = self.make_hostile(crate::MonsterKind::Wolf, pos, 0, None);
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
                    if caster.is_some() {
                        place_owned_resource(self, id, cell, Default::default(), caster);
                    } else {
                        self.place_unclaimed_loot(id, cell, Default::default());
                    }
                    changed = true;
                }
                LandmarkSpawn::Fixture(id) => {
                    let item = self.resources.get(id);
                    let blocks = item.meta.furniture.as_ref().is_some_and(|s| s.blocks_walk);
                    let index = self.furniture.len();
                    self.dev_instant_place_furniture(owner, item.uri.clone(), cell, yaw, blocks);
                    if caster.is_none() {
                        self.furniture[index].delivery = crate::installation::Delivery::Landmark;
                    }
                    changed = true;
                }
            }
        }
        changed
    }
}
