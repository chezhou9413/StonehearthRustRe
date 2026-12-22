use std::{collections::HashSet, sync::Arc};
use glam::{IVec3, Quat, Vec3};
use sh_sim::GameWorld;
use crate::{model_cache::ModelCache, renderer::scene::SceneIndex};

//只保留漫步者周围的植物实体格，不把树冠写进居民的寻路图。
#[derive(Default)]
pub(super) struct Plants {
    stamp: Option<(IVec3, u64, u64, usize)>,
    nearby: Vec<(usize, usize)>,
    pub cells: Arc<HashSet<IVec3>>,
}

impl Plants {
    //跨区、采伐和换季时才重建。区域边缘留出出生、跳跃和下坐骑所需的余量。
    pub fn sync(&mut self, center: Vec3, world: &GameWorld, scene: &mut SceneIndex, models: &ModelCache) {
        let region = (center / 8.0).floor().as_ivec3();
        let stamp = (region, world.spatial.layout.nodes, models.landscape_revision(), world.harvest_nodes.len());
        if self.stamp != Some(stamp) {
            scene.sync_nodes(world, models);
            let mid = region.as_vec3() * 8.0 + Vec3::splat(4.0);
            let lo = mid - Vec3::splat(15.0);
            let hi = mid + Vec3::splat(15.0);
            let candidates = scene.nodes.ray_candidates(|a, b| a.cmple(hi).all() && b.cmpge(lo).all());
            self.nearby.clear();
            for i in candidates {
                let node = &world.harvest_nodes[i];
                if node.kind.is_tree() || node.collision_bounds().is_some() {
                    self.nearby.push((i, models.harvest_batch(node)));
                }
            }
            self.stamp = Some(stamp);
        } else if !self.nearby.iter().any(|&(i, batch)| models.harvest_batch(&world.harvest_nodes[i]) != batch) {
            return;
        }
        let cells = Arc::make_mut(&mut self.cells);
        cells.clear();
        for (i, batch) in &mut self.nearby {
            let node = &world.harvest_nodes[*i];
            *batch = models.harvest_batch(node);
            //树干、树枝、树叶沿用渲染模型的旋转和缩放，树冠下方的空隙仍可通行。
            if node.kind.is_tree() && let Some(points) = models.tree_surface(*batch) {
                let rotation = Quat::from_rotation_y(node.yaw);
                let mut last = IVec3::MIN;
                for &p in points {
                    let cell = (node.pos + rotation * (p * node.scale)).floor().as_ivec3();
                    if cell != last {
                        cells.insert(cell);
                        last = cell;
                    }
                }
            } else if let Some((min, end)) = node.collision_bounds() {
                for y in min.y..end.y {
                    for z in min.z..end.z {
                        for x in min.x..end.x { cells.insert(IVec3::new(x, y, z)); }
                    }
                }
            }
        }
    }
}
