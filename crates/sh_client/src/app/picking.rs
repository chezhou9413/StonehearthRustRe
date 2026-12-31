use sh_assets::i18n::ExpectText as _;
use crate::ui::SelectedTarget;
use glam::{IVec3, Vec3};
use sh_assets::AssetDatabase;
use sh_sim::{HarvestKind, VoxelRayHit};

//按飞行伙伴当前姿态逐段拾取，收翼、转头和摆尾都沿用绘制矩阵。
pub(super) fn mount_hit(models: &crate::model_cache::ModelCache, world: &sh_sim::GameWorld,
    pose: sh_sim::walk::mount::MountPose, feet: Option<Vec3>, time: f32, origin: Vec3, dir: Vec3) -> Option<f32> {
    let rig = models.mounts[world.mount_slot() as usize].as_ref()?;
    let mut nearest = f32::INFINITY;
    rig.sample(pose, world.mount_spec()?.scale, time + world.viewer as f32, feet, false, |mesh, transform| {
        let inv = transform.inverse();
        if let Some(t) = ray_box_hit(inv.transform_point3(origin), inv.transform_vector3(dir), mesh.model_min, mesh.model_max) {
            nearest = nearest.min(t);
        }
    });
    nearest.is_finite().then_some(nearest)
}

impl super::RunningState {
    //离开视野时取消追踪，认领和放归时保留同一个体的选中框。
    pub(super) fn sync_selected_unit(&mut self) {
        let id = match self.selected {
            Some(SelectedTarget::Visitor(id)) => {
                if self.world.visitor_info(id).is_none() { self.selected = None; }
                return;
            }
            Some(SelectedTarget::Signal(id)) => {
                if !self.world.signal_pings.iter().any(|p| p.id == id) { self.selected = None; }
                return;
            }
            Some(target @ SelectedTarget::AlliedParty(..)) => {
                if !crate::ui::ownership::flags(&self.world).any(|(t, ..)| t == target) { self.selected = None; }
                return;
            }
            Some(SelectedTarget::CampProp(id)) => {
                if !self.world.props.iter().any(|p| p.id == id) { self.selected = None; }
                return;
            }
            Some(SelectedTarget::EnemyCampPiece(id, part)) => {
                let data = self.world.resources.vanilla.as_ref().expect_text("client.app.camp_needs_battle_data");
                if !self.world.camp_scenery().any(|c| c.id == id && c.attackable_piece(data, part)) {
                    self.selected = None;
                }
                return;
            }
            Some(SelectedTarget::HarvestNode(id)) => {
                if self.world.harvest_node(id).is_none() { self.selected = None; }
                return;
            }
            Some(SelectedTarget::Hostile(id)) => {
                if !self.world.hostiles.by_id(id).is_some_and(|m| m.hp > 0.0 && self.world.hostile_in_view(m)) {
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

    //瞄准和普通选择共用画面上的动物位置，避免联机时点到它已经走过的格子。
    fn wildlife_hit(&self, w: &sh_sim::WildCritter, origin: Vec3, dir: Vec3) -> Option<f32> {
        let p = self.motion.sample(w.id, crate::motion::Pose::moving(w.pos, w.yaw, w.anim_time, w.moving)).pos;
        if !self.renderer.mining_cut.entity_visible(p.floor().as_ivec3()) { return None; }
        ray_sphere_hit(origin, dir, p + Vec3::Y * 0.7, 0.95)
    }

    //有实体占地的营地保留门洞和围栏空隙，其余建筑按渲染模型的旋转和缩放拾取。
    pub(super) fn pick_attack_target(&self, assets: &AssetDatabase, origin: Vec3, dir: Vec3, mut limit: f32)
        -> Option<(SelectedTarget, f32)> {
        let mut picked = None;
        for camp in self.world.camp_scenery() {
            for (part, prop) in camp.props.iter().enumerate() {
                if !camp.attackable_piece(&assets.vanilla, part) { continue; }
                let base = camp.prop_world_pos(&self.world.terrain, part);
                if !self.world.terrain_explored(base) || !self.renderer.mining_cut.entity_visible(base.floor().as_ivec3()) { continue; }
                let hit = if camp.has_piece_bounds(&assets.vanilla, part) {
                    camp.piece_boxes(&assets.vanilla, part)
                        .filter_map(|(lo, hi)| ray_box_hit(origin, dir, lo.as_vec3(), hi.as_vec3())).min_by(f32::total_cmp)
                } else {
                    let Some(mesh) = self.models.entity_mesh(&prop.qb_path) else { continue };
                    let inverse = glam::Quat::from_rotation_y(-prop.yaw);
                    ray_box_hit(inverse * (origin - base), inverse * dir, mesh.model_min * prop.scale, mesh.model_max * prop.scale)
                };
                if let Some(distance) = hit && distance < limit {
                    limit = distance;
                    picked = Some((SelectedTarget::EnemyCampPiece(camp.id, part), distance));
                }
            }
        }
        //墙后的敌人不能截获指令，墙前的守军按实际射线距离选中。
        if let Some((id, distance)) = pick_hostile(self, assets, origin, dir, limit) {
            return Some((SelectedTarget::Hostile(id), distance));
        }
        if self.aiming_hunter() {
            for w in &self.world.wild_critters {
                if self.world.can_target_prey(w) && let Some(t) = self.wildlife_hit(w, origin, dir) && t < limit {
                    limit = t;
                    picked = Some((SelectedTarget::WildCritter(w.id), t));
                }
            }
        }
        picked
    }
}

//按画面中的插值位置拾取敌人。重叠时优先瞄准中心更靠近射线的目标，同线时取前方。
pub(super) fn pick_hostile(
    state: &super::RunningState, assets: &AssetDatabase, origin: Vec3, dir: Vec3, limit: f32,
) -> Option<(u32, f32)> {
    let world = &state.world;
    let mut best = (f32::INFINITY, limit);
    let mut picked = None;
    for m in &world.hostiles {
        if m.hp <= 0.0 || m.kind == sh_sim::MonsterKind::TitanGary || !world.hostile_in_view(m) { continue; }
        let p = state.motion.sample(m.id, crate::motion::Pose::hostile(m)).pos;
        if !state.renderer.mining_cut.entity_visible(p.floor().as_ivec3()) { continue; }
        let (miss, distance) = if m.kind.is_tentacle()
            && let Some(t) = world.campaigns.titan.tentacles.iter().find(|t| t.unit == m.id)
            && let Some(frame) = state.models.tentacle_frame(t, &assets.vanilla.tentacles, state.motion.display_time(world.sim_time))
        {
            //触手各节按实际骨骼包围盒命中，局部射线保留世界距离。
            let Some(hit) = frame.rig.parts.iter().filter_map(|part| {
                let local = frame.bone(&part.bone_name).inverse();
                ray_box_hit(local.transform_point3(origin), local.transform_vector3(dir),
                    part.mesh.model_min, part.mesh.model_max)
            }).min_by(f32::total_cmp) else { continue };
            (0.0, hit)
        } else {
            let radius = if m.kind.is_boss() { 2.4 } else { 1.4 };
            let center = p + Vec3::Y * radius;
            let Some(hit) = ray_sphere_hit(origin, dir, center, radius) else { continue };
            let delta = center - origin;
            (delta.cross(dir).length_squared() / delta.length_squared().max(1.0), hit)
        };
        if distance <= limit && (miss, distance) < best {
            best = (miss, distance);
            picked = Some((m.id, distance));
        }
    }
    picked
}

//按射线进入可见实体的距离择近，地形和已砌筑的建筑体素会遮挡其后的目标。
pub(super) fn pick_world_target(
    state: &super::RunningState,
    assets: &AssetDatabase,
    origin: Vec3,
    dir: Vec3,
    ground: Option<VoxelRayHit>,
) -> Option<SelectedTarget> {
    let (world, renderer, models) = (&state.world, &state.renderer, &state.models);
    let display_time = state.motion.display_time(world.sim_time);
    let aiming = state.combat_selection().is_some();
    let limit = ground.map_or(state.camera.far, |hit| hit.distance);
    let attack = state.pick_attack_target(assets, origin, dir, limit);
    if aiming && let Some((target, _)) = attack { return Some(target); }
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
    if let Some(pose) = world.players.iter().find(|p| p.player_id == world.viewer)
        .and_then(|player| state.motion.companion(world, player))
        && renderer.mining_cut.entity_visible(pose.pos.floor().as_ivec3()) {
        let time = state.egui_ctx.input(|i| i.time as f32);
        consider(SelectedTarget::Mount(world.viewer), mount_hit(models, world, pose, None, time, origin, dir));
    }
    for (target, _, _, pos) in crate::ui::ownership::flags(world) {
        if renderer.mining_cut.entity_visible(pos.floor().as_ivec3()) {
            consider(target, ray_sphere_hit(origin, dir, pos + Vec3::Y * 1.4, 1.35));
        }
    }
    for ping in &world.signal_pings {
        let pos = Vec3::from_array(ping.pos);
        consider(SelectedTarget::Signal(ping.id),
            ray_box_hit(origin, dir, pos - Vec3::splat(0.35), pos + Vec3::new(0.35, 14.0, 0.35)));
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
        let pos = state.motion.sample(citizen.id, crate::motion::Pose::citizen(citizen)).pos;
        let height = if citizen.is_incapacitated() { 0.65 } else { 1.5 };
        let center = models.captive_transform(world, citizen.id, display_time)
            .map_or(pos + Vec3::Y * height, |(carry, _)| carry.transform_point3(Vec3::Y * 1.5));
        consider(
            SelectedTarget::Citizen(citizen.id),
            ray_sphere_hit(origin, dir, center, 1.5),
        );
    }
    if let Some((target, distance)) = attack {
        consider(target, Some(distance));
    }
    for w in &world.wild_critters {
        if !world.wildlife_in_view(w) { continue; }
        consider(SelectedTarget::WildCritter(w.id), state.wildlife_hit(w, origin, dir));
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
    for (id, visitor) in world.walking_visitors() {
        let pos = state.motion.sample(id, crate::motion::Pose::guest(&visitor)).pos;
        if !renderer.mining_cut.entity_visible(pos.floor().as_ivec3()) { continue; }
        let height = visitor.scale * 14.0;
        consider(SelectedTarget::Visitor(id), ray_sphere_hit(origin, dir, pos + Vec3::Y * height, height));
    }
    for (id, find) in world.seasonal_finds() {
        let pos = Vec3::from_array(find.position);
        if renderer.mining_cut.entity_visible(pos.floor().as_ivec3()) {
            consider(SelectedTarget::Visitor(id), ray_sphere_hit(origin, dir, pos + Vec3::Y * 0.5, 0.64));
        }
    }
    //旗布会伸出旗杆的占地，以实际模型的局部包围盒判断，仍受地形遮挡。
    for prop in &world.props {
        if !renderer.mining_cut.entity_visible(prop.pos.floor().as_ivec3()) { continue; }
        let inv = glam::Quat::from_rotation_y(-prop.yaw);
        let hit = models.camp_mesh(world, prop).and_then(|mesh|
            ray_box_hit(inv * (origin - prop.pos), inv * dir, mesh.model_min * prop.scale, mesh.model_max * prop.scale))
            .or_else(|| {
                //细旗杆和低矮炉沿都允许从底座点选，不扩大整根旗杆的遮挡范围。
                let (lo, hi) = prop.kind.bounds(prop.pos.floor().as_ivec3());
                ray_box_hit(origin, dir, lo.as_vec3(), hi.as_vec3().with_y(prop.pos.y + 0.38))
            });
        consider(SelectedTarget::CampProp(prop.id), hit);
    }
    for lad in &world.standalone_ladders {
        if !renderer.mining_cut.entity_visible(lad.base) { continue; }
        let min = lad.base.as_vec3();
        let max = min + Vec3::new(1.0, lad.height.max(1) as f32, 1.0);
        consider(SelectedTarget::StandaloneLadder(lad.id), ray_box_hit(origin, dir, min, max));
    }
    let mut tree = None;
    let mut tree_distance = limit;
    for index in renderer.scene.nodes.ray_candidates(within_ray) {
        let node = &world.harvest_nodes[index];
        if !renderer.mining_cut.entity_visible(node.cell) { continue; }
        let hit = match node.kind {
            HarvestKind::Flora { .. } | HarvestKind::Boulder { .. } => {
                let Some(mesh) = models.harvest_mesh(node) else { continue };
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
        //普通点选让树冠下的居民和物品先响应，采集工具仍按最近的树木判定。
        if node.kind.is_tree() && state.tool == crate::ui::ToolMode::Select {
            if let Some(t) = hit && t <= tree_distance {
                tree = Some(SelectedTarget::HarvestNode(node.id));
                tree_distance = t;
            }
            continue;
        }
        //矮草和采空后的残株也可点击根部所在的地格，优先命中前方的实际模型。
        let root = ground.filter(|g| g.normal == IVec3::Y && g.cell + IVec3::Y == node.cell
            && matches!(node.kind, HarvestKind::Flora { tree: false, .. })
            && world.farm_zone_at(node.cell).is_none()).map(|g| g.distance);
        consider(SelectedTarget::HarvestNode(node.id), hit.or(root));
    }
    //拾取按实际显示的模型计算，腐败物品使用当前阶段的外观。
    for index in renderer.scene.items.ray_candidates(within_ray) {
        let drop = &world.dropped_items[index];
        if !renderer.mining_cut.entity_visible(drop.cell) { continue; }
        let def = world.resources.get(drop.kind);
        let Some(mesh) = world.decay_stage(drop.kind, drop.food).and_then(|d| d.model.as_deref())
            .and_then(|path| models.entity_mesh(path)).or_else(|| models.loaded_resource_mesh(drop.kind))
            else { continue };
        let min = drop.pos + mesh.model_min * def.iconic_scale;
        let max = (drop.pos + mesh.model_max * def.iconic_scale).max(min + Vec3::splat(0.45));
        consider(SelectedTarget::DroppedItem(drop.id), ray_box_hit(origin, dir, min, max));
    }
    for index in renderer.scene.furniture.ray_candidates(within_ray) {
        let furniture = &world.furniture[index];
        if let Some(trap) = furniture.fish_trap() {
            for p in [furniture.cell, trap.water] {
                if !renderer.mining_cut.entity_visible(p) { continue; }
                let hit = ray_box_hit(origin, dir, p.as_vec3(), p.as_vec3() + Vec3::new(1.0, 1.5, 1.0));
                consider(SelectedTarget::Furniture(furniture.id), hit);
            }
            continue;
        }
        let Some(entry) = assets.catalog.get(&furniture.uri) else {
            continue;
        };
        if !renderer.mining_cut.entity_visible(furniture.cell) || !renderer.building_cut.fixture_visible(furniture,Some(entry)) { continue; }
        //床单与床头会超出行走碰撞区，使用绘制时的朝向和缩放拦住床后的箱子及地面堆场。
        if furniture.is_bed && let Some(mesh) = models.entity_mesh(&furniture.uri) {
            let inv = renderer.scene.fixture_models[index].inverse();
            let hit = ray_box_hit(inv.transform_point3(origin), inv.transform_vector3(dir), mesh.model_min, mesh.model_max);
            consider(SelectedTarget::Furniture(furniture.id), hit);
        }
        let Some(spec) = entry.resource_id.and_then(|id| world.resources.get(id).meta.furniture.as_ref()) else { continue };
        let degrees = (furniture.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
        for (lo, hi) in spec.exact_regions(degrees) {
            let hit = ray_box_hit(origin, dir, furniture.cell.as_vec3() + lo, furniture.cell.as_vec3() + hi);
            consider(SelectedTarget::Furniture(furniture.id), hit);
        }
    }

    //未安装的配件按实际显示的碰撞区选中蓝图，纯家具组合也能改图或开工。
    for building in world.unfinished_buildings() {
        if !renderer.plan_visible(building) { continue; }
        for f in building.fixtures.iter().filter(|f| !f.placed && renderer.mining_cut.entity_visible(f.cell)) {
            let entry = assets.catalog.get(&f.uri);
            if !renderer.building_cut.planned_fixture_visible(building.id, f.cell, entry) { continue; }
            let Some(spec) = world.resources.find(&f.uri).and_then(|id| world.resources.get(id).meta.furniture.as_ref()) else { continue };
            let angle = (f.yaw.to_degrees() / 90.0).round() as i32 * 90;
            for (lo, hi) in spec.exact_regions(angle) {
                let hit = ray_box_hit(origin, dir, f.cell.as_vec3() + lo, f.cell.as_vec3() + hi);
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
    //悬浮标记和实体比较同一条射线的深度，避免命中家具背后的搬运标记。
    if !aiming && state.tool == crate::ui::ToolMode::Select && let Some(cursor) = state.cursor_pixels() {
        let clip = state.camera.view_proj() * (origin + dir * nearest).extend(1.0);
        if let Some(target) = renderer.activity_overlays.pick(cursor, clip.z / clip.w) {
            return Some(target);
        }
    }
    selected.or(tree).or_else(|| {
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
        if let Some(zone) = world.mining_zones.iter().find(|z| {
            hit.cell.cmpge(z.min).all() && hit.cell.cmple(z.max).all()
                && z.pending_at(hit.cell).is_some()
        }) {
            return Some(SelectedTarget::MiningZone(zone.id));
        }
        //矿脉侧壁同样可选，已有工地和矿区仍优先响应点击。
        let p = hit.cell;
        if world.ore_name(world.terrain.get(p.x, p.y, p.z)).is_some() {
            return Some(SelectedTarget::Ore(p));
        }
        if hit.normal != IVec3::Y || !renderer.mining_cut.entity_visible(hit.cell + IVec3::Y) {
            return None;
        }
        if let Some(id) = world.farm_zone_at(hit.cell + IVec3::Y) {
            return Some(SelectedTarget::FarmZone(id));
        }
        if world.terrain.surface_y(hit.cell.x, hit.cell.z) != Some(hit.cell.y) { return None; }
        world.pasture_zones.iter()
            .find(|z| {
                hit.cell.y + 1 == z.center.y
                    && hit.cell.x >= z.min_xz[0]
                    && hit.cell.x <= z.max_xz[0]
                    && hit.cell.z >= z.min_xz[1]
                    && hit.cell.z <= z.max_xz[1]
            })
            .map(|z| SelectedTarget::PastureZone(z.id))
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
