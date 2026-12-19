use crate::ui::SelectedTarget;
use glam::{IVec3, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, HarvestKind, VoxelRayHit};

impl super::RunningState {
    //离开视野时取消追踪，认领和放归时保留同一个体的选中框。
    pub(super) fn sync_selected_unit(&mut self) {
        let id = match self.selected {
            Some(SelectedTarget::Hostile(id)) => {
                if !self.world.hostiles.iter().any(|m| m.id == id && m.hp > 0.0 && self.world.hostile_in_view(m)) {
                    self.selected = None;
                }
                return;
            }
            Some(SelectedTarget::WildCritter(id) | SelectedTarget::Livestock(id)) => id,
            _ => return,
        };
        self.selected = if self.world.livestock.iter().any(|a| a.id == id) {
            Some(SelectedTarget::Livestock(id))
        } else {
            self.world.wild_critters.iter().any(|w| w.id == id && self.world.wildlife_in_view(w))
                .then_some(SelectedTarget::WildCritter(id))
        };
    }

    //进攻旗落在最先命中的墙面底格。保留实际命中距离，墙前的敌人仍可选中。
    pub(super) fn pick_attack_surface(&self, origin: Vec3, dir: Vec3, mut hit: Option<VoxelRayHit>) -> Option<VoxelRayHit> {
        for camp in self.world.camp_scenery().filter(|c| c.has_layout() && !c.peaceful_truce) {
            let data = self.world.resources.vanilla.as_ref().expect("营地需要战役数据");
            for (part, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 || camp.is_decoration(data, part) { continue; }
                let base = camp.prop_world_pos(&self.world.terrain, part);
                if !self.world.terrain_explored(base) || !self.renderer.mining_cut.entity_visible(base.floor().as_ivec3()) { continue; }
                for (lo, hi) in camp.piece_boxes(data, part) {
                    let Some(distance) = ray_box_hit(origin, dir, lo.as_vec3(), hi.as_vec3()) else { continue };
                    if distance >= hit.map_or(self.camera.far, |h| h.distance) { continue; }
                    let mut cell = (origin + dir * distance).floor().as_ivec3().clamp(lo, hi - IVec3::ONE);
                    cell.y = lo.y;
                    hit = Some(VoxelRayHit { cell, normal: IVec3::ZERO, distance });
                }
            }
        }
        hit
    }
}

//按射线进入可见实体的距离择近，地形和已砌筑的建筑体素会遮挡其后的目标。
pub(super) fn pick_world_target(
    world: &GameWorld,
    assets: &AssetDatabase,
    renderer: &crate::renderer::VulkanRenderer,
    models: &crate::model_cache::ModelCache,
    display_time: f32,
    origin: Vec3,
    dir: Vec3,
    ground: Option<VoxelRayHit>,
    far: f32,
) -> Option<SelectedTarget> {
    let limit = ground.map_or(far, |hit| hit.distance);
    let within_ray = |min, max| ray_box_hit(origin, dir, min, max).is_some_and(|t| t <= limit);
    let mut nearest = limit;
    let mut selected = None;
    let mut consider = |target, distance: Option<f32>| {
        if let Some(t) = distance
            && t <= nearest
        {
            nearest = t;
            selected = Some(target);
        }
    };
    for (pi, party) in world.town(world.viewer).parties.iter().enumerate() {
        if let Some(pos) = party.order.target_pos()
            && renderer.mining_cut.entity_visible(pos.floor().as_ivec3())
        {
            consider(
                SelectedTarget::Party(pi as u8),
                ray_sphere_hit(origin, dir, pos + Vec3::Y * 1.4, 1.35),
            );
        }
    }
    //猎夹和夹中动物共用猎场入口，地形遮挡和剖面规则与实体渲染一致。
    for zone in &world.trapping_zones {
        for trap in &zone.traps {
            if !renderer.mining_cut.entity_visible(trap.cell) { continue; }
            for &(lo, hi) in &assets.vanilla.animal_products.trapping.snare_regions {
                consider(SelectedTarget::TrappingZone(zone.id),
                    ray_box_hit(origin, dir, (trap.cell + lo).as_vec3(), (trap.cell + hi).as_vec3()));
            }
        }
    }
    for citizen in &world.citizens {
        if !renderer.mining_cut.entity_visible(citizen.pos.floor().as_ivec3()) { continue; }
        let center = models.captive_transform(world, citizen.id, display_time)
            .map_or(citizen.pos + Vec3::Y * 1.5, |(carry, _)| carry.transform_point3(Vec3::Y * 1.5));
        consider(
            SelectedTarget::Citizen(citizen.id),
            ray_sphere_hit(origin, dir, center, 1.5),
        );
    }
    for m in &world.hostiles {
        if m.hp <= 0.0 || !world.hostile_in_view(m) { continue; }
        let p = Vec3::from_array(m.pos);
        if !renderer.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
        if m.kind == sh_sim::MonsterKind::TitanGary { continue; }
        //沿每节触手的局部包围盒检测，射线不归一化才能继续用世界距离比较遮挡。
        if m.kind.is_tentacle()
            && let Some(t) = world.campaigns.titan.tentacles.iter().find(|t| t.unit == m.id)
            && let Some(frame) = models.tentacle_frame(t, &assets.vanilla.tentacles, display_time) {
            for part in &frame.rig.parts {
                let local = frame.bone(&part.bone_name).inverse();
                let hit = ray_box_hit(local.transform_point3(origin), local.transform_vector3(dir),
                    part.mesh.model_min, part.mesh.model_max);
                consider(SelectedTarget::Hostile(m.id), hit);
            }
            continue;
        }
        let radius = if m.kind.is_boss() { 2.4 } else { 1.4 };
        consider(SelectedTarget::Hostile(m.id), ray_sphere_hit(origin, dir, p + Vec3::Y * radius, radius));
    }
    for w in &world.wild_critters {
        if !world.wildlife_in_view(w) { continue; }
        let p = Vec3::from_array(w.pos);
        if !renderer.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
        consider(SelectedTarget::WildCritter(w.id), ray_sphere_hit(origin, dir, p + Vec3::Y * 0.7, 0.95));
    }
    for l in &world.livestock {
        let p = Vec3::from_array(l.pos);
        if !renderer.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
        consider(SelectedTarget::Livestock(l.id), ray_sphere_hit(origin, dir, p + Vec3::Y * 0.85, 1.1));
    }
    for t in &world.travelers {
        if !renderer.mining_cut.entity_visible(t.pos.floor().as_ivec3()) { continue; }
        consider(SelectedTarget::Traveler(t.id), ray_sphere_hit(origin, dir, t.pos + Vec3::Y * 1.4, 1.35));
    }
    for lad in &world.standalone_ladders {
        if !renderer.mining_cut.entity_visible(lad.base) { continue; }
        let min = lad.base.as_vec3();
        let max = min + Vec3::new(1.0, lad.height.max(1) as f32, 1.0);
        consider(SelectedTarget::StandaloneLadder(lad.id), ray_box_hit(origin, dir, min, max));
    }
    for index in renderer.scene.nodes.ray_candidates(within_ray) {
        let node = &world.harvest_nodes[index];
        if !renderer.mining_cut.entity_visible(node.cell) { continue; }
        let hit = match node.kind {
            HarvestKind::Flora { .. } | HarvestKind::Boulder { .. } => {
                let mesh = models.harvest_mesh(node);
                let inv = glam::Quat::from_rotation_y(-node.yaw);
                ray_box_hit(inv * (origin - node.pos), inv * dir, mesh.model_min * node.scale, mesh.model_max * node.scale)
            }
            HarvestKind::OakTree(_) => {
                let crown = node.pos + Vec3::Y * (7.0 * node.scale);
                let foliage = ray_sphere_hit(origin, dir, crown, 5.2 * node.scale);
                let trunk = node
                    .collision_bounds()
                    .and_then(|(min, max)| ray_box_hit(origin, dir, min.as_vec3(), max.as_vec3()));
                foliage.into_iter().chain(trunk).reduce(f32::min)
            }
            HarvestKind::EvilRoot | HarvestKind::Bramble(3..) => ray_sphere_hit(origin, dir, node.pos + Vec3::Y * 1.4, 1.8),
            HarvestKind::Bramble(_) | HarvestKind::BerryBush | HarvestKind::GiftBerry | HarvestKind::Sugarbell => ray_sphere_hit(origin, dir, node.pos + Vec3::Y * 1.1, 1.3),
            HarvestKind::Silkweed => ray_sphere_hit(origin, dir, node.pos + Vec3::Y, 1.0),
        };
        consider(SelectedTarget::HarvestNode(node.id), hit);
    }
    // 拾取全部地面实体物品（含家具成品、原材料、食物与装备，仍以实际模型包围盒精确判定）
    for index in renderer.scene.items.ray_candidates(within_ray) {
        let drop = &world.dropped_items[index];
        if !renderer.mining_cut.entity_visible(drop.cell) { continue; }
        let def = world.resources.get(drop.kind);
        let mesh = models.resource_mesh(drop.kind);
        let min = drop.pos + mesh.model_min * def.iconic_scale;
        let max = (drop.pos + mesh.model_max * def.iconic_scale).max(min + Vec3::splat(0.45));
        consider(SelectedTarget::DroppedItem(drop.id), ray_box_hit(origin, dir, min, max));
    }
    for index in renderer.scene.furniture.ray_candidates(within_ray) {
        let furniture = &world.furniture[index];
        let Some(entry) = assets.catalog.get(&furniture.uri) else {
            continue;
        };
        if !renderer.mining_cut.entity_visible(furniture.cell) || !renderer.building_cut.fixture_visible(furniture,Some(entry)) { continue; }
        let Some(spec) = entry.resource_id.and_then(|id| world.resources.get(id).meta.furniture.as_ref()) else { continue };
        let degrees = (furniture.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
        for (lo, hi) in spec.rotated_regions(degrees) {
            let hit = ray_box_hit(origin, dir, (furniture.cell + lo).as_vec3(), (furniture.cell + hi).as_vec3());
            consider(SelectedTarget::Furniture(furniture.id), hit);
        }
    }

    //未安装的配件按实际显示的碰撞区选中蓝图，纯家具组合也能改图或开工。
    for building in world.unfinished_buildings() {
        if renderer.edited_site == Some(building.id) && building.phase == sh_sim::ConstructionPhase::Designing { continue; }
        for f in building.fixtures.iter().filter(|f| !f.placed && renderer.mining_cut.entity_visible(f.cell)) {
            let entry = assets.catalog.get(&f.uri);
            if !renderer.building_cut.planned_fixture_visible(building.id, f.cell, entry) { continue; }
            let Some(spec) = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref()) else { continue };
            let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
            for (lo, hi) in spec.rotated_regions(angle) {
                let hit = ray_box_hit(origin, dir, (f.cell + lo).as_vec3(), (f.cell + hi).as_vec3());
                consider(SelectedTarget::Building(building.id), hit);
            }
        }
        let min = building.origin.as_vec3();
        let max = min + building.size.as_vec3();
        if ray_box_hit(origin, dir, min, max).is_none() {
            continue;
        }
        for voxel in building.voxels.iter().filter(|v| !v.placed && !renderer.building_cut.hidden(world, v.world_cell) && renderer.mining_cut.entity_visible(v.world_cell)) {
            let cell = voxel.world_cell.as_vec3();
            consider(
                SelectedTarget::Building(building.id),
                ray_box_hit(origin, dir, cell, cell + Vec3::ONE),
            );
        }
    }
    selected.or_else(|| {
        let hit = ground?;
        //点在堆场楼板上优先打开堆场，点墙体仍然选中建筑。
        if hit.normal == IVec3::Y && renderer.mining_cut.supports_zone_mark(hit.cell)
            && !renderer.building_cut.hidden(world, hit.cell)
            && let Some(id) = world.stockpile_zone_at(hit.cell + IVec3::Y)
        {
            return Some(SelectedTarget::StockpileZone(id));
        }
        if !renderer.building_cut.hidden(world, hit.cell)
            && let Some(site) = world.buildings_at(hit.cell).find(|b| b.voxels.iter().any(|v| v.placed && v.world_cell == hit.cell))
        {
            return Some(SelectedTarget::Building(site.id));
        }
        if hit.normal != IVec3::Y || !renderer.mining_cut.entity_visible(hit.cell + IVec3::Y)
            || world.terrain.surface_y(hit.cell.x, hit.cell.z) != Some(hit.cell.y)
        {
            return None;
        }
        world
            .farm_zone_at(hit.cell)
            .map(SelectedTarget::FarmZone)
            .or_else(|| {
                world
                    .pasture_zones
                    .iter()
                    .find(|z| {
                        hit.cell.y + 1 == z.center.y
                            && hit.cell.x >= z.min_xz[0]
                            && hit.cell.x <= z.max_xz[0]
                            && hit.cell.z >= z.min_xz[1]
                            && hit.cell.z <= z.max_xz[1]
                    })
                    .map(|z| SelectedTarget::PastureZone(z.id))
            })
            .or_else(|| {
                world
                    .trapping_zones
                    .iter()
                    .find(|z| {
                        hit.cell.y + 1 == z.floor_y
                            && hit.cell.x >= z.min_xz.x
                            && hit.cell.x <= z.max_xz.x
                            && hit.cell.z >= z.min_xz.y
                            && hit.cell.z <= z.max_xz.y
                    })
                    .map(|z| SelectedTarget::TrappingZone(z.id))
            })
            .or_else(|| {
                world
                    .mining_zones
                    .iter()
                    .find(|z| {
                        hit.cell.x >= z.min.x
                            && hit.cell.x <= z.max.x
                            && hit.cell.z >= z.min.z
                            && hit.cell.z <= z.max.z
                    })
                    .map(|z| SelectedTarget::MiningZone(z.id))
            })
    })
}

//取射线首次进入长方体的距离，平行于格面的射线只检查该轴是否在界内。
pub(super) fn ray_box_hit(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let mut enter = 0.0_f32;
    let mut exit = f32::INFINITY;
    for axis in 0..3 {
        if dir[axis].abs() < 1e-6 {
            if origin[axis] < min[axis] || origin[axis] > max[axis] {
                return None;
            }
            continue;
        }
        let a = (min[axis] - origin[axis]) / dir[axis];
        let b = (max[axis] - origin[axis]) / dir[axis];
        enter = enter.max(a.min(b));
        exit = exit.min(a.max(b));
        if enter > exit {
            return None;
        }
    }
    Some(enter)
}

//取射线进入拾取球的表面距离。
fn ray_sphere_hit(origin: Vec3, dir: Vec3, center: Vec3, radius: f32) -> Option<f32> {
    let offset = center - origin;
    let along = offset.dot(dir);
    let discriminant = radius * radius - (offset.length_squared() - along * along);
    if discriminant < 0.0 {
        return None;
    }
    let half_chord = discriminant.sqrt();
    (along + half_chord >= 0.0).then_some((along - half_chord).max(0.0))
}
