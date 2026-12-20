use sh_assets::i18n::ExpectText as _;
use crate::calendar::TICKS_PER_HOUR;
use crate::traveler::departure;
use crate::voxel_world::VoxelWorld;
use crate::{CritterKind, GameWorld, LivestockKind, ResourceCatalog, SimEvent, WildCritter};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};

//波约日访客落地后寻找领地外的出口，保存时只记录速度、出口和离场期限。
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
pub(crate) enum PoyoVisit {
    Falling(f32),
    Leaving { exit: Option<IVec3>, deadline: u64 },
}

impl WildCritter {
    //尚未落地的个体不参与产蛋和牧场补栏。
    pub(crate) fn is_falling_poyo(&self) -> bool {
        matches!(self.poultry, Some(PoyoVisit::Falling(_)))
    }
}

impl PoyoVisit {
    //每步按当前位置下方的地表判断落地，只有需要寻路或移除时才交还世界处理。
    pub(crate) fn advance(self, bird: &mut WildCritter, terrain: &VoxelWorld, resources: &ResourceCatalog,
        now: u64, dt: f32) -> bool {
        match self {
            Self::Falling(speed) => {
                let rules = resources.town_bonuses();
                let fall = rules.poultry_gravity * dt;
                bird.pos[1] -= (speed + fall * 0.5) * dt;
                let floor = terrain.surface_y(bird.pos[0] as i32, bird.pos[2] as i32)
                    .expect_text("sim.wildlife.drop_point_boyogei_visitors_map") as f32 + 1.0;
                if bird.pos[1] > floor {
                    bird.poultry = Some(Self::Falling(speed + fall));
                    return false;
                }
                bird.pos[1] = floor;
                let deadline = now + u64::from(rules.poultry_depart_hours) * TICKS_PER_HOUR;
                bird.poultry = Some(Self::Leaving { exit: None, deadline });
                true
            }
            Self::Leaving { exit, deadline } => {
                if now >= deadline { return true; }
                if exit == Some(IVec3::splat(-1)) { return false; }
                let speed = bird.wild_move_speed(resources);
                bird.moving = crate::world_gameplay::step_along_voxel_path(
                    terrain, &mut bird.pos, &mut bird.yaw, &mut bird.path, speed, dt);
                bird.path.is_empty()
            }
        }
    }
}

impl GameWorld {
    //取营地、建筑和领地标记的实际边界，不能把访客落到其他玩家的领地。
    pub(crate) fn visit_poyo(&mut self, owner: u8) {
        let points = departure::territory(self, Some(owner));
        let Some(&first) = points.first() else { return };
        let (low, high) = points.iter().fold((first, first), |(lo, hi), &p| (lo.min(p), hi.max(p)));
        let size = high - low;
        let x = low.x + (self.next_rand_u32() % (size.x + 1) as u32) as i32;
        let z = low.y + (self.next_rand_u32() % (size.y + 1) as u32) as i32;
        let Some((pos, _)) = self.encounter_ground(x, z) else { return };
        let ground = Vec3::from_array(pos);
        if self.territory_at(ground) != owner { return; }
        let index = self.spawn_critter(CritterKind::Grazing(LivestockKind::Poyo), ground.floor().as_ivec3());
        let bird = &mut self.wild_critters[index];
        bird.pos[1] += f32::from(self.resources.town_bonuses().poultry_height);
        bird.poultry = Some(PoyoVisit::Falling(0.0));
    }

    //读档和道路受阻时先尝试原出口，无法离开的访客到期在原地播放离场效果。
    pub(crate) fn depart_poyo(&mut self, i: usize) {
        let bird = &self.wild_critters[i];
        let Some(PoyoVisit::Leaving { exit, deadline }) = bird.poultry else { return };
        let pos = Vec3::from_array(bird.pos);
        let start = pos.floor().as_ivec3();
        if self.tick_count >= deadline || exit == Some(start) {
            self.wild_critters.swap_remove(i);
            self.events.push(SimEvent::AnimalRenewed { pos });
            return;
        }
        let (goal, path) = match exit {
            Some(goal) => departure::reroute(self, start, goal),
            None => departure::route(self, start),
        };
        let bird = &mut self.wild_critters[i];
        bird.poultry = Some(PoyoVisit::Leaving { exit: Some(goal), deadline });
        bird.path = path.into();
    }
}
