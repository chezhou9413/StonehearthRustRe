use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet};
use glam::{IVec2, IVec3, Vec3};
use serde::{Deserialize, Serialize};
use crate::ecology::{CritterKind, WildCritter};
use sh_assets::vanilla::landmarks::ScenarioKind;
use crate::voxel_world::scenery::Site;
use crate::world::GameWorld;

mod discovery;
mod cavern;
mod aquatic;
mod eggs;
mod hives;
mod poultry;
mod products;
pub(crate) use poultry::PoyoVisit;

//场景由各城共享，搜寻进度按牧羊人单独记录。
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(crate) struct Wildlife {
    pending: Vec<Option<discovery::Scenario>>,
    #[serde(skip)]
    grid: discovery::Grid,
    eggs: HashMap<u32, eggs::EggClock>,
    pub(crate) roe: std::collections::BTreeMap<u32, aquatic::Roe>,
    pub(crate) hives: std::collections::BTreeMap<u32, hives::Colony>,
    poll: f32,
    pub searches: HashMap<u32, crate::animal_work::Search>,
}

//按实体别名区分无角鹿、有角鹿和鸟类等野外形态。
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
        _ => return None,
    })
}

impl GameWorld {
    //挖空地面或拆掉楼板后，动物从落点重新找路。空降中的波约沿用自己的落地动作。
    pub(crate) fn settle_animals(&mut self, stands: Option<&HashSet<IVec3>>) {
        let land = |pos: &mut [f32; 3], stationary: bool| {
            let cell = crate::world_gameplay::standing_cell(Vec3::from_array(*pos));
            //跨阶中断时按脚底选择楼层，不能从台面内部向下穿过楼板。
            if !stands.map_or(stationary, |cells| cells.contains(&cell))
                || self.terrain.is_solid_support(cell.x, cell.y, cell.z)
                || self.terrain.is_ladder(cell.x, cell.y, cell.z)
                || self.terrain.is_deep_water_swim(cell.x, cell.y, cell.z) { return false; }
            let y = self.terrain.landing_y(cell);
            if y == cell.y { return false; }
            pos[1] = y as f32;
            true
        };
        let mut lost = Vec::new();
        for (i, w) in self.wild_critters.iter_mut().enumerate() {
            if matches!(w.kind, CritterKind::Aquatic { .. }) || w.is_falling_poyo()
                || !land(&mut w.pos, w.path.is_empty()) { continue; }
            if w.pos[1] == 0.0 { lost.push(i); continue; }
            w.path.clear();
            w.moving = false;
            w.escaping = false;
            w.idle_timer = 0.0;
            if let Some(pet) = &mut w.pet { pet.landed(); }
        }
        let mut removed = !lost.is_empty();
        self.livestock.retain_mut(|a| {
            if !land(&mut a.pos, a.path.is_empty()) { return true; }
            if a.pos[1] == 0.0 { removed = true; return false; }
            a.path.clear();
            a.moving = false;
            a.idle_timer = 0.0;
            true
        });
        for i in lost.into_iter().rev() {
            let w = &self.wild_critters[i];
            if let Some(owner) = self.pet_owner(w) { self.release_pet(owner.owner, w.id); }
            self.wild_critters.swap_remove(i);
        }
        if removed {
            self.reconcile_animal_work();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //千分比的整数部分直接结算，仅在存在小数部分时推进随机状态。
    pub(crate) fn animal_rolls(&mut self, rate: u16) -> u16 {
        rate / 1000 + u16::from(rate % 1000 != 0 && self.next_rand_u32() % 1000 < u32::from(rate % 1000))
    }

    //巢穴里的牧场动物直接使用成年阶段，野兔保留本体的狩猎和驯养行为。
    fn nest_species(&self, uri: &str) -> Option<CritterKind> {
        species(uri).or_else(|| {
            let index = self.resources.habitats.species.iter().position(|s| s == uri)?;
            Some(CritterKind::Grazing(crate::LivestockKind::from_u8(index as u8)))
        })
    }

    //孵化计时与野外场景发现共用一次轮询。
    pub(crate) fn reveal_wildlife(&mut self, dt: f32) {
        self.wildlife.poll += dt;
        if self.wildlife.poll < 1.0 { return; }
        self.wildlife.poll %= 1.0;
        self.settle_animals(None);
        self.step_eggs();
        self.step_roe();
        self.step_hives();
        self.discover_scenery();
    }

    //洞穴只在首次发现时开挖，所有地层变化使用与地术师相同的存档和联机差分。
    fn activate_scenario(&mut self, site: Site, owner: u8) {
        let data = self.resources.vanilla.clone().expect_text("sim.wildlife.activate_scene_requires_scene_catalogues");
        let spec = &data.landmarks.entries[site.index];
        let (count, footprint) = match &spec.kind {
            ScenarioKind::Brush { .. } => {
                let shape = self.terrain.reveal_shapes[&site.index].clone();
                let Some(origin) = site.center(&self.terrain, spec.size) else { return };
                let below = self.terrain.get(origin.x, origin.y - 1, origin.z);
                self.cast_landmark(owner, &shape, origin, site.angle, below);
                return;
            }
            ScenarioKind::Nest { count, .. } => (*count, 1),
            ScenarioKind::Cluster { count, footprint, .. } => (*count, *footprint),
        };
        let mut left = count[0] + self.next_rand_u32() % (count[1] - count[0] + 1);
        let spacing = (spec.size.min_element() / (left as f32).sqrt().ceil() as i32).max(1);
        let grid = spec.size / spacing;
        let margin = (spec.size % IVec2::splat(spacing)) / 2;
        for index in 0..grid.x * grid.y {
            if self.next_rand_f32() >= left as f32 / (grid.x * grid.y - index) as f32 { continue; }
            let mut offset = |i: i32, n: i32, pad: i32, size: i32| {
                let lo = if i == 0 { 0 } else { i * spacing + pad };
                let hi = if i == n - 1 { size } else { (i + 1) * spacing + pad };
                let edge = (footprint / 2).min((hi - lo - 1) / 2);
                lo + edge + (self.next_rand_u32() % (hi - lo - 2 * edge) as u32) as i32
            };
            let target = site.origin + IVec2::new(
                offset(index % grid.x, grid.x, margin.x, spec.size.x),
                offset(index / grid.x, grid.y, margin.y, spec.size.y),
            );
            match &spec.kind {
                ScenarioKind::Nest { animals, .. } => {
                    let uri = &animals[self.next_rand_u32() as usize % animals.len()];
                    if let Some(kind) = self.nest_species(uri) {
                        let rate = self.resources.habitats.wild[self.biome.slot as usize].get(uri).copied().unwrap_or(1000);
                        if let Some(cell) = self.wildlife_ground(target, |_| true) {
                            for _ in 0..self.animal_rolls(rate) { self.spawn_critter(kind, cell); }
                        }
                    } else if let Some(&id) = data.landmarks.gathering.get(uri) {
                        let flora = &data.landmarks.flora[id as usize];
                        let yaw = (self.next_rand_u32() >> 30) as f32 * std::f32::consts::FRAC_PI_2;
                        let kind = crate::HarvestKind::flora(id, flora, yaw);
                        if let Some(cell) = self.wildlife_ground(target, |c| self.harvest_site_free(kind, c)) {
                            self.insert_harvest_node(kind, cell, yaw, flora.scale);
                        }
                    } else if !self.spawn_aquatic_nest(uri, target) {
                        log::warn!("{}", lang::trf("sim.wildlife.unidentified_wildlife_nest", &[format_args!("{uri}")]));
                    }
                }
                ScenarioKind::Cluster { species, .. } => {
                    let id = species[self.next_rand_u32() as usize % species.len()];
                    let flora = &data.landmarks.flora[id as usize];
                    let yaw = (self.next_rand_u32() >> 30) as f32 * std::f32::consts::FRAC_PI_2;
                    let kind = crate::HarvestKind::flora(id, flora, yaw);
                    if let Some(cell) = self.wildlife_ground(target, |c| self.harvest_site_free(kind, c)) {
                        self.insert_harvest_node(kind, cell, yaw, flora.scale);
                    }
                }
                ScenarioKind::Brush { .. } => unreachable!(),
            }
            left -= 1;
            if left == 0 { break; }
        }
    }

    //放置点不可站立时，在十六格内找最近的干燥地面。
    fn wildlife_ground(&self, target: IVec2, fits: impl Fn(IVec3) -> bool) -> Option<IVec3> {
        for r in 0i32..=16 {
            for dz in -r..=r {
                for dx in -r..=r {
                    if dx.abs().max(dz.abs()) != r { continue; }
                    let (x, z) = (target.x + dx, target.y + dz);
                    if let Some(y) = self.terrain.surface_y(x, z)
                        && self.terrain.is_dry_ground(x, z) && self.terrain.is_walkable(x, y + 1, z) {
                        let cell = IVec3::new(x, y + 1, z);
                        if fits(cell) { return Some(cell); }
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
            pet_of: None, pet: None, identity: None, handler: None, lure: None, poultry: None, hunt: None, summon: None, escaping: false,
            idle_timer: 1.5 + (id % 3) as f32, anim_time: (id % 10) as f32 * 0.25,
            moving: false, path: Default::default(),
        });
        self.wild_critters.len() - 1
    }
}
