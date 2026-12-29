use super::GameWorld;
use crate::{CritterKind, HarvestKind, voxel_world::VanillaWorldBlueprint};
use glam::IVec3;
use sh_assets::{modifiers::habitats::{Kind, Spawn}, native::abi::MapSpan};

impl GameWorld {
    //生态点只在新局消费，读档时由存档恢复原来的实体。
    pub(super) fn populate_habitats(&mut self, bp: &VanillaWorldBlueprint, markers: &[MapSpan]) {
        if markers.is_empty() { return; }
        let resources = self.resources.clone();
        let mut tables: [Vec<(u64, &Spawn)>; 4] = Default::default();
        for s in &resources.modifiers.map_ecology {
            if s.biome.as_ref().is_some_and(|v| v != &bp.biome_id) { continue; }
            let table = &mut tables[s.site as usize - 1];
            table.push((table.last().map_or(0, |r| r.0) + u64::from(s.weight), s));
        }
        let flora = &resources.vanilla.as_ref().unwrap().landmarks.flora;
        for s in markers {
            let table = &tables[s.habitat as usize - 1];
            let Some(&(weight, _)) = table.last() else { continue };
            let roll = u64::from(self.next_rand_u32()) * weight >> 32;
            let rule = table[table.partition_point(|r| r.0 <= roll)].1;
            let cell = IVec3::new(s.x.into(), i32::from(s.floor) + 1, s.z.into());
            let material = self.terrain.get(cell.x, cell.y, cell.z);
            if s.water != 0 && !material.is_water() || s.water == 0 && (!material.is_air()
                || !self.terrain.is_walkable(cell.x, cell.y, cell.z)) { continue; }
            match rule.kind {
                Kind::Plant => {
                    let def = &flora[rule.index as usize];
                    let yaw = (self.next_rand_u32() % 4) as f32 * std::f32::consts::FRAC_PI_2;
                    let kind = HarvestKind::flora(rule.index, def, yaw);
                    if self.harvest_footprint_free(kind, cell) { self.insert_harvest_node(kind, cell, yaw, def.scale); }
                }
                Kind::Creature => { self.spawn_critter(CritterKind::Modded(rule.index), cell); }
                Kind::Fish => self.spawn_swimmer(rule.index, false, None, cell),
            }
        }
    }
}
