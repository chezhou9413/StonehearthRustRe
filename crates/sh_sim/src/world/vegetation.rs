use glam::IVec3;
use sh_assets::vanilla::landmarks::{LandmarkFlora, vegetation::{Placement, PlantSite}};

use crate::{GameWorld, HarvestKind, voxel_world::{FEATURE_BLOCK_SIZE, TerrainKind, VanillaWorldBlueprint}};

const WIDTH: i32 = FEATURE_BLOCK_SIZE as i32;

impl GameWorld {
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
