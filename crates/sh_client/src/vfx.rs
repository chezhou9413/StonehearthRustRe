use sh_assets::i18n as lang;
mod tracks;
mod traits;
mod debris;
mod waterfall;
mod surface;
mod emission;
mod geometry;
mod weather;
mod scenery;
mod relic;

use glam::{Mat4, Quat, Vec3};
use sh_assets::AssetDatabase;
use sh_assets::cubemitter::CubemitterDef;
use sh_sim::{CombatEffect, HarvestKind, PlacedFurniture, PropKind, SimEvent};

use crate::mesh::InstanceRaw;

//粒子保留出生时的朝向和各轴随机量，离开发射器后按自身曲线运动。
struct CubParticle {
    def_idx: usize,
    lamp: Option<u32>,
    pos: Vec3,
    dir: Vec3,
    base_speed: f32,
    vel_extra: Vec3,
    base_rotation: Quat,
    base_scale: f32,
    base_color: [f32; 4],
    axis_rand: [f32; 3],
    age: f32,
    max_age: f32,
}

//场景发射器按所属物件更新，动作触发的一次性爆发独立播放。
struct ActiveEmitter {
    scene: Option<scenery::Slot>,
    def_idx: usize,
    origin: Vec3,
    scale_mult: f32,
    force_one_shot: bool,
    elapsed: f32,
    emit_acc: f32,
    next_burst: usize,
    rotation: Quat,
    camera_offset: Option<Vec3>,
    sand_index: Option<usize>,
    gust: bool,
    looping: bool,
    remaining: Option<f32>,
    anchor: Option<(u32, traits::CitizenEffect, Vec3, Quat)>,
    flight: Option<tracks::flight::Link>,
    wave_index: Option<usize>,
    cat_aura: Option<usize>,
    nocturnal: bool,
    titan: bool,
}

impl ActiveEmitter {
    //持续效果由家具的点亮状态控制，限时演出另设结束时间。
    fn new(def_idx: usize, origin: Vec3, scale_mult: f32) -> Self {
        Self {
            scene: None, def_idx, origin, scale_mult, force_one_shot: false,
            elapsed: 0.0, emit_acc: 0.0, next_burst: 0, looping: true, remaining: None,
            rotation: Quat::from_rotation_x(std::f32::consts::FRAC_PI_2),
            anchor: None, flight: None, wave_index: None, cat_aura: None, nocturnal: false, camera_offset: None, sand_index: None, gust: false, titan: false,
        }
    }
}

//Stonehearth Cubemitter 特效引擎（区分 Alpha 半透明粒子与 Additive 发光粒子）
pub struct ParticleSystem {
    defs: Vec<CubemitterDef>,
    pub(crate) geometry: geometry::Geometry,
    effects: tracks::SceneEffects,
    pub lightning: f32,
    fire_def_indices: Vec<(usize, f32)>,
    waterfall: [usize; 4],
    idx_dust_poof: usize,
    idx_level_up: usize,
    idx_level_up_spiral: usize,
    idx_firework_orange: usize,
    idx_firework_blue: usize,
    idx_heal_single: usize,
    idx_combat_slam: usize,
    idx_death_poof: usize,
    idx_trap_spark: usize,
    idx_trap_poof: usize,
    idx_tonic_stamina: usize,
    idx_tonic_courage: usize,
    idx_tonic_energy: usize,
    idx_tonic_strength: usize,
    idx_talisman: usize,
    idx_torch_fire: usize,
    idx_forge_coals: usize,
    weather: weather::WeatherEffects,
    waterfalls: waterfall::Waterfalls,
    surface: surface::WaterSurface,
    debris: Vec<debris::Debris>,
    combat: crate::combat_vfx::CombatVisuals,
    active_emitters: Vec<ActiveEmitter>,
    night_towns: sh_sim::PlayerSet,
    flights: std::collections::HashMap<u32, tracks::flight::Anchor>,
    flight_segments: Vec<tracks::flight::Segment>,
    citizen_anchors: std::collections::HashMap<(u32, traits::CitizenEffect), traits::Anchor>,
    pub(crate) effect_lights: Vec<tracks::Light>,
    relic_flashes: Vec<relic::Active>,
    scenery: scenery::Scenery,
    rng: u32,
}

impl ParticleSystem {
    //启动或重新挂载内容包时一并解析轨道并上传所需的粒子模型。
    pub fn load(device: &wgpu::Device, assets: &AssetDatabase, models: &crate::model_cache::ModelCache) -> Result<Self, String> {
        let mut defs = Vec::new();
        let push = |defs: &mut Vec<CubemitterDef>, uri: &str| -> Result<usize, String> {
            let def = assets
                .load_cubemitter(uri)
                .map_err(|e| lang::trf("client.vfx.load_original_effects_failed", &[format_args!("{uri}"), format_args!("{e}")]))?;
            let idx = defs.len();
            defs.push(def);
            Ok(idx)
        };
        let push_or = |defs: &mut Vec<CubemitterDef>, uri: &str, fallback: usize| -> usize {
            match assets.load_cubemitter(uri) {
                Ok(def) => {
                    let idx = defs.len();
                    defs.push(def);
                    idx
                }
                Err(_) => fallback,
            }
        };

        //仅供没有独立灯光轨道的炉具使用，营地火塘读取实体的完整效果。
        let flame = push(&mut defs, "stonehearth/data/horde/particles/fire/fire_red/fire.red.main.cubemitter.json")?;
        let embers = push(&mut defs, "stonehearth/data/horde/particles/fire/fire_red/fire.red.embers.cubemitter.json")?;
        let fire_def_indices = vec![
            (push(&mut defs, "stonehearth/data/horde/particles/fire/fire_red/fire.red.base.cubemitter.json")?, 0.25),
            (push(&mut defs, "stonehearth/data/horde/particles/fire/fire_red/fire.red.base_dense.cubemitter.json")?, 0.30),
            (flame, 0.30),
            (embers, 0.35),
        ];

        let waterfall = [
            push(&mut defs, "stonehearth/data/horde/particles/water/waterfall.flat.cubemitter.json")?,
            push(&mut defs, "stonehearth/data/horde/particles/water/waterfall_sparkles.flat.cubemitter.json")?,
            push(&mut defs, "stonehearth/data/horde/particles/water/waterfall_base.flat.cubemitter.json")?,
            push(&mut defs, "stonehearth/data/horde/particles/water/waterfall_base_ripples.flat.cubemitter.json")?,
        ];
        let idx_dust_poof = push(&mut defs, "stonehearth/data/horde/particles/dust_poof/dust_poof.cubemitter.json")?;
        let idx_grey_dust = push(&mut defs, "stonehearth/data/horde/particles/dust_poof/grey_dust_poof.cubemitter.json")?;
        let idx_level_up = push_or(&mut defs, "stonehearth/data/horde/particles/level_up/level_up.cubemitter.json", idx_dust_poof);
        let idx_level_up_spiral = push_or(&mut defs, "stonehearth/data/horde/particles/level_up/level_up_spiral.cubemitter.json", idx_level_up);
        let idx_firework_orange = push_or(&mut defs, "stonehearth/data/horde/particles/fireworks/fireworks.flower.orange.cubemitter.json", idx_level_up);
        let idx_firework_blue = push_or(&mut defs, "stonehearth/data/horde/particles/fireworks/fireworks.flower.blue.cubemitter.json", idx_firework_orange);
        let idx_heal_single = push_or(&mut defs, "stonehearth/data/horde/particles/heal/single_target_heal.cubemitter.json", idx_level_up);
        let idx_combat_hit = push_or(&mut defs, "stonehearth/data/horde/particles/combat/hit.cubemitter.json", idx_dust_poof);
        let idx_combat_slam = push_or(&mut defs, "stonehearth/data/horde/particles/combat/slam.cubemitter.json", idx_combat_hit);
        let idx_death_poof = push_or(&mut defs, "stonehearth/data/horde/particles/death/death_poof.cubemitter.json", idx_grey_dust);
        let idx_bs_sparks = push_or(&mut defs, "stonehearth/data/horde/particles/work/blacksmith/sparks.cubemitter.json", idx_combat_hit);
        let idx_trap_spark = push_or(&mut defs, "stonehearth/data/horde/particles/sparks/clamp_trap_spark.cubemitter.json", idx_bs_sparks);
        let idx_trap_poof = push_or(&mut defs, "stonehearth/data/horde/particles/dust_poof/critter_trap_poof.cubemitter.json", idx_dust_poof);
        let idx_tonic_stamina = push_or(&mut defs, "stonehearth/data/horde/particles/buff/tonic/buff_tonic_stamina_large.cubemitter.json", idx_level_up);
        let idx_tonic_courage = push_or(&mut defs, "stonehearth/data/horde/particles/buff/tonic/buff_tonic_courage_large.cubemitter.json", idx_level_up);
        let idx_tonic_energy = push_or(&mut defs, "stonehearth/data/horde/particles/buff/tonic/buff_tonic_energy_large.cubemitter.json", idx_level_up);
        let idx_tonic_strength = push_or(&mut defs, "stonehearth/data/horde/particles/buff/tonic/buff_tonic_strength_large.cubemitter.json", idx_level_up);
        let idx_talisman = push_or(&mut defs, "stonehearth/data/horde/particles/talisman/talisman.cubemitter.json", idx_level_up);
        let idx_torch_fire = push_or(&mut defs, "stonehearth/data/horde/particles/fire/torch/torch_fire.cubemitter.json", flame);
        let idx_forge_coals = push_or(&mut defs, "stonehearth/data/horde/particles/fire/forge_coals.cubemitter.json", embers);

        let effects = tracks::SceneEffects::load(assets, models, &mut defs);
        Ok(Self {
            geometry: geometry::Geometry::load(device, assets, &defs)?,
            defs,
            effects,
            lightning: 0.0,
            fire_def_indices,
            waterfall,
            idx_dust_poof,
            idx_level_up,
            idx_level_up_spiral,
            idx_firework_orange,
            idx_firework_blue,
            idx_heal_single,
            idx_combat_slam,
            idx_death_poof,
            idx_trap_spark,
            idx_trap_poof,
            idx_tonic_stamina,
            idx_tonic_courage,
            idx_tonic_energy,
            idx_tonic_strength,
            idx_talisman,
            idx_torch_fire,
            idx_forge_coals,
            weather: Default::default(),
            waterfalls: Default::default(),
            surface: Default::default(),
            debris: Vec::new(),
            combat: Default::default(),
            active_emitters: Vec::new(),
            night_towns: Default::default(),
            flights: Default::default(),
            flight_segments: Vec::new(),
            citizen_anchors: Default::default(),
            effect_lights: Vec::new(),
            relic_flashes: Vec::new(),
            scenery: Default::default(),
            rng: 0x517cc1b7,
        })
    }

    //采石按挥镐速度采样主手。树叶的挂点相对人物朝向，偏移使用世界单位。
    pub fn harvest_impact(&mut self, models: &crate::model_cache::ModelCache, world: &sh_sim::GameWorld, citizen: &sh_sim::Citizen,
                          pos: Vec3, yaw: f32, pickaxe: bool) {
        let tracks = if pickaxe { &self.effects.mine } else { &self.effects.chop };
        let root = Mat4::from_translation(pos) * Mat4::from_rotation_y(yaw + std::f32::consts::PI);
        tracks.attach_to_rig(&mut self.active_emitters, root, true, |bone, time| {
            let key = crate::citizen_models::CitizenVisualKey::from_citizen(world, citizen);
            let rig = crate::model_cache::CitizenRigKind::for_model(key);
            let scale = models.citizen_variant_map.get(&key).map_or(0.1, |&idx| models.citizen_templates[idx].render_scale);
            let pose = crate::motion::Pose {
                pos, yaw, anim_state: sh_sim::AnimState::Work,
                anim_time: time * world.resources.construction_rules().mine_speed, anim_blend: 1.0,
                ..crate::motion::Pose::citizen(citizen)
            };
            let entity = Mat4::from_scale_rotation_translation(Vec3::splat(scale), Quat::from_rotation_y(yaw), pos);
            let matrix = models.sample_citizen_part_matrix_for(rig, &pose, entity, bone);
            let (_, rotation, position) = matrix.to_scale_rotation_translation();
            Mat4::from_rotation_translation(rotation, position)
        });
    }

    //按居民表情动作的帧时间采样双手或头部位置，纸屑和爱心沿各自的轨道播放。
    pub fn citizen_emote_effect(&mut self, models: &crate::model_cache::ModelCache, world: &sh_sim::GameWorld, citizen: &sh_sim::Citizen,
                              pos: Vec3, action: sh_sim::AnimState) {
        use crate::model_cache::CitizenRigKind;
        use sh_sim::AnimState;
        let index = match action {
            AnimState::Confetti => 0,
            AnimState::WatchUp => 1,
            _ => return,
        };
        let key = crate::citizen_models::CitizenVisualKey::from_citizen(world, citizen);
        let rig = CitizenRigKind::for_model(key);
        let scale = models.citizen_variant_map.get(&key).map_or(0.1, |&idx| models.citizen_templates[idx].render_scale);
        let entity = glam::Mat4::from_translation(pos) * glam::Mat4::from_rotation_y(citizen.yaw)
            * glam::Mat4::from_scale(Vec3::splat(scale));
        self.effects.emotes[index].attach_to_rig(&mut self.active_emitters, entity, false, |bone, time| {
            let pose = crate::motion::Pose {
                anim_state: action, anim_blend: 1.0, anim_time: time, ..crate::motion::Pose::citizen(citizen)
            };
            models.sample_citizen_part_matrix_for(rig, &pose, entity, bone)
        });
    }

    //来宾使用自己的庆祝剪辑，将纸屑绑定到抛洒时的双手。
    pub fn guest_confetti(&mut self, entity: Mat4, rig: &crate::creature_models::RiggedCreature,
                          emote: &sh_assets::vanilla::town_trials::GuestAction) {
        self.effects.emotes[0].attach_to_rig(&mut self.active_emitters, entity, false, |bone, time| {
            rig.sample_clip(entity, bone, &emote.animation, time * emote.speed, false)
        });
    }

    //泰坦主体消失后，粒子沿死亡动画的骨骼继续播放。
    pub fn titan_effect(&mut self, name: &str, entity: glam::Mat4, rig: &crate::creature_models::RiggedCreature,
                        clip: &sh_assets::rig::RigAnimation) {
        let start = self.active_emitters.len();
        self.effects.titan[name].attach_to_rig(&mut self.active_emitters, entity, false, |bone, time| {
            rig.sample_clip(entity, bone, clip, time, false)
        });
        for em in &mut self.active_emitters[start..] { em.titan = true; }
    }

    //返回灯具自身的灯光轨道，双烛台等保留独立的光源。
    pub fn lights(&self, uri: &str) -> &[tracks::Light] {
        if uri == "stonehearth:decoration:corrupt:firepit_titan" { return &self.effects.portal[1].lights; }
        self.effects.lamps.get(uri).or_else(|| self.effects.fountains.get(uri))
            .map_or(&[], |t| t.lights.as_slice())
    }

    //窑炉待机的余烬与开工后的火光从两组效果中分别取得。
    pub fn workshop_lights(&self, motion: &crate::motion::RenderMotion, f: &PlacedFurniture) -> Option<&[tracks::Light]> {
        let pair = self.effects.workshops.get(&f.uri)?;
        let active = motion.bench(f.id).is_some();
        Some(&pair[usize::from(active)].lights)
    }

    //切换世界时清除与旧实体关联的发射器和光源。
    pub fn reset_world_emitters(&mut self) {
        self.effect_lights.clear();
        self.relic_flashes.clear();
        self.lightning = 0.0;
        self.geometry.reset();
        self.weather = Default::default();
        self.waterfalls.clear();
        self.surface = Default::default();
        self.debris.clear();
        self.combat = Default::default();
        self.active_emitters.clear();
        self.night_towns = Default::default();
        self.flights.clear();
        self.citizen_anchors.clear();
        self.scenery.clear();
    }

    fn rand_f32(&mut self) -> f32 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        (self.rng >> 8) as f32 / ((1u32 << 24) as f32)
    }

    //分发场景事件，附着在居民骨骼的动作由客户端按姿态单独采样。
    pub fn handle_sim_event(&mut self, event: SimEvent, terrain: &sh_sim::VoxelWorld) {
        match event {
            SimEvent::HarvestComplete { pos, kind: HarvestKind::OakTree(_), .. } => {
                self.effects.tree_harvest.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::HarvestHit { .. } | SimEvent::HarvestComplete { .. } => {}
            SimEvent::ItemDelivered { animated: true, .. } => {}
            SimEvent::ItemPickedUp { pos } | SimEvent::ItemDelivered { pos, .. } => {
                self.spawn_burst_from_def(self.idx_dust_poof, pos + Vec3::new(0.0, 0.2, 0.0), 4, 0.42);
            }
            SimEvent::Waterfall { .. } | SimEvent::FlightStart { .. } | SimEvent::FlightTurn { .. } | SimEvent::FlightEnd { .. } => {}
            SimEvent::GizmoAction { kind, pos, yaw } => {
                if let Some(track) = self.effects.gizmos.get(&kind) {
                    track.attach(&mut self.active_emitters, pos, yaw, false);
                }
            }
            //扬尘随挥镐动作挂在主手，地形变更不重复喷发。
            SimEvent::TerrainDug { .. } => {}
            SimEvent::DrakeImpact { pos, normal, radius, shattered } => {
                let blast = radius > 0.0;
                let at = pos + normal * 0.1;
                if shattered {
                    self.scatter_chips(at, normal, if blast { 14 } else { 3 });
                    self.spawn_burst_from_def(self.idx_dust_poof, at, if blast { 10 } else { 2 }, 0.85);
                }
                self.spawn_burst_from_def(self.idx_trap_spark, at, if blast { 24 } else { 3 }, 0.8);
                if blast {
                    self.spawn_burst_from_def(self.idx_firework_orange, at, 32, radius * 0.7);
                    self.spawn_burst_from_def(self.idx_torch_fire, at, 16, radius);
                }
                //余焰贴着破坏后露出的表面，水中和空爆处不留悬空火苗。
                if let Some(hit) = terrain.raycast(at, -normal, radius.max(1.3))
                    && terrain.fixture_support_at(hit.cell) {
                    let surface = at - normal * hit.distance + hit.normal.as_vec3() * 0.08;
                    let mut fire = ActiveEmitter::new(self.idx_torch_fire, surface, if blast { 2.4 } else { 0.85 });
                    fire.remaining = Some(if blast { 2.6 } else { 1.25 });
                    self.active_emitters.push(fire);
                }
            }
            SimEvent::FarmHoeSwing { pos, yaw, race, same_cell } => {
                let hoe = &self.effects.hoe[crate::model_cache::CitizenRigKind::hoe_index(race)];
                let first = self.active_emitters.len();
                hoe.attach(&mut self.active_emitters, pos, yaw + std::f32::consts::PI, false);
                //站在目标田格内时没有朝向向量，扬尘留在脚下，保留骨架规定的高度和时间。
                if same_cell {
                    for em in &mut self.active_emitters[first..] {
                        em.origin.x = pos.x.floor() + 0.5;
                        em.origin.z = pos.z.floor() + 0.5;
                    }
                }
            }
            //作物生长直接切换模型，采摘动作只播放人物动画。
            SimEvent::FarmWaterChanged { .. } | SimEvent::FarmSoilTilled { .. } | SimEvent::FarmCropPlanted { .. }
            | SimEvent::FarmCropGrown { .. } | SimEvent::FarmCropHarvested { .. } => {}
            SimEvent::BuildHammerHit { pos, yaw, at, .. } => {
                self.effects.hammer[0].hammer_hit(&mut self.active_emitters, pos, yaw, at);
            }
            SimEvent::ScaffoldChanged { pos } => {
                self.spawn_burst_from_def(self.idx_dust_poof, pos, 4, 0.38);
            }
            SimEvent::FurnitureBuilt { .. } | SimEvent::SummonStonePlaced { .. } | SimEvent::MedicineUsed { .. } => {}
            SimEvent::BuildingCompleted { .. } | SimEvent::BuildingCelebration { .. }
            | SimEvent::CitizenEmote { .. } => {}
            SimEvent::GoblinWork { pos, yaw } => {
                self.effects.goblin_work.attach(&mut self.active_emitters, pos, yaw, false);
            }
            SimEvent::TravelerDeparted { pos } | SimEvent::GoblinDeparted { pos } | SimEvent::GolemUndeployed { pos } => {
                self.effects.departure.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::ShelfSale { pos } => {
                self.effects.shelf_sale.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::SupportRemoved { pos } | SimEvent::ObjectDestroyed { pos } => {
                self.effects.destroyed.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::BuildingDemolished { .. } => {}
            SimEvent::BuildingDebris { pos, first, offset, size, color } => self.scatter(pos, first, offset, size, color),
            SimEvent::CitizenPromoted { pos, .. } => {
                //换装瞬间在居民脚下启动上升、辉光和螺旋三条轨道。
                self.effects.level_up.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::CryptGuards { pos } => {
                self.effects.crypt_guards.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::UndeadDissolve { pos } => {
                self.effects.undead_dissolve.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::DragonDeparture { pos } => {
                self.effects.dragon_departure.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::JackoTransformed { pos } => {
                self.effects.jacko_flash.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::JackoSwipe { .. } => {}
            SimEvent::StoryArrival { pos } => {
                self.effects.story_pet_arrived.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::CitizenDispatch { pos } => {
                self.effects.dispatch.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::CitizenLevelUp { citizen_id, pos, .. } => {
                self.effects.level_up.attach_bone(&mut self.active_emitters, citizen_id,
                    traits::CitizenEffect::Event, glam::Mat4::from_translation(pos), 0.0, &self.defs);
            }
            SimEvent::GearEquipped { citizen_id, kind, pos, .. } => {
                if let Some(tracks) = self.effects.equip(kind) {
                    tracks.attach_bone(&mut self.active_emitters, citizen_id,
                        traits::CitizenEffect::Event, glam::Mat4::from_translation(pos), 0.0, &self.defs);
                }
            }
            SimEvent::UndeadInfection { citizen_id, pos } => {
                self.effects.undead_infection.attach_bone(&mut self.active_emitters, citizen_id,
                    traits::CitizenEffect::Event, glam::Mat4::from_translation(pos), 0.0, &self.defs);
            }
            SimEvent::ClericHealed { citizen_id, pos, aura, .. } => {
                let tracks = if aura { &self.effects.pulse_target } else { &self.effects.healed };
                tracks.attach_bone(&mut self.active_emitters, citizen_id,
                    traits::CitizenEffect::Event, glam::Mat4::from_translation(pos), 0.0, &self.defs);
            }
            SimEvent::EnemyHealed { id, pos, .. } => {
                self.effects.healed.attach_bone(&mut self.active_emitters, id,
                    traits::CitizenEffect::EnemyHealed, glam::Mat4::from_translation(pos), 0.0, &self.defs);
            }
            SimEvent::ClericPulse { pos } => {
                self.effects.pulse.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::HearthBlessed { pos } => {
                self.effects.hearth_blessing.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TitanWardPulse { pos, kind, hit } => {
                self.effects.wards[&(kind, hit)].attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TitanRelic { pos, slayer } => {
                let index = usize::from(slayer);
                self.effects.relic[index].attach(&mut self.active_emitters, pos, 0.0, false);
                let mix = self.rand_f32();
                self.relic_flashes.push(relic::Active::new(relic::Source::Relic(index), pos, mix));
            }
            SimEvent::TentacleClose { .. } | SimEvent::TentacleDeath { vanished: false, .. } => {}
            SimEvent::TentacleDeath { pos, vanished: true } => {
                self.effects.tentacle_vanish.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TitanDissolved { pos } => {
                let start = self.active_emitters.len();
                self.effects.titan_explosion.attach(&mut self.active_emitters, pos, 0.0, false);
                for em in &mut self.active_emitters[start..] { em.titan = true; }
            }
            SimEvent::VictoryFireworks { pos } => {
                self.effects.fireworks.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::LightningStrike { pos, corrupted, ground, alternate } => {
                let pair = if corrupted { &self.effects.corrupted } else { &self.effects.lightning };
                pair[usize::from(alternate)].attach(&mut self.active_emitters, pos, 0.0, false);
                if corrupted && ground {
                    self.effects.corrupt_ground.attach(&mut self.active_emitters, pos, 0.0, false);
                }
                self.lightning = 0.35;
            }
            SimEvent::TownTierUp { .. } => {}
            SimEvent::MarketStall { pos, effect } => {
                self.effects.market[usize::from(effect)].attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::AlterEffect { pos, effect } => {
                self.effects.alterations[usize::from(effect)].attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TownUpgradeEffect { pos, effect } => {
                self.effects.upgrades[effect].attach(&mut self.active_emitters, pos, 0.0, false);
                let mix = self.rand_f32();
                self.relic_flashes.push(relic::Active::new(relic::Source::Upgrade(effect), pos, mix));
            }
            SimEvent::ItemCrafted { pos, .. } => {
                self.effects.item_created.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TrapperWork { pos, armed } => {
                if !armed { self.effects.snared.attach(&mut self.active_emitters, pos, 0.0, false); }
                let effect = if armed { &self.effects.trap_arm } else { &self.effects.trap_trigger };
                effect.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TrapHarvest { pos } => {
                self.effects.trap_harvest.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::AnimalRenewed { pos } => {
                self.effects.animal_renewed.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TerrainPatchSpawn { pos } => {
                self.effects.terrain_patch.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::ConditionEffect { pos, effect } => {
                self.effects.symptoms[&effect].attach(&mut self.active_emitters, pos, 0.0, false);
            }
            SimEvent::TonicUsed { pos, kind } if kind == sh_assets::vanilla::tonics::TonicKind::Purify as u8 => {
                if let Some(tracks) = &self.effects.purify { tracks.attach(&mut self.active_emitters, pos, 0.0, false); }
            }
            SimEvent::TonicUsed { pos, kind } => {
                let def = match kind {
                    0 => self.idx_tonic_stamina,
                    1 => self.idx_tonic_courage,
                    2 => self.idx_tonic_energy,
                    _ => self.idx_tonic_strength,
                };
                self.spawn_burst_from_def(def, pos + Vec3::new(0.0, 1.2, 0.0), 18, 0.70);
                self.spawn_burst_from_def(self.idx_level_up_spiral, pos + Vec3::new(0.0, 0.8, 0.0), 12, 0.55);
            }
            SimEvent::Combat(effect) | SimEvent::FlightImpact { effect, .. } => self.combat_effect(effect, 0.0),
            SimEvent::BannerPlaced { pos, .. } => {
                self.spawn_one_shot(self.idx_dust_poof, pos, 0.7);
            }
            SimEvent::Teleported { from, to, .. } => {
                for pos in [from, to] {
                    self.effects.teleport_blast.attach(&mut self.active_emitters, pos, 0.0, false);
                }
                self.effects.teleport_end.attach(&mut self.active_emitters, to, 0.0, false);
            }
            SimEvent::SignalPing { pos, .. } => {
                self.spawn_burst_from_def(self.idx_talisman, pos + Vec3::new(0.0, 1.4, 0.0), 16, 0.60);
            }
            SimEvent::QuestAccepted { pos, .. } => {
                self.spawn_burst_from_def(self.idx_talisman, pos + Vec3::new(0.0, 1.4, 0.0), 14, 0.56);
                self.spawn_burst_from_def(self.idx_level_up_spiral, pos + Vec3::new(0.0, 0.8, 0.0), 10, 0.48);
            }
            SimEvent::QuestCompleted { pos, is_epic, .. } => {
                let n = if is_epic { 22 } else { 14 };
                self.spawn_burst_from_def(self.idx_firework_orange, pos + Vec3::new(0.0, 2.3, 0.0), n, 0.72);
                self.spawn_burst_from_def(self.idx_firework_blue, pos + Vec3::new(0.0, 2.8, 0.0), n - 4, 0.68);
                self.spawn_burst_from_def(self.idx_level_up, pos + Vec3::new(0.0, 1.4, 0.0), 14, 0.58);
            }
            SimEvent::TitanSummoned { pos, slayer } => {
                self.effects.summon[usize::from(slayer)].attach(&mut self.active_emitters, pos, 0.0, false);
                self.lightning = 0.35;
            }
            SimEvent::QuestFailed { .. }
            | SimEvent::ShopTraded { .. }
            | SimEvent::CropSeedUsed { .. }
            | SimEvent::TownTonicResult { .. }
            | SimEvent::StockpileCreated { .. }
            | SimEvent::FarmCreated { .. }
            | SimEvent::FarmChangeRejected { .. }
            | SimEvent::AnimalZoneCreated { .. }
            | SimEvent::BuildingPlaced { .. }
            | SimEvent::SeasonChanged { .. }
            | SimEvent::ModWorkFinished { .. } | SimEvent::DayPhaseChanged { .. }
            | SimEvent::TownAlertToggled { .. }
            | SimEvent::WeatherChanged { .. }
            | SimEvent::ChatReceived => {}
        }
    }

    //飞行接触按帧内时点开始，火花和击败烟尘只推进接触之后的时间。
    pub(crate) fn combat_effect(&mut self, effect: CombatEffect, delay: f32) {
        let first = self.active_emitters.len();
        if let CombatEffect::MonsterAttack { from, kind: sh_sim::MonsterKind::SnaringTentacle, .. } = effect {
            self.effects.snare.attach(&mut self.active_emitters, from, 0.0, false);
            return;
        }
        if matches!(effect, CombatEffect::Block { .. }
            | CombatEffect::Parry { .. } | CombatEffect::Dodge { .. }
            | CombatEffect::MonsterAttack { .. }) {
            return;
        }
        self.combat.emit(effect, delay);
        match effect {
            CombatEffect::Impact { pos } | CombatEffect::SlowHit { pos } | CombatEffect::FireHit { pos } => {
                self.effects.impact.attach(&mut self.active_emitters, pos, 0.0, false);
            }
            CombatEffect::SurfaceImpact { pos } => {
                //地形和建筑直接使用接触点，不叠加角色受击高度。
                self.effects.impact.attach(&mut self.active_emitters, pos, 0.0, false);
                for em in &mut self.active_emitters[first..] { em.origin = pos; }
            }
            CombatEffect::Block { .. } | CombatEffect::Parry { .. } | CombatEffect::Dodge { .. } => {}
            CombatEffect::Cleave { pos } => {
                self.spawn_burst_from_def(self.idx_combat_slam, pos + Vec3::new(0.0, 0.7, 0.0), 12, 0.62);
            }
            //战吼由实际受嘲讽的敌人在头顶显示警戒动画。
            CombatEffect::TauntShout { .. } => {}
            CombatEffect::Heal { pos } => {
                self.spawn_burst_from_def(self.idx_heal_single, pos + Vec3::new(0.0, 0.9, 0.0), 10, 0.52);
            }
            CombatEffect::TurretFire { from, .. } => {
                self.spawn_burst_from_def(self.idx_dust_poof, from + Vec3::new(0.0, 0.9, 0.0), 5, 0.40);
            }
            CombatEffect::TrapTrigger { pos } => {
                self.spawn_burst_from_def(self.idx_trap_spark, pos + Vec3::new(0.0, 0.4, 0.0), 10, 0.52);
                self.spawn_burst_from_def(self.idx_trap_poof, pos + Vec3::new(0.0, 0.3, 0.0), 8, 0.48);
            }
            CombatEffect::Defeat { pos, .. } => {
                self.spawn_one_shot(self.idx_death_poof, pos + Vec3::new(0.0, 0.6, 0.0), 0.70);
            }
            CombatEffect::Attack { .. }
            | CombatEffect::MonsterAttack { .. }
            | CombatEffect::Cast { .. } => {}
        }
        for em in &mut self.active_emitters[first..] { em.elapsed -= delay; }
    }

    //一次性效果播放一轮，即使素材本身标注了循环。
    fn spawn_one_shot(&mut self, def_idx: usize, origin: Vec3, scale_mult: f32) {
        let mut emitter = ActiveEmitter::new(def_idx, origin, scale_mult);
        emitter.force_one_shot = true;
        self.active_emitters.push(emitter);
    }

    //每座城镇的猫各有三个形态槽，变身和离场只撤下对应的发射器，旧粒子继续消散。
    fn follow_visiting_cats(&mut self, world: &sh_sim::GameWorld) {
        let mut cats = [None; sh_sim::MAX_TOWNS * 3];
        if world.visits().any(|v| v.cats_active()) {
            for w in &world.wild_critters {
                if !matches!(w.kind, sh_sim::CritterKind::Jacko | sh_sim::CritterKind::Koda) { continue; }
                let Some(town) = world.towns.iter().find(|t| t.story.visits.has_cat(w.id)) else { continue };
                let guardian = town.story.visits.guarding_cat();
                let slot = match w.kind {
                    sh_sim::CritterKind::Jacko if guardian == Some(w.id) => 2,
                    sh_sim::CritterKind::Jacko => 0,
                    sh_sim::CritterKind::Koda => 1,
                    _ => continue,
                };
                cats[3 * town.owner as usize + slot] = Some(Vec3::from_array(w.pos) + Vec3::Y * [0.65, 0.35, 1.6][slot]);
            }
        }
        let mut attached = [false; sh_sim::MAX_TOWNS * 3];
        self.active_emitters.retain_mut(|em| {
            let Some(i) = em.cat_aura else { return true };
            let Some(pos) = cats[i] else { return false };
            em.origin = pos;
            attached[i] = true;
            true
        });
        for (i, pos) in cats.into_iter().enumerate() {
            let Some(pos) = pos else { continue };
            if attached[i] { continue; }
            let start = self.active_emitters.len();
            self.effects.cat_aura[i % 3].attach(&mut self.active_emitters, pos, 0.0, true);
            for em in &mut self.active_emitters[start..] { em.cat_aura = Some(i); }
        }
    }

    //入夜按城镇人口在周围散布发光粒子，黎明统一移除。
    fn night_swarms(&mut self, world: &sh_sim::GameWorld, dark: bool) {
        if self.effects.night.is_empty() { return; }
        if !dark {
            if !self.night_towns.is_empty() {
                self.active_emitters.retain(|em| !em.nocturnal);
                self.night_towns = Default::default();
            }
            return;
        }
        let data = world.resources.vanilla.as_ref().unwrap();
        for p in &world.players {
            let owner = p.player_id;
            if !p.is_camp_placed || self.night_towns.contains(owner) { continue; }
            let Some(slot) = self.effects.night.iter().position(|(i, _)| p.kingdom_profile == Some(*i)
                || data.kingdoms[*i as usize].biome == world.biome) else { continue };
            self.night_towns.insert(owner);
            let start = self.active_emitters.len();
            for &pos in world.landmark_lights(owner) {
                self.effects.night[slot].1.attach(&mut self.active_emitters, pos.into(), 0.0, true);
            }
            for index in 0..world.immigration_capacity(owner).0 as usize {
                if let Some(pos) = world.night_swarm(owner, index) {
                    self.effects.night[slot].1.attach(&mut self.active_emitters, pos, 0.0, true);
                }
            }
            for em in &mut self.active_emitters[start..] { em.nocturnal = true; }
        }
    }

    //按模拟进度同步环境和角色特效。
    pub fn update(
        &mut self,
        dt: f32,
        motion: &crate::motion::RenderMotion,
        world: &sh_sim::GameWorld,
        rainbow: Option<Vec3>,
        hide_weather: bool,
        is_dark: bool,
        camera: &crate::camera::OrbitCamera,
    ) {
        let _timing = sh_assets::profile::subsystem("client.vfx.particle_effects", concat!(module_path!(), "::update"));
        self.combat.advance(dt);
        self.step_relic_lights(dt);
        self.lightning = (self.lightning - dt * 2.0).max(0.0);
        self.sync_scenery(motion, world, if hide_weather { None } else { rainbow }, is_dark, dt);

        //暂停时仍同步镜头和天气挂点，不推进发射时钟。
        self.sync_weather(world, camera, dt, hide_weather);
        if dt <= 0.0 || world.paused {
            return;
        }

        //每个波头的三条发射轨随模拟坐标前进，已喷出的尾迹留在原地消散。
        let fronts = world.campaigns.titan.wave.as_ref().map(|w| &w.fronts);
        let mut attached = 0u32;
        self.active_emitters.retain_mut(|em| {
            let Some(i) = em.wave_index else { return true };
            let Some(pos) = fronts.and_then(|f| f[i]) else { return false };
            em.origin = pos;
            attached |= 1 << i;
            true
        });
        if let Some(fronts) = fronts {
            for (i, pos) in fronts.iter().enumerate() {
                let Some(pos) = pos else { continue };
                if attached & (1 << i) != 0 { continue; }
                let start = self.active_emitters.len();
                self.effects.storm_head.attach(&mut self.active_emitters, *pos, 0.0, true);
                for e in &mut self.active_emitters[start..] { e.wave_index = Some(i); }
            }
        }
        self.night_swarms(world, is_dark);
        self.follow_visiting_cats(world);
        self.follow_flights(motion, dt);
        self.advance_debris(dt, world);
        {
            let _timing = sh_assets::profile::system("client.vfx.particle_launch");
            self.advance_emitters(dt, camera.eye_position());
            self.advance_waterfalls(dt, world, camera.eye_position());
        }

        //瀑布按解析抛物线和地形阻挡推进，其他效果按各自的速度曲线运动。
        let _movement = sh_assets::profile::system("client.vfx.particle_motion_recycling");
        self.geometry.advance(|p| {
            p.age += dt;
            if p.age < 0.0 { return; }
            if let Some(layer) = self.waterfall.iter().position(|&id| id == p.def_idx) {
                self.waterfalls.advance_particle(p, layer, dt, world);
                return;
            }
            if p.age >= p.max_age { return; }
            let def = &self.defs[p.def_idx];
            let t = (p.age / p.max_age).clamp(0.0, 1.0);

            let speed_mult = def
                .speed_over_life
                .as_ref()
                .map(|c| c.sample(t, p.axis_rand[0]))
                .unwrap_or(1.0);
            let mut vel = p.dir * (p.base_speed * speed_mult) + p.vel_extra;
            let value = |curve: &Option<sh_assets::cubemitter::ScalarCurve>, axis: usize| {
                curve.as_ref().map_or(0.0, |c| c.sample(t, p.axis_rand[axis]))
            };
            let acceleration = Vec3::new(value(&def.accel_x, 0), value(&def.accel_y, 1), value(&def.accel_z, 2));
            vel += Vec3::new(value(&def.vel_x, 0), value(&def.vel_y, 1), value(&def.vel_z, 2));
            //帧中途生成的粒子只积分出生后的时间。
            let elapsed = dt.min(p.age);
            p.pos += (vel + acceleration * (0.5 * elapsed)) * elapsed;
            p.vel_extra += acceleration * elapsed;
            if def.height_shadowed {
                let cell = p.pos.floor().as_ivec3();
                let terrain = &world.terrain;
                if terrain.in_bounds(cell.x, cell.y, cell.z) &&
                    (terrain.is_sheltered(cell.x, cell.y, cell.z) || terrain.is_solid_support(cell.x, cell.y, cell.z)) {
                    p.age = p.max_age;
                }
            }
        });
    }

    //按材质与网格提交实例。切层使用粒子所在位置，避免用长条模型的端点判定可见性。
    pub fn collect_instances(&mut self, cut: &crate::map_marks::MiningCut, visible_lamps: &std::collections::HashSet<u32>,
                             flames: &[(sh_sim::walk::mount::Flame, f32)], world: &sh_sim::GameWorld) {
        let _timing = sh_assets::profile::subsystem("client.vfx.particle_preparation", concat!(module_path!(), "::collect_instances"));
        self.geometry.clear();
        self.combat.collect(self.geometry.combat());
        for &(fire, time) in flames {
            crate::combat_vfx::flame(self.geometry.combat(), fire, time, &world.terrain);
        }
        for ball in &world.fireballs {
            crate::combat_vfx::fireball(self.geometry.combat(), ball, world.sim_time);
        }
        Self::collect_debris(&self.debris, self.geometry.shaded());
        let sliced = !cut.unrestricted();
        if sliced {
            let visible = |p: &InstanceRaw| cut.entity_visible(Vec3::from_array([
                p.model[3][0], p.model[3][1], p.model[3][2],
            ]).floor().as_ivec3());
            self.geometry.shaded().retain(visible);
            self.geometry.combat().retain(visible);
        }
        let srgb_f32_to_lin = |v: f32| -> f32 {
            if v <= 0.04045 {
                v / 12.92
            } else {
                ((v + 0.055) / 1.055).powf(2.4)
            }
        };

        self.geometry.collect(|p| {
            if p.age < 0.0 || (sliced && !cut.entity_visible(p.pos.floor().as_ivec3()))
                || p.lamp.is_some_and(|id| !visible_lamps.contains(&id)) { return None; }
            let def = &self.defs[p.def_idx];
            let t = (p.age / p.max_age).clamp(0.0, 1.0);
            let rgba = def.sample_color_srgb(t, p.axis_rand[0], p.base_color);
            if rgba[3] <= 0.008 {
                return None;
            }

            let scale_curve = def
                .scale_over_life
                .as_ref()
                .map(|c| c.sample(t, p.axis_rand[0]))
                .unwrap_or(1.0);
            let s = p.base_scale * scale_curve;
            let angle = |curve: &Option<sh_assets::cubemitter::ScalarCurve>, axis: usize| {
                curve.as_ref().map_or(0.0, |c| c.sample(t, p.axis_rand[axis]).to_radians())
            };
            let rot = if self.waterfall.contains(&p.def_idx) {
                p.base_rotation
            } else {
                //火花等单轴旋转只需一组正余弦，多轴仍按原始顺序组合。
                match (&def.rot_x, &def.rot_y, &def.rot_z) {
                    (None, None, None) => p.base_rotation,
                    (Some(x), None, None) => p.base_rotation * Quat::from_rotation_x(x.sample(t, p.axis_rand[0]).to_radians()),
                    (None, Some(y), None) => p.base_rotation * Quat::from_rotation_y(y.sample(t, p.axis_rand[1]).to_radians()),
                    (None, None, Some(z)) => p.base_rotation * Quat::from_rotation_z(z.sample(t, p.axis_rand[2]).to_radians()),
                    _ => p.base_rotation * Quat::from_euler(glam::EulerRot::YXZ,
                        angle(&def.rot_y, 1), angle(&def.rot_x, 0), angle(&def.rot_z, 2)),
                }
            };
            //瀑布主水柱按落点水面裁切下端，避免拉伸体素穿过河床。
            let (pos, scale) = if p.def_idx == self.waterfall[0] {
                let full_h = s + p.age * 1.4;
                let top_y = p.pos.y + full_h * 0.5;
                let bot_y = (p.pos.y - full_h * 0.5).max(p.base_speed);
                let h = top_y - bot_y;
                if h <= 0.001 {
                    return None;
                }
                (Vec3::new(p.pos.x, (top_y + bot_y) * 0.5, p.pos.z), Vec3::new(s, h, s))
            } else if p.def_idx == self.waterfall[3] {
                (p.pos, Vec3::new(s, s * 0.12, s))
            } else {
                (
                    p.pos,
                    Vec3::from_array(std::array::from_fn(|axis| {
                        let start = def.axis_start[axis].as_ref().map_or(1.0, |v| v.sample(0.0, p.axis_rand[axis]));
                        let curve = def.axis_scale[axis].as_ref().map_or(1.0, |v| v.sample(t, p.axis_rand[axis]));
                        s * start * curve
                    })),
                )
            };
            //方块网格起点为零，体素文件在加载时已经居中。偏移量使用模型自己的单位。
            let mut offset = Vec3::from_array(def.mesh_offset);
            if def.mesh.is_none() { offset -= Vec3::splat(0.5); }
            let model = Mat4::from_scale_rotation_translation(scale, rot, pos + rot * (scale * offset));

            Some(InstanceRaw {
                model: model.to_cols_array_2d(),
                tint: [
                    srgb_f32_to_lin(rgba[0]),
                    srgb_f32_to_lin(rgba[1]),
                    srgb_f32_to_lin(rgba[2]),
                    rgba[3],
                ],
            })
        });
    }
}
