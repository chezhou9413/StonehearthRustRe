use super::{AppealProbe, Layer, GameWorld, IVec2, IVec3};
use sh_assets::vanilla::constants::HeatLevel;

impl AppealProbe {
    //按模组的顺序选择读数区间。
    pub(super) fn level(levels: &[HeatLevel], value: f32) -> &HeatLevel {
        levels.iter().find(|level| value <= level.max).unwrap_or_else(|| levels.last().unwrap())
    }

    //矿石沿鼠标切层向下取样，按深度衰减并限制最大热度。
    pub(super) fn survey(&mut self, world: &GameWorld, center: IVec3) {
        let data = world.resources.vanilla.as_ref().unwrap();
        let Some((ore, wild)) = &data.constants.heatmaps else { return };
        self.origin = Some(center);
        self.tiles.clear();
        let radius = if self.layer == Layer::Ore { ore.sample_radius } else { wild.sample_radius };
        let origin = IVec2::new(center.x, center.z);
        let field = (self.layer == Layer::Wilderness).then(|| world.wilderness_field(origin, center.y + 1, radius));
        for z in -radius..=radius {
            for x in -radius..=radius {
                let cell = origin + IVec2::new(x, z);
                if !world.terrain.in_bounds(cell.x, center.y, cell.y) { continue; }
                let (value, color) = if let Some(scores) = &field {
                    if x*x + z*z > radius*radius { continue; }
                    let index = (z + radius) * (radius * 2 + 1) + x + radius;
                    let value = scores[index as usize] as f32 / wild.sample_denominator;
                    (value, Self::level(&wild.levels, value).heatmap_color)
                } else {
                    let mut heat = 0.0f32;
                    for depth in 0..=ore.base_depth.min(center.y) {
                        let mat = world.terrain.get(cell.x, center.y - depth, cell.y);
                        if mat.ore_key(&data.landmarks).is_some() {
                            heat += 1.0 / (depth as f32).max(0.1);
                            if heat >= 3.0 { break; }
                        }
                    }
                    let heat = (heat.min(3.0) * 100.0).round() / 100.0;
                    (heat, [255, 128, 0, (heat * 85.0) as u8])
                };
                if cell == origin { self.value = (value * 1000.0).round() / 1000.0; }
                if color[3] > 0 { self.tiles.push((cell, color)); }
            }
        }
    }
}
