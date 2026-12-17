use std::collections::HashMap;
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use crate::ecology::{CritterKind, WildCritter};
use crate::voxel_world::{FEAT_W, FEATURE_BLOCK_SIZE, FeatureCell, MAP_TILE, TerrainKind, VanillaWorldBlueprint};
use crate::world::GameWorld;

mod eggs;
mod poultry;
mod products;
pub(crate) use poultry::PoyoVisit;

const STEP: i32 = FEATURE_BLOCK_SIZE as i32;
const HABITATS: [&str; 4] = ["mountains", "forest", "plains", "foothills"];

//巢群在地图上只出现一次，存档只需记下尚未被发现的地点和动物。
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Nest {
    origin: IVec2,
    animals: Vec<CritterKind>,
}

//野外巢群为各城共享，搜寻进度按牧羊人单独记录。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Wildlife {
    nests: Vec<Nest>,
    eggs: HashMap<u32, eggs::EggClock>,
    poll: f32,
    pub searches: HashMap<u32, crate::animal_work::Search>,
}

//按原版实体别名区分无角鹿、有角鹿和鸟类等野外形态。
fn species(uri: &str) -> Option<CritterKind> {
    use CritterKind::*;
    Some(match uri {
        "stonehearth:rabbit" => Rabbit,
        "stonehearth:red_fox_wolf" => Fox,
        "stonehearth:racoon" => Raccoon,
        "stonehearth:squirrel" => Squirrel,
        "stonehearth:deer" => Deer,
        "stonehearth:deer_horned" => Caribou,
        "stonehearth:bitsy_ant" => BitsyAnt,
        "stonehearth:beetle" => Beetle,
        "stonehearth:doodles" => Doodles,
        "stonehearth:monsters:avian:duckduck" => DuckDuck,
        "stonehearth:monsters:avian:ostrich" => Ostrich,
        _ => { log::warn!("巢群中存在无法识别的野生动物 {uri}"); return None; }
    })
}

//山地优先于植被，其余地形上避开水面和已经占用的地貌格。
fn habitat(blueprint: &VanillaWorldBlueprint, p: IVec2) -> Option<usize> {
    let (x, z) = VanillaWorldBlueprint::world_to_feat(p.x, p.y);
    let index = x + z * FEAT_W;
    let kind = blueprint.terrain_kind_of(blueprint.elevation_map[index]);
    match (kind, blueprint.feature_map[index]) {
        (TerrainKind::Mountains, _) => Some(0),
        (_, FeatureCell::Tree(..)) => Some(1),
        (TerrainKind::Plains, FeatureCell::None) => Some(2),
        (TerrainKind::Foothills, FeatureCell::None) => Some(3),
        _ => None,
    }
}

impl GameWorld {
    //逐瓦片按栖息地格数计算巢数，余数是再生成一处的概率。
    pub(crate) fn place_wildlife_nests(&mut self, blueprint: &VanillaWorldBlueprint, offset: IVec2) {
        let Some(data) = self.resources.vanilla.clone() else { return };
        let catalog = &data.landmarks;
        let biome = self.biome.key();
        for z in (0..self.terrain.size_z()).step_by(MAP_TILE) {
            for x in (0..self.terrain.size_x()).step_by(MAP_TILE) {
                let mut sites: [Vec<IVec2>; 4] = Default::default();
                for dz in (0..MAP_TILE).step_by(FEATURE_BLOCK_SIZE) {
                    for dx in (0..MAP_TILE).step_by(FEATURE_BLOCK_SIZE) {
                        let p = IVec2::new(x + dx as i32, z + dz as i32);
                        if p.x + STEP > self.terrain.size_x() || p.y + STEP > self.terrain.size_z() { continue; }
                        if let Some(index) = habitat(blueprint, p + offset) { sites[index].push(p); }
                    }
                }
                for (index, positions) in sites.iter_mut().enumerate() {
                    let candidates: Vec<_> = catalog.wildlife.iter().filter(|nest| {
                        nest.habitats.iter().any(|h| h == HABITATS[index])
                            && (nest.biomes.is_empty() || nest.biomes.iter().any(|b| b.rsplit(':').next() == Some(biome)))
                    }).collect();
                    let total: u32 = candidates.iter().map(|s| s.weight).sum();
                    if total == 0 { continue; }
                    let mut count = positions.len() as f32 * catalog.wildlife_density;
                    while count > 0.0 && !positions.is_empty() {
                        if count < 1.0 && self.next_rand_f32() >= count { break; }
                        count -= 1.0;
                        let mut ticket = self.next_rand_u32() % total;
                        let nest = candidates.iter().find(|s| {
                            if ticket < s.weight { return true; }
                            ticket -= s.weight;
                            false
                        }).unwrap();
                        let origin = positions.swap_remove(self.next_rand_u32() as usize % positions.len());
                        let size = nest.min + self.next_rand_u32() % (nest.max - nest.min + 1);
                        let animals = (0..size).filter_map(|_| {
                            let i = self.next_rand_u32() as usize % nest.animals.len();
                            species(&nest.animals[i])
                        }).collect();
                        self.wildlife.nests.push(Nest { origin, animals });
                    }
                }
            }
        }
    }

    //原版发现范围为视野半径六十四格再外扩八格，任意玩家首次靠近时激活。
    pub(crate) fn reveal_wildlife(&mut self, dt: f32) {
        self.wildlife.poll += dt;
        if self.wildlife.poll < 1.0 { return; }
        self.wildlife.poll %= 1.0;
        self.step_eggs();
        if self.wildlife.nests.is_empty() { return; }
        let observers: Vec<_> = self.citizens.iter().map(|c| {
            let p = c.cell_pos();
            IVec2::new(p.x, p.z)
        }).collect();
        for i in (0..self.wildlife.nests.len()).rev() {
            let origin = self.wildlife.nests[i].origin;
            if observers.iter().any(|&p| (p - p.clamp(origin, origin + IVec2::splat(STEP - 1))).abs().max_element() <= 72) {
                let nest = self.wildlife.nests.swap_remove(i);
                self.reveal_nest(nest);
            }
        }
    }

    //等概率挑选不重复的小格，余下的边距分给最外侧一圈。
    fn reveal_nest(&mut self, nest: Nest) {
        let mut animals = nest.animals.into_iter();
        if animals.len() == 0 { return; }
        let n = (animals.len() as f32).sqrt().ceil() as i32;
        let span = STEP / n;
        let margin = STEP % n / 2;
        for index in 0..n * n {
            if self.next_rand_f32() >= animals.len() as f32 / (n * n - index) as f32 { continue; }
            let mut offset = |i: i32| {
                let lo = if i == 0 { 0 } else { i * span + margin };
                let hi = if i == n - 1 { STEP } else { (i + 1) * span + margin };
                lo + (self.next_rand_u32() % (hi - lo) as u32) as i32
            };
            let target = nest.origin + IVec2::new(offset(index % n), offset(index / n));
            let kind = animals.next().unwrap();
            if let Some(cell) = self.wildlife_ground(target) { self.spawn_critter(kind, cell); }
            if animals.len() == 0 { break; }
        }
    }

    //放置点不可站立时，在十六格内找最近的干燥地面。
    fn wildlife_ground(&self, target: IVec2) -> Option<IVec3> {
        for r in 0i32..=16 {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dz.abs()) != r { continue; }
                    let (x, z) = (target.x + dx, target.y + dz);
                    if let Some(y) = self.terrain.surface_y(x, z)
                        && self.terrain.is_dry_ground(x, z) && self.terrain.is_walkable(x, y + 1, z) {
                        return Some(IVec3::new(x, y + 1, z));
                    }
                }
            }
        }
        None
    }

    //自然巢群和牧羊人发现的动物共用生成流程，返回本次入场的数组下标。
    pub(crate) fn spawn_critter(&mut self, kind: CritterKind, cell: IVec3) -> usize {
        let id = self.alloc_entity_id();
        let pos = (cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array();
        let yaw = self.next_rand_f32() * std::f32::consts::TAU;
        self.wild_critters.push(WildCritter {
            pasture_visit: None,
            id, kind, growth_left: 0.0, wool_left: 0.0, pos, yaw, wander_target: pos,
            pet_of: None, pet: None, identity: None, handler: None, lure: None, poultry: None, hunt: None,
            idle_timer: 1.5 + (id % 3) as f32, anim_time: (id % 10) as f32 * 0.25,
            moving: false, path: Default::default(),
        });
        self.wild_critters.len() - 1
    }
}
