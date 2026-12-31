use glam::IVec3;
use sh_assets::vanilla::landmarks::{LandmarkFlora, vegetation::{Placement, PlantSite}};

use crate::{GameWorld, HarvestKind, voxel_world::{FEATURE_BLOCK_SIZE, TerrainKind, VanillaWorldBlueprint}};

const WIDTH: i32 = FEATURE_BLOCK_SIZE as i32;

impl GameWorld {
    //每天清晨在各城可达的野地补充本地植株。没有母株时也能重新长出。
    pub(super) fn replenish_wild_plants(&mut self) {
        let slot = self.biome.slot as usize;
        if !self.is_camp_placed || self.resources.biomes[slot].cavern.is_some() { return; }
        let resources = self.resources.clone();
        let Some(data) = &resources.vanilla else { return };
        let species = &data.vegetation[slot].wild_growth;
        if species.is_empty() { return; }
        let rule = &resources.harvesting.wild_growth;
        let [inner, outer] = rule.radii.map(i32::from);
        for i in 0..self.players.len() {
            if !self.players[i].is_camp_placed { continue; }
            let owner = self.players[i].player_id;
            let center = self.player_camp(owner);
            let regions: std::collections::HashSet<_> = self.citizens.iter()
                .filter(|c| c.work_player() == owner && !c.is_incapacitated()
                    && crate::ai::JobCapabilities::for_citizen(self, c).harvest)
                .map(|c| self.topology.region_of(c.cell_pos())).filter(|&r| r != 0).collect();
            if regions.is_empty() { continue; }
            //空间索引按桶取候选，隔山无法采到的菌群不占本城名额。
            let count = self.nearby_harvest_nodes(center, outer as f32).filter(|n| {
                matches!(n.kind, HarvestKind::Flora { species: id, .. } if species.contains(&id))
                    && (n.pos - center).with_y(0.0).length_squared() <= (outer * outer) as f32
                    && regions.contains(&self.topology.region_of(n.cell))
                    && self.terrain_explored_for(owner, n.pos)
            }).take(rule.limit as usize).count();
            let mut left = rule.daily.min(rule.limit - count as u8);
            //按地形特征格的边长限制每株的采样次数，地面不合适时不强行生成。
            for _ in 0..i32::from(left) * WIDTH {
                let dx = self.plant_coord(-outer, outer);
                let dz = self.plant_coord(-outer, outer);
                if !(inner * inner..=outer * outer).contains(&(dx * dx + dz * dz)) { continue; }
                let (x, z) = (center.x.floor() as i32 + dx, center.z.floor() as i32 + dz);
                let Some(y) = self.terrain.surface_y(x, z).map(|y| y + 1) else { continue };
                let cell = IVec3::new(x, y, z);
                if !super::is_farmable_terrain(self.terrain.get(x, y - 1, z))
                    || !self.terrain.get(x, y, z).is_air() || self.terrain.is_road(x, y, z)
                    || self.terrain.is_sheltered(x, y, z) || self.animal_zone_at(cell)
                    || !regions.contains(&self.topology.region_of(cell))
                    || !self.terrain_explored_for(owner, cell.as_vec3()) { continue; }
                let id = species[self.plant_coord(0, species.len() as i32 - 1) as usize];
                let plant = &data.landmarks.flora[id as usize];
                let yaw = (self.next_rand_u32() >> 30) as f32 * std::f32::consts::FRAC_PI_2;
                if self.try_spawn_harvest_node(HarvestKind::flora(id, plant, yaw), cell, yaw, plant.scale) {
                    left -= 1;
                    if left == 0 { break; }
                }
            }
        }
    }

    //在闭区间内抽取整数，使用随机数的高位避免连续坐标出现奇偶条纹。
    fn plant_coord(&mut self, low: i32, high: i32) -> i32 {
        low + ((u64::from(self.next_rand_u32()) * (high - low + 1) as u64) >> 32) as i32
    }

    //网格除不尽时把余量分给首尾两格，在各自允许的边距内抖动落点。
    fn plant_offset(&mut self, part: i32, spacing: i32, margin: i32) -> i32 {
        let half = WIDTH % spacing / 2;
        let start = if part == 0 { 0 } else { part * spacing + half };
        let end = if part + 1 == WIDTH / spacing { WIDTH } else { (part + 1) * spacing + half };
        if margin < 0 { return (start + end + 1) / 2; }
        let margin = margin.min((spacing - 1) / 2);
        self.plant_coord(start + margin, end - 1 - margin)
    }

    //按特征格中心的实际地势选择摆放规则，每个候选点独立检查地面。
    pub(super) fn place_vegetation(&mut self, bp: &VanillaWorldBlueprint, site: &PlantSite,
        plant: &LandmarkFlora, x: i32, z: i32) {
        let center_x = (x + WIDTH / 2).clamp(0, self.terrain.size_x() - 1);
        let center_z = (z + WIDTH / 2).clamp(0, self.terrain.size_z() - 1);
        let Some(center) = self.terrain.surface_y(center_x, center_z) else { return };
        let terrain = match bp.terrain_kind_of(center) {
            TerrainKind::Plains => 0,
            TerrainKind::Foothills => 1,
            TerrainKind::Mountains => 2,
            TerrainKind::Water => return,
        };
        let place = |world: &mut Self, dx: i32, dz: i32, radius: i32| {
            let (x, z) = (x + dx, z + dz);
            let Some(y) = world.terrain.surface_y(x, z) else { return; };
            if y <= 0 || world.terrain.get(x, y + 1, z).is_water()
                || !world.terrain.is_walkable(x, y + 1, z) { return; }
            if radius > 0 && (z - radius..=z + radius).any(|az|
                (x - radius..=x + radius).any(|ax| world.terrain.surface_y(ax, az) != Some(y))) {
                return;
            }
            let yaw = (world.next_rand_u32() >> 30) as f32 * std::f32::consts::FRAC_PI_2;
            let kind = HarvestKind::flora(site.species, plant, yaw);
            let cell = IVec3::new(x, y + 1, z);
            if world.try_spawn_harvest_node(kind, cell, yaw, plant.scale)
                && !plant.harvestable && let Some(step) = &plant.growth {
                let id = world.harvest_nodes.last().unwrap().id;
                world.schedule_plant_growth(id, cell, None, step);
            }
        };
        match site.placement[terrain] {
            Placement::Single { exclusion_radius, ground_radius } => {
                let dx = self.plant_offset(0, WIDTH, exclusion_radius);
                let dz = self.plant_offset(0, WIDTH, exclusion_radius);
                place(self, dx, dz, ground_radius);
            }
            Placement::Dense { grid_multiple, item_density, exclusion_radius } => {
                let spacing = (WIDTH as f32 / grid_multiple).floor() as i32;
                for row in 0..WIDTH / spacing {
                    for col in 0..WIDTH / spacing {
                        if self.next_rand_f32() >= item_density { continue; }
                        let dx = self.plant_offset(col, spacing, exclusion_radius);
                        let dz = self.plant_offset(row, spacing, exclusion_radius);
                        place(self, dx, dz, 0);
                    }
                }
            }
            Placement::Pattern { min_rows, max_rows, min_cols, max_cols, item_spacing, item_density } => {
                let mut rows = self.plant_coord(min_rows, max_rows);
                let mut cols = self.plant_coord(min_cols, max_cols);
                if self.next_rand_u32() >> 31 != 0 { std::mem::swap(&mut rows, &mut cols); }
                let left = (WIDTH - item_spacing * (cols - 1)) / 2;
                let top = (WIDTH - item_spacing * (rows - 1)) / 2;
                for row in 0..rows {
                    for col in 0..cols {
                        if self.next_rand_f32() <= item_density {
                            place(self, left + col * item_spacing, top + row * item_spacing, 0);
                        }
                    }
                }
            }
        }
    }
}
