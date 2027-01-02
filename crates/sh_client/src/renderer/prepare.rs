use std::collections::HashSet;

use glam::{IVec3, Vec3};
use sh_assets::AssetDatabase;
use sh_assets::building_template::BlueprintFixture;
use sh_sim::{GameWorld, ResourceId};

use crate::camera::Frustum;
use crate::model_cache::ModelCache;
use crate::motion::{Pose, RenderMotion};
use super::{FurniturePreview, TemplateGhost, VulkanRenderer};

//可见居民只采样一次插值姿态，后续多个骨骼部件沿用同一份数据。
pub(super) struct VisibleCitizen {
    pub index: usize,
    pub pose: Pose,
    pub template: usize,
    pub carry: Option<ResourceId>,
    pub grabbed: Option<glam::Mat4>,
    pub main: bool,
    pub shadow: bool,
    pub equipment: std::ops::Range<usize>,
}

//区分仍在模拟中的实体和命中前暂留渲染的已移除实体。
#[derive(Clone, Copy)]
pub(super) enum CreatureRef {
    Active(usize),
    Removed(usize),
}

impl CreatureRef {
    //按来源从活动列表或命中前缓存列表取得只读引用。
    pub(super) fn get<'a, T>(self, active: &'a [T], removed: &'a [(T, f32)]) -> &'a T {
        match self {
            Self::Active(index) => &active[index],
            Self::Removed(index) => &removed[index].0,
        }
    }
}

//列表跨帧保留容量。视觉筛选不会改变模拟层的工作、移动或时间推进。
#[derive(Default)]
pub(super) struct MovingObjects {
    pub citizens: Vec<VisibleCitizen>,
    pub site_items: Vec<(IVec3, ResourceId, f32)>,
    pub storage_items: Vec<(usize, ResourceId, glam::Mat4)>,
    sleeping_beds: HashSet<u32>,
    patients: HashSet<u32>,
    carried: sh_sim::nav::FastIdMap<usize>,
    pub travelers: Vec<(usize, Pose, usize)>,
    pub merchants: Vec<(u32, Pose, usize)>,
    pub hostiles: Vec<(CreatureRef, Pose)>,
    pub wildlife: Vec<(CreatureRef, Pose)>,
    pub livestock: Vec<(usize, Pose)>,
}

impl VulkanRenderer {
    //仅已放到台面上的材料可见，室内剖切和矿井切层与工位保持一致。
    pub(super) fn ingredient_surface(
        building: &crate::terrain_vision::BuildingCut, mining: &crate::map_marks::MiningCut,
        furniture: &std::collections::HashMap<u32, usize>,
        world: &GameWorld, assets: &AssetDatabase, order: &sh_sim::CraftOrder,
    ) -> Option<(IVec3, Vec3, f32)> {
        if !order.on_bench() { return None; }
        let (cell, pos, yaw) = if let Some(id) = order.bench_id {
            let f = &world.furniture[*furniture.get(&id)?];
            if !building.fixture_visible(f, assets.catalog.get(&f.uri)) { return None; }
            (f.cell, f.work_surface(&world.resources), f.yaw)
        } else {
            let cell = order.supply_cell?;
            //临时工位的原料在地面，生成的成品和完工效果同高。
            let height = if order.products.is_empty() { 0.0 } else { 1.0 };
            (cell, cell.as_vec3() + Vec3::new(0.5, height, 0.5), 0.0)
        };
        mining.entity_visible(cell).then_some((cell, pos, yaw))
    }

    //先筛选再按需准备网格。手持物和正在放置的预览优先，工坊备料与地面实物共享上传预算。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn prepare_models<'w>(
        &mut self, world: &'w GameWorld, motion: &RenderMotion, assets: &AssetDatabase,
        models: &mut ModelCache, main: &Frustum, shadow: Option<&Frustum>, sun_dir: Vec3,
        preview: Option<&FurniturePreview>, template: Option<&TemplateGhost<'_>>, draft: &[BlueprintFixture],
    ) -> Vec<(&'w str, u8, &'static str)> {
        let _timing = sh_assets::profile::subsystem("client.renderer.visible_model", concat!(module_path!(), "::prepare_models"));
        let device = &self.device;
        let cut = &self.mining_cut;
        self.scene.collect(world, cut, main, shadow);
        //只在地形上传繁忙时减少同帧创建的模型缓冲。
        let streaming = self.terrain.upload_busy();
        let mut resources = if streaming { 3 } else { 6 };
        let mut appearances = if streaming { 2 } else { 8 };
        let mut creatures = if streaming { 2 } else { 4 };
        self.moving.citizens.clear();
        self.moving.sleeping_beds.clear();
        self.moving.patients.clear();
        self.moving.carried.clear();
        let delay = world.resources.sleep_rules().behavior.model_variant_delay as f32
            * sh_sim::calendar::SIM_SECONDS_PER_HOUR / 3600.0;
        //抓举点可能高出地面十几格，先准备触手模型再按居民的实际位置裁剪。
        let display_time = motion.display_time(world.sim_time);
        for t in &world.campaigns.titan.tentacles {
            if creatures == 0 { break; }
            let path = t.kind().qb_path();
            if !models.has_rigged_creature(path) {
                models.ensure_rigged_creature(device, assets, path);
                creatures -= 1;
            }
        }
        let mut equipment = Vec::new();
        //阴影贴图远宽于画面。只保留本体、倒影或投影可能进入画面的居民。
        let cast = -sun_dir * (5.0 / sun_dir.y.max(0.1));
        let extent = Vec3::splat(2.6);
        let shadow_min = cast.min(Vec3::ZERO) - extent;
        let shadow_max = cast.max(Vec3::ZERO) + extent;
        for (index, citizen) in world.citizens.iter().enumerate() {
            if citizen.anim_state == sh_sim::AnimState::SleepFlat {
                self.moving.patients.insert(citizen.id);
            } else if let sh_sim::CitizenTask::Sleep { bed_id: Some(id), approach: Some(_), .. } = citizen.task
                && (citizen.anim_state == sh_sim::AnimState::Sleep
                    || (citizen.anim_state == sh_sim::AnimState::GoToSleep && citizen.anim_time >= delay))
            {
                self.moving.sleeping_beds.insert(id);
            }
            if !cut.entity_visible(citizen.pos.floor().as_ivec3()) { continue; }
            let mut pose = motion.sample(citizen.id, Pose::citizen(citizen));
            let grabbed = models.captive_transform(world, citizen.id, display_time).map(|(carry, age)| {
                pose.pos = carry.w_axis.truncate();
                pose.anim_state = sh_sim::AnimState::CarriedPanic;
                pose.anim_time = age;
                pose.anim_blend = 1.0;
                carry
            });
            let center = pose.pos + Vec3::Y * 1.6;
            let in_main = main.intersects_sphere(center, 2.6);
            let in_shadow = shadow.is_some_and(|s| s.intersects_sphere(center, 2.6));
            if !in_main && !(in_shadow && main.intersects_aabb(center + shadow_min, center + shadow_max)) { continue; }
            pose = pose.styled(world, citizen);
            let template = models.citizen_template(device, assets, world, citizen, &mut appearances);
            let rig_kind = models.citizen_templates[template].rig_kind;
            let carry = citizen.displayed_item(&world.resources, pose.anim_time).or_else(|| {
                models.reserve_model(world, citizen.carrying_reserve.as_deref()?)
            });
            if citizen.rescue_reserved_by.is_some() && grabbed.is_none() {
                self.moving.carried.insert(citizen.id, self.moving.citizens.len());
            }
            //整帧只保存一份借用的装备路径，上传预算用完也保留已加载装备的绘制信息。
            let first = equipment.len();
            equipment.extend(crate::citizen_models::equipment_parts(world, citizen, rig_kind, pose.anim_state, carry.is_some()));
            self.moving.citizens.push(VisibleCitizen {
                index, pose, template, carry, grabbed, main: in_main, shadow: in_shadow, equipment: first..equipment.len(),
            });
            if resources > 0 && let Some(kind) = carry {
                if let Some(qb) = citizen.held_variant(world) {
                    if models.entity_mesh(qb).is_none() && models.ensure_qb_mesh(device, assets, qb) {
                        resources -= 1;
                    }
                } else if models.ensure_resource_mesh(device, assets, kind) {
                    resources -= 1;
                }
            }
            for &(qb, mode, _) in &equipment[first..] {
                if resources == 0 { break; }
                if models.ensure_equipment_mesh(device, assets, qb, mode) { resources -= 1; }
            }
            if resources > 0 && let Some(action) = models.crafts.get(motion.craft_recipe(citizen.id), rig_kind).cloned() {
                let age = crate::motion::craft_age(citizen, pose.anim_time);
                for (qb, _) in crate::citizen_models::work_parts(world, citizen, &action, age) {
                    if resources == 0 { break; }
                    if models.ensure_equipment_mesh(device, assets, qb, 0) { resources -= 1; }
                }
            }
        }
        super::rescue::attach(world, models, &mut self.moving.citizens, &self.scene.furniture_by_id, &self.moving.carried);
        //筛选并缓存可见旅人，沿用对应性别与外观的居民模板。
        self.moving.travelers.clear();
        for (index, traveler) in world.travelers.iter().enumerate() {
            if traveler.stage == sh_sim::traveler::VisitStage::Sleeping {
                self.moving.sleeping_beds.insert(traveler.bed_id);
            }
            if !cut.entity_visible(traveler.pos.floor().as_ivec3()) { continue; }
            let pose = motion.sample(traveler.id, Pose::traveler(traveler));
            let center = pose.pos + Vec3::Y * 1.6;
            if !main.intersects_sphere(center, 2.6) && !shadow.is_some_and(|s| s.intersects_sphere(center, 2.6)) {
                continue;
            }
            let tpl = models.traveler_template(device, assets, traveler);
            self.moving.travelers.push((index, pose, tpl));
        }
        self.moving.merchants.clear();
        for (id, actor) in world.walking_visitors() {
            let Some(outfit) = actor.outfit else { continue };
            let mut pose = motion.sample(id, Pose::guest(&actor));
            let center = pose.pos + Vec3::Y * 1.6;
            if !cut.entity_visible(pose.pos.floor().as_ivec3())
                || !main.intersects_sphere(center, 2.6) && !shadow.is_some_and(|s| s.intersects_sphere(center, 2.6)) { continue; }
            if actor.gesturing { pose.anim_state = sh_sim::AnimState::Reservation; }
            let tpl = models.merchant_template(device, assets, outfit);
            self.moving.merchants.push((id, pose, tpl));
        }
        for order in world.workshops.iter().flat_map(|q| &q.orders).filter(|o| o.laid > 0 || !o.products.is_empty()) {
            if resources == 0 { break; }
            let Some((_, p, _)) = Self::ingredient_surface(
                &self.building_cut, cut, &self.scene.furniture_by_id, world, assets, order,
            ) else { continue; };
            if !main.intersects_sphere(p, 1.5)
                && !shadow.is_some_and(|s| s.intersects_sphere(p, 1.5)) { continue; }
            for item in order.worktop_items() {
                if resources == 0 { break; }
                if models.ensure_resource_mesh(device, assets, item.resource_id()) { resources -= 1; }
            }
        }
        for &i in &self.scene.items.visible {
            if resources == 0 { break; }
            let item = &world.dropped_items[i];
            if let Some(qb) = world.decay_stage(item.kind, item.food).and_then(|d| d.model.as_deref()) {
                if !models.has_entity_mesh(qb) && models.ensure_qb_mesh(device, assets, qb) { resources -= 1; }
            } else if models.ensure_resource_mesh(device, assets, item.kind) { resources -= 1; }
        }

        if resources > 0 && !world.campaigns.quest_storage.is_empty() && !models.has_entity_mesh(super::QUEST_CHEST) {
            models.ensure_qb_mesh(device, assets, super::QUEST_CHEST);
            resources -= 1;
        }
        let mut furnishings = if streaming { 1 } else { 2 };
        let mut request = |models: &mut ModelCache, uri: &str| {
            if furnishings > 0 && !models.has_entity_mesh(uri) {
                models.ensure_entity_mesh(device, assets, uri);
                furnishings -= 1;
            }
            furnishings > 0
        };
        for prop in &world.props {
            if let Some(uri) = &prop.hearth_uri {
                request(models, uri);
            }
        }
        self.scene.doors.visible_gates.clear();
        for gate in world.visits().filter_map(|v| v.dragon_gate()) {
            let pos = Vec3::from_array(gate.gate);
            let center = pos + Vec3::Y * 2.0;
            if !cut.entity_visible(pos.floor().as_ivec3()) || !(main.intersects_sphere(center, 3.5)
                || shadow.is_some_and(|s| s.intersects_sphere(center, 3.5))) { continue; }
            request(models, sh_sim::campaigns_visitors::DragonGuard::GATE_URI);
            self.scene.doors.visible_gates.push((gate.gate_id, pos));
        }
        if let Some(p) = preview {
            use crate::ui_mods::placement::Model;
            match p.model {
                Model::Fixture => { request(models, &p.uri); }
                Model::Item(id) => { models.ensure_resource_mesh(device, assets, id); }
                Model::Qb(_) => { models.ensure_qb_mesh(device, assets, &p.uri); }
                Model::Landmark => { models.ensure_landmark_mesh(device, assets, &p.uri); }
            }
            for (uri, _) in &p.variants { if !request(models, uri) { break; } }
        }
        if let Some(t) = template {
            for (_, fx) in t.visible_fixtures() {
                if !request(models, &fx.uri) { break; }
            }
        }
        for fx in draft {
            let pos = fx.local_pos.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            if main.intersects_sphere(pos, 3.0) && !request(models, &fx.uri) { break; }
        }
        //配件交接完成后保留落地实物，使用蓝图的楼层和矿井剖切范围。
        self.moving.site_items.clear();
        self.moving.storage_items.clear();
        let mut request_more = true;
        for &i in &self.scene.furniture.visible {
            let f = &world.furniture[i];
            let delivered = !f.built && f.delivery == sh_sim::installation::Delivery::OnSite;
            if !request_more && !delivered && f.storage.is_none() { continue; }
            if !self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri)) { continue; }
            if request_more { request_more = request(models, &f.uri); }
            if f.built && let Some(storage) = &f.storage && storage.used_slots() != 0
                && let Some(slots) = models.storage_slots.get(&f.uri) {
                let mut base = self.scene.fixture_models[i];
                if let Some(height) = world.floating_height(f) { base.w_axis.y += height - f.pos.y; }
                for (item, &slot) in storage.stored_items().zip(slots) {
                    self.moving.storage_items.push((i, item.resource_id(), base * slot));
                }
            }
            if delivered && world.terrain.fixture_support_at(f.cell - IVec3::Y)
                && let Some(kind) = models.reserve_model(world, &f.uri) {
                self.moving.site_items.push((f.cell, kind, f.yaw));
                if resources > 0 && models.ensure_resource_mesh(device, assets, kind) { resources -= 1; }
            }
        }
        for &(_, kind, _) in &self.moving.storage_items {
            if resources == 0 { break; }
            if models.ensure_resource_mesh(device, assets, kind) { resources -= 1; }
        }
        for site in world.unfinished_buildings() {
            if !self.plan_visible(site) { continue; }
            if !main.intersects_aabb(
                site.origin.as_vec3() - Vec3::ONE, (site.origin + site.size).as_vec3() + Vec3::ONE,
            ) { continue; }
            for fx in &site.fixtures {
                if fx.placed || !cut.entity_visible(fx.cell) { continue; }
                let delivered = fx.delivered_to_site();
                if !delivered && !request_more { continue; }
                if !self.building_cut.planned_fixture_visible(site.id, fx.cell, assets.catalog.get(&fx.uri)) { continue; }
                if request_more { request_more = request(models, &fx.uri); }
                //墙挂件没有可摆放成品的地面，交付后由安装轮廓变色提示。
                if !delivered || fx.wall_mounted { continue; }
                let kind = fx.delivered.map(|item| item.resource_id())
                    .or_else(|| models.reserve_model(world, fx.delivered_reserve.as_deref()?));
                if let Some(kind) = kind {
                    self.moving.site_items.push((fx.cell, kind, fx.yaw));
                    if resources > 0 && models.ensure_resource_mesh(device, assets, kind) { resources -= 1; }
                }
            }
        }
        if world.has_nests() || world.crops.planters.is_some() || !world.resources.water.pipes.is_empty() || !world.resources.fixtures.visuals.is_empty()
            || !world.resources.encounters.alterations.fixtures.is_empty()
            || !world.resources.activities.fishing.is_empty() || !world.resources.activities.research.is_empty()
            || !self.moving.sleeping_beds.is_empty() || !self.moving.patients.is_empty() {
            for &i in &self.scene.furniture.visible {
                if furnishings == 0 { break; }
                let f = &world.furniture[i];
                if f.fishery().is_some() {
                    for path in &world.resources.activities.fishing[&f.uri].models {
                        if models.ensure_equipment_mesh(device, assets, path, 0) {
                            furnishings -= 1;
                            if furnishings == 0 { break; }
                        }
                    }
                    if f.fish_trap().is_some() || furnishings == 0 { continue; }
                }
                if let Some(egg) = world.egg_model(f) && models.ensure_equipment_mesh(device, assets, egg, 0) {
                    furnishings -= 1;
                    continue;
                }
                if let Some(defs) = &world.crops.planters
                    && let Some(p) = f.planter.as_ref().and_then(|s| s.plant.as_ref()) {
                    for part in &defs.crops[p.crop].stages[p.stage].parts {
                        if models.ensure_equipment_mesh(device, assets, &part.model, ModelCache::PLANTER_PART) {
                            furnishings -= 1;
                            if furnishings == 0 { break; }
                        }
                    }
                    if furnishings == 0 { break; }
                }
                if let Some(qb) = f.pipe_model(&world.resources)
                    && models.ensure_equipment_mesh(device, assets, qb, 0) {
                    furnishings -= 1;
                    if furnishings == 0 { break; }
                }
                if let Some(qb) = self.moving.fixture_model(world, f)
                    && !models.has_entity_mesh(qb) && self.building_cut.fixture_visible(f, assets.catalog.get(&f.uri))
                {
                    models.ensure_qb_mesh(device, assets, qb);
                    furnishings -= 1;
                }
            }
        }
        self.moving.prepare_creatures(world, motion, cut, device, assets, models, main, shadow, creatures);
        equipment
    }
}

impl MovingObjects {
    //模组状态模型与床的被褥共用原家具的比例和坐标系。
    pub(super) fn fixture_model<'a>(&self, world: &'a GameWorld, f: &sh_sim::PlacedFurniture) -> Option<&'a str> {
        if !f.built { return None; }
        if let Some(model) = world.device_model(f) { return Some(model); }
        if let Some(n) = f.sculpture {
            return Some(&world.resources.encounters.alterations.options[n as usize].sculpture.as_ref()?.model);
        }
        if f.extensions != [0; 6] && let Some(model) = f.extension_rule(&world.resources)?.opened.as_deref() {
            return Some(model);
        }
        if let Some(sh_sim::activities::Activity::Research { mode, stage, .. }) = f.activity.as_deref() {
            return Some(&world.resources.activities.research[&f.uri].modes[*mode].stages[*stage].model);
        }
        if let Some(sh_sim::activities::Activity::Variant(n)) = f.activity.as_deref() {
            return world.resources.activities.refits[&f.uri][*n].variant.as_deref();
        }
        if let Some(qb) = f.visual_state.and_then(|v| world.resources.fixtures.visuals[v as usize].model.as_deref()) {
            return Some(qb);
        }
        if !f.is_bed || !(self.sleeping_beds.contains(&f.id)
            || f.occupant_citizen.is_some_and(|id| self.patients.contains(&id))) { return None; }
        let id = world.resources.find(&f.uri)?;
        world.resources.get(id).meta.furniture.as_ref()?.mounted_qb.as_deref()
    }

    //可见动物、怪物与防守装置优先加载骨架，同时纳入阴影视锥与地下剖面裁剪。
    #[allow(clippy::too_many_arguments)]
    fn prepare_creatures(
        &mut self, world: &GameWorld, motion: &RenderMotion, cut: &crate::map_marks::MiningCut,
        device: &wgpu::Device, assets: &AssetDatabase, models: &mut ModelCache,
        main: &Frustum, shadow: Option<&Frustum>, mut budget: usize,
    ) {
        let display_time = motion.display_time(world.sim_time);
        let visible_sphere = |center: Vec3, radius: f32| -> bool {
            main.intersects_sphere(center, radius)
                || shadow.is_some_and(|s| s.intersects_sphere(center, radius))
        };
        let mut request = |path: &str| {
            if budget == 0 || models.has_rigged_creature(path) { return; }
            budget -= 1;
            models.ensure_rigged_creature(device, assets, path);
            if models.rigged_creature(path).is_none() {
                models.ensure_qb_mesh(device, assets, path);
            }
        };
        self.hostiles.clear();
        let active_hostiles = world.hostiles.iter().enumerate()
            .map(|(i, m)| (CreatureRef::Active(i), m, motion.sample(m.id, Pose::hostile(m))));
        let removed_hostiles = world.flight_removals.hostiles.iter().enumerate().filter_map(|(i, (m, at))| {
            motion.sample_before_impact(m.id, Pose::hostile(m), *at, display_time)
                .map(|pose| (CreatureRef::Removed(i), m, pose))
        });
        for (slot, m, pose) in active_hostiles.chain(removed_hostiles) {
            if !world.hostile_on_map(m) { continue; }
            if m.kind.is_tentacle() && world.campaigns.titan.tentacles.iter().any(|t| t.unit == m.id) { continue; }
            if m.kind != sh_sim::MonsterKind::TitanGary && !cut.entity_visible(pose.pos.floor().as_ivec3()) { continue; }
            let radius = if m.kind == sh_sim::MonsterKind::TitanGary { 120.0 } else if m.kind.is_boss() { 5.0 } else { 2.5 };
            if !visible_sphere(pose.pos + Vec3::Y * 1.5, radius) { continue; }
            self.hostiles.push((slot, pose.align_bow(m, world)));
            request(world.hostile_model(m));
            if let Some(outfit) = world.expedition_outfit(m) { request(outfit); }
        }
        if world.scout_wolves().any(|(p, _, _)| world.terrain_visible(p.into()) && visible_sphere(Vec3::from_array(p) + Vec3::Y, 3.0)) {
            request(sh_sim::MonsterKind::GoblinWolf.qb_path());
        }
        let extensions = world.furniture.iter().filter(|f| f.built && f.extensions != [0; 6])
            .flat_map(|f| world.extension_poses(f).map(|p| (None, p)));
        for (id, visitor) in world.visitor_poses().chain(extensions) {
            if visitor.outfit.is_some() { continue; }
            let pos = id.map_or_else(|| Vec3::from_array(visitor.position), |id| motion.sample(id, Pose::guest(&visitor)).pos);
            if visible_sphere(pos + Vec3::Y, 3.0) {
                request(visitor.qb);
            }
        }
        self.wildlife.clear();
        let active_wildlife = world.wild_critters.iter().enumerate().map(|(i, w)| {
            (CreatureRef::Active(i), w, motion.sample(w.id, Pose::moving(w.pos, w.yaw, w.anim_time, w.moving)))
        });
        let removed_wildlife = world.flight_removals.wildlife.iter().enumerate().filter_map(|(i, (w, at))| {
            let now = Pose::moving(w.pos, w.yaw, w.anim_time, w.moving);
            motion.sample_before_impact(w.id, now, *at, display_time)
                .map(|pose| (CreatureRef::Removed(i), w, pose))
        });
        for (slot, w, pose) in active_wildlife.chain(removed_wildlife) {
            if !world.wildlife_in_view(w) { continue; }
            if !cut.entity_visible(pose.pos.floor().as_ivec3()) { continue; }
            if !visible_sphere(pose.pos + Vec3::Y * 0.6, 1.8) { continue; }
            self.wildlife.push((slot, pose));
            request(w.qb_path(world));
        }
        //猎物已经离开野生动物列表，单独按猎夹位置预取其骨架。
        for trap in world.trapping_zones.iter().flat_map(|z| &z.traps) {
            if let Some(animal) = trap.caught && cut.entity_visible(trap.cell)
                && visible_sphere(trap.cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5), 1.8) {
                request(animal.kind.wild_model(world));
            }
        }
        self.livestock.clear();
        for (i, l) in world.livestock.iter().enumerate() {
            let pose = motion.sample(l.id, Pose::moving(l.pos, l.yaw, l.anim_time, l.moving));
            if !cut.entity_visible(pose.pos.floor().as_ivec3()) { continue; }
            if !visible_sphere(pose.pos + Vec3::Y * 0.8, 1.8) { continue; }
            self.livestock.push((i, pose));
            request(l.qb_path(world));
        }
        drop(request);
        for &(slot, _) in &self.hostiles {
            if budget == 0 { break; }
            let m = slot.get(&world.hostiles, &world.flight_removals.hostiles);
            if let Some(model) = world.restraint_model(m.id) && models.ensure_equipment_mesh(device, assets, model, 0) {
                budget -= 1;
                if budget == 0 { break; }
            }
            for (model, _) in world.hostile_gear(m) {
                if models.ensure_equipment_mesh(device, assets, model, 0) {
                    budget -= 1;
                    if budget == 0 { break; }
                }
            }
        }
        let camps = world.camp_scenery().flat_map(|camp| {
            camp.props.iter().enumerate().filter_map(move |(index, p)| {
                if p.hp <= 0.0 { return None; }
                let pos = camp.prop_world_pos(&world.terrain, index);
                (world.terrain_explored(pos) && cut.entity_visible(pos.floor().as_ivec3()) && visible_sphere(pos + Vec3::Y * 2.0, 14.0))
                    .then_some(p.qb_path.as_str())
            })
        });
        let has_critter_trap = world.trapping_zones.iter().any(|tz| !tz.traps.is_empty());
        for path in camps
            .chain([true, false].into_iter().filter(|_| has_critter_trap).map(|armed| world.trapping_model(armed)))
            .chain(world.pasture_zones.iter().flat_map(|p| p.feed_piles.iter()
                .map(move |pile| pile.food(p.definition(&world.resources).unwrap()).model.as_str())))
        {
            if budget == 0 { break; }
            if !models.has_entity_mesh(path) {
                models.ensure_qb_mesh(device, assets, path);
                budget -= 1;
            }
        }
    }
}
