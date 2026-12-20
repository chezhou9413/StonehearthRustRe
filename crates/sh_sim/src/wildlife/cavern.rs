use super::{CritterKind, GameWorld, IVec2, Vec3, discovery::Scenario};
use sh_assets::biomes::Habitat;
use crate::voxel_world::FEATURE_BLOCK_SIZE;

//按世界种子固定巢位和种群，探索顺序不改变群落类型。
fn nest_seed(seed: u32, pos: IVec2) -> u32 {
    let h = seed ^ (pos.x as u32).wrapping_mul(0x9e3779b9) ^ (pos.y as u32).wrapping_mul(0x85ebca6b);
    let h = (h ^ (h >> 16)).wrapping_mul(0x7feb352d);
    h ^ (h >> 15)
}

impl GameWorld {
    //未探索的巢只登记坐标，沿用地标的探索索引、落旗安全区和存档。
    pub(super) fn plan_cavern_nests(&mut self) {
        let step = FEATURE_BLOCK_SIZE as i32;
        let end = self.terrain.size_x() - step;
        for z in (step..end).step_by(FEATURE_BLOCK_SIZE) {
            for x in (step..end).step_by(FEATURE_BLOCK_SIZE) {
                let cell = IVec2::new(x, z);
                let draw = nest_seed(self.world_seed, cell);
                if draw % 3 != 0 { continue; }
                let at = cell + IVec2::new(3 + (draw >> 8) as i32 % 10, 3 + (draw >> 20) as i32 % 10);
                self.wildlife.pending.push(Some(Scenario::Cavern(at)));
            }
        }
    }

    //岸边优先分给亲水动物，较高的岩阶与低处的菌林各有自己的种群。
    pub(super) fn reveal_cavern_nest(&mut self, at: IVec2, owner: u8) {
        let Some(cell) = self.wildlife_ground(at, |_| true) else { return };
        let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let slot = self.biome.slot;
        let data = self.resources.clone();
        let cave = data.biomes[slot as usize].cavern.as_ref().unwrap();
        let floor = data.vanilla.as_ref().unwrap().terrain[slot as usize].plains_max();
        let habitat = if cell.y > floor + 1 { Habitat::Ridge }
            else if (-18..=18).step_by(3).any(|dx| self.terrain.get(cell.x + dx, floor - 1, cell.z).is_water()) {
                Habitat::Bank
            } else { Habitat::Grove };
        let roll = nest_seed(self.world_seed, at);
        let index = (roll >> 12) as usize;
        let guards = cave.guardians.iter().filter(|g| g.habitat == habitat);
        if self.game_mode != crate::GameModeKind::Peaceful && roll % 5 == 0
            && let Some(guard) = guards.clone().nth(index % guards.count().max(1))
            && self.players.iter().filter(|p| p.is_camp_placed)
                .all(|p| self.player_camp(p.player_id).distance_squared(pos) > (guard.leash + 32.0).powi(2))
        {
            self.spawn_encounter(owner, cell, &guard.entity, None);
            self.hostiles.last_mut().unwrap().guard = Some(crate::combat::Guard { leash: guard.leash, leave: None });
            return;
        }
        let group = cave.wildlife.iter().enumerate().filter(|(_, a)| a.habitat == habitat);
        let Some((i, animal)) = group.clone().nth(index % group.count().max(1)) else { return };
        let kind = CritterKind::Cavern { biome: slot, index: i as u8, base: animal.base };
        self.spawn_critter(kind, cell);
        for member in 1..animal.group {
            let off = i32::from(member);
            let next = IVec2::new(cell.x + (off * 3 % 7) - 3, cell.z + (off * 5 % 7) - 3);
            if let Some(p) = self.wildlife_ground(next, |p| p != cell && (p.y - cell.y).abs() <= 1) {
                self.spawn_critter(kind, p);
            }
        }
    }
}
