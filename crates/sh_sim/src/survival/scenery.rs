use glam::Vec3;

use crate::{FarmPlotState, GameWorld, HarvestKind, PropKind};

impl GameWorld {
    //植物与岩石使用当前群系实体。荆棘的生长阶段分别使用芽、茎和成株的分值。
    pub(crate) fn harvest_appeal(&self, kind: HarvestKind) -> f32 {
        let rules = &self.resources.mood_rules().appeal;
        match kind {
            HarvestKind::EvilRoot => rules.evil_root,
            HarvestKind::Bramble(0) => rules.bramble[0],
            HarvestKind::Bramble(1 | 2) => rules.bramble[1],
            HarvestKind::Bramble(_) => rules.bramble[2],
            _ => kind.landscape(&self.resources, self.biome).map_or(0.0, |node| node.appeal),
        }
    }

    //居民和热图共用周围景物。热图一次取多格候选，居民再按自己的视点核对球形范围。
    pub fn visit_scenery_appeal(&self, eye: Vec3, extent: i32, mut visit: impl FnMut(Vec3, f32)) {
        let rules = &self.resources.mood_rules().appeal;
        let near = |pos: Vec3| (pos - eye).abs().max_element() <= extent as f32;
        for prop in &self.props {
            if !near(prop.pos) { continue; }
            let value = match prop.kind {
                PropKind::CampStandard => rules.camp_standard,
                PropKind::Firepit => prop.hearth_uri.as_deref().and_then(|uri| self.resources.find(uri))
                    .map_or(rules.firepit, |id| self.resources.get(id).meta.appeal),
            };
            if value != 0.0 { visit(prop.pos, value); }
        }
        for node in self.nearby_harvest_nodes(eye, extent as f32) {
            if !near(node.pos) { continue; }
            let value = self.harvest_appeal(node.kind);
            if value != 0.0 { visit(node.pos, value); }
        }
        let center = glam::IVec2::new(eye.x.floor() as i32, eye.z.floor() as i32);
        //田格按区域连续排列，只访问与采样范围相交的田，稀疏布局仍按实际田格计算。
        let plots = self.farm_zones.iter().filter(|zone| {
            let p = center - zone.origin_xz;
            (zone.y as f32 - eye.y).abs() <= extent as f32 &&
                p.min_element() >= -extent && (p - zone.size_xz).max_element() < extent
        }).flat_map(|z| &self.farm_plots[crate::farming::plot_indices(&self.farm_plots, z.id)]);
        for plot in plots {
            let pos = plot.world_center();
            if !near(pos) { continue; }
            let crop = match plot.state {
                FarmPlotState::Growing { crop, .. } | FarmPlotState::Mature { crop, .. }
                | FarmPlotState::Renewing { crop, .. } | FarmPlotState::Withered { crop } => crop,
                _ => continue,
            };
            let value = self.crops.get(crop).field_appeal;
            if value != 0.0 { visit(pos, value); }
        }
    }
}
