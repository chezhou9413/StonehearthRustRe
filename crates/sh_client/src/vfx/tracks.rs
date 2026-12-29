use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::{Quat, Vec3};
use serde_json::Value;
use sh_assets::{AssetDatabase, cubemitter::CubemitterDef};

use super::ActiveEmitter;

pub(super) mod flight;

//特效定义里的偏移和时间都相对实体与演出起点。
struct EmitterTrack {
    def: usize,
    bone: Option<String>,
    offset: Vec3,
    rotation: Quat,
    start: f32,
    duration: Option<f32>,
    looping: bool,
}

impl EmitterTrack {
    //中途看到工匠或工位时跳过已经结束的阶段，保留本轮尚未经过的爆发点。
    fn resume(&self, pos: Vec3, rotation: Quat, age: f32, defs: &[CubemitterDef]) -> Option<ActiveEmitter> {
        let mut em = ActiveEmitter::new(self.def, pos, 1.0);
        em.rotation = rotation * self.rotation;
        em.looping = self.looping;
        em.elapsed = age - self.start;
        em.remaining = self.duration.map(|d| d - em.elapsed.max(0.0));
        if em.remaining.is_some_and(|s| s <= 0.0) { return None; }
        let def = &defs[self.def];
        if em.elapsed >= def.duration_sec {
            if !em.looping { return None; }
            em.elapsed %= def.duration_sec;
        }
        if em.elapsed > 0.0 {
            em.next_burst = def.rate.bursts.partition_point(|key| key.time < em.elapsed);
        }
        Some(em)
    }
}

//骨骼上的循环灯光保留强度曲线，提交给渲染器时只携带本帧的采样值。
pub(crate) struct Light {
    pub offset: Vec3,
    pub radius: f32,
    pub color: [f32; 4],
    cycle: Option<Box<(f32, sh_assets::cubemitter::ScalarCurve)>>,
}

impl Light {
    //静态灯和已经取样的动态灯都使用世界空间的位置和颜色。
    pub(super) fn fixed(offset: Vec3, radius: f32, color: [f32; 4]) -> Self {
        Self { offset, radius, color, cycle: None }
    }

    //同一角色同一轮使用固定的曲线插值，暂停和联机重绘时不重新抽取亮度。
    pub(super) fn on_bone(&self, bone: glam::Mat4, id: u32, elapsed: f32) -> Self {
        let mut color = self.color;
        if let Some((duration, curve)) = self.cycle.as_deref() {
            let phase = elapsed / duration;
            let seed = id.wrapping_mul(0x9e37_79b1) ^ (phase as u32);
            let mix = (seed.wrapping_mul(0x9e37_79b1) >> 8) as f32 / 16_777_216.0;
            color[3] = curve.sample(phase.fract(), mix);
        }
        Self::fixed(bone.transform_point3(self.offset), self.radius, color)
    }
}

#[derive(Default)]
pub(super) struct Tracks {
    emitters: Vec<EmitterTrack>,
    pub lights: Vec<Light>,
    pub relic_light: Option<Box<super::relic::Flash>>,
}

pub(super) struct SceneEffects {
    pub fixture_states: Vec<Option<Tracks>>,
    flights: HashMap<sh_sim::ProjectileKind, Tracks>,
    weapon_effects: HashMap<sh_sim::ProjectileKind, (Tracks, Tracks)>,
    pub gizmos: HashMap<sh_sim::ResourceId, Tracks>,
    equip_tracks: Vec<Tracks>,
    equip_effects: HashMap<sh_sim::ResourceId, usize>,
    pub held_effects: HashMap<sh_sim::ResourceId, Tracks>,
    pub impact: Tracks,
    pub burning: Tracks,
    pub lamps: HashMap<String, Tracks>,
    pub light_fire: Tracks,
    pub spin: Tracks,
    pub power_spike: Tracks,
    pub shield_block: Tracks,
    pub parry: Tracks,
    pub corrupt_cast: [[Tracks; 3]; 2],
    pub entling_mage_attack: [Tracks; 2],
    pub ogre_stomp: Tracks,
    pub ogre_spin: Tracks,
    pub zilla_fire: Tracks,
    pub wolf_breath: Tracks,
    pub corrupt_wolf_breath: Tracks,
    pub firepit: Tracks,
    pub fountains: HashMap<String, Tracks>,
    pub workshops: HashMap<String, [Tracks; 2]>,
    pub item_created: Tracks,
    pub level_up: Tracks,
    pub cleric_cast: [Tracks; 3],
    pub receiving: Tracks,
    pub healed: Tracks,
    pub pulse: Tracks,
    pub pulse_target: Tracks,
    pub rainbow: Tracks,
    pub dispatch: Tracks,
    pub dragon_departure: Tracks,
    pub crypt_guards: Tracks,
    pub crypt_idle: Tracks,
    pub crypt_candle: Tracks,
    pub undead_dissolve: Tracks,
    pub undead_infection: Tracks,
    pub story_pet_arrived: Tracks,
    pub jacko_flash: Tracks,
    pub cat_aura: [Tracks; 3],
    pub night: Vec<(u8, Tracks)>,
    pub destroyed: Tracks,
    pub departure: Tracks,
    pub goblin_work: Tracks,
    pub shelf_sale: Tracks,
    pub terrain_patch: Tracks,
    pub animal_renewed: Tracks,
    pub trap_arm: Tracks,
    pub trap_trigger: Tracks,
    pub snared: Tracks,
    pub trap_harvest: Tracks,
    pub snare: Tracks,
    pub tentacle_close: Tracks,
    pub tentacle_hold: Tracks,
    pub tentacle_vanish: Tracks,
    pub cast: [Tracks; 3],
    pub geomancer_work: [Tracks; 3],
    pub craft: Vec<Vec<(Option<String>, Tracks)>>,
    pub hammer: [Tracks; 2],
    pub hoe: [Tracks; 3],
    pub chop: Tracks,
    pub mine: Tracks,
    pub tree_harvest: Tracks,
    pub beard: Tracks,
    pub furious: Tracks,
    pub guest_effects: HashMap<u16, Tracks>,
    pub symptoms: HashMap<usize, Tracks>,
    pub purify: Option<Tracks>,
    pub emotes: [Tracks; 2],
    pub expressions: HashMap<sh_sim::AnimState, Tracks>,
    pub teleport: Tracks,
    pub teleport_blast: Tracks,
    pub teleport_end: Tracks,
    pub summon: [Tracks; 2],
    pub relic: [Tracks; 2],
    pub lightning: [Tracks; 2],
    pub corrupted: [Tracks; 2],
    pub corrupt_ground: Tracks,
    pub storm_head: Tracks,
    pub weather: [Tracks; 4],
    pub wind: [Tracks; 2],
    pub sandstorm: Tracks,
    pub portal: [Tracks; 2],
    pub flies: Tracks,
    pub fireworks: Tracks,
    pub titan_explosion: Tracks,
    pub hearth_blessing: Tracks,
    pub wards: HashMap<(sh_sim::ResourceId, bool), Tracks>,
    pub upgrades: Vec<Tracks>,
    pub market: Vec<Tracks>,
    pub alterations: Vec<Tracks>,
    pub summons: HashMap<usize, Tracks>,
    pub unit_fx: Vec<(Option<String>, Tracks)>,
    pub enemy_fx: HashMap<String, HashMap<sh_sim::AnimState, usize>>,
    pub pet_fx: HashMap<u16, usize>,
    pub titan: HashMap<&'static str, Tracks>,
    pub slayer: [Tracks; 3],
}

//相对路径从图形资源目录解析，绝对路径保留资源包名。
fn asset_path(path: &str) -> String {
    if path.starts_with('/') || path.contains("/data/horde/") {
        path.trim_start_matches('/').to_owned()
    } else {
        format!("stonehearth/data/horde/{path}")
    }
}

impl Tracks {
    //同一发射器的多个挂点共享定义，时间、位置分别保存。
    fn load(assets: &AssetDatabase, defs: &mut Vec<CubemitterDef>, cache: &mut HashMap<String, usize>,
            uri: &str, origin: Vec3) -> Self {
        let mut tracks = Self::default();
        let doc = match assets.registry.load_merged_json(&assets.vfs, uri) {
            Ok(doc) => doc,
            Err(e) => {
                log::warn!("{}", lang::trf("client.vfx.read_effects_failed", &[format_args!("{uri}"), format_args!("{e}")]));
                return tracks;
            }
        };
        let Some(entries) = doc.get("tracks").and_then(Value::as_object) else { return tracks };
        for (name, track) in entries {
            let transform = &track["transforms"];
            let xyz = |key: &str| transform[key].as_f64().unwrap_or(0.0) as f32;
            let offset = origin + Vec3::new(xyz("x"), xyz("y"), xyz("z"));
            if let Some(path) = track["cubemitter"].as_str() {
                let path = asset_path(path);
                let def = if let Some(&id) = cache.get(&path) {
                    id
                } else {
                    match assets.load_cubemitter(&path) {
                        Ok(def) => {
                            let id = defs.len();
                            defs.push(def);
                            cache.insert(path, id);
                            id
                        }
                        Err(e) => {
                            log::warn!("{}", lang::trf("client.vfx.load_particles_failed", &[format_args!("{uri}"), format_args!("{path}"), format_args!("{e}")]));
                            continue;
                        }
                    }
                };
                let start = sh_assets::rig::effect_start_seconds(track);
                let duration = track["end_time"].as_f64().map(|end| end as f32 / 1000.0 - start)
                    .filter(|&d| d > 0.0);
                let emitter = EmitterTrack {
                    def, offset, start, duration,
                    rotation: Quat::from_euler(glam::EulerRot::XYZ, xyz("rx").to_radians(), xyz("ry").to_radians(), xyz("rz").to_radians()),
                    bone: track["bone"].as_str().map(str::to_owned),
                    looping: track["loop"].as_bool().unwrap_or(defs[def].loops),
                };
                //地术与治疗效果的双手轨道同名，解析后只保留了副手记录。
                if (uri.ends_with("/cast_geomancer.json") || uri.ends_with("/work_geomancer.json")
                    || uri == "stonehearth:effects:heal:in_progress_cast")
                    && emitter.bone.as_deref() == Some("offHand")
                    && matches!(name.as_str(), "Trail" | "Glow" | "Burst_Glow") {
                    tracks.emitters.push(EmitterTrack { bone: Some("mainHand".into()), ..emitter });
                }
                tracks.emitters.push(emitter);
            } else if let Some(path) = track["light"].as_str() {
                let light = match assets.registry.load_merged_json(&assets.vfs, &asset_path(path)) {
                    Ok(doc) => doc,
                    Err(e) => { log::warn!("{}", lang::trf("client.vfx.load_light_failed", &[format_args!("{uri}"), format_args!("{path}"), format_args!("{e}")])); continue; }
                };
                let rules = &assets.vanilla.orc_war.recruitment;
                if uri == rules.cleanse.effect || uri == rules.monument.effect
                    || assets.vanilla.celebrations.effects.iter().any(|e| e.uri == uri)
                {
                    tracks.relic_light = super::relic::Flash::read(&light, track, offset).map(Box::new);
                    if tracks.relic_light.is_none() { log::warn!("{}", lang::trf("client.vfx.facility_effectiveness_invalid_light_curve", &[format_args!("{uri}"), format_args!("{path}")])); }
                    continue;
                }
                let rgb = &light["color"]["start"]["values"];
                let channel = |i: usize| rgb[i].as_f64().unwrap_or(1.0) as f32;
                let profile = &light["intensity"]["over_lifetime"];
                let intensity = profile["values"][0].as_f64().unwrap_or(1.0) as f32;
                let radius = light["radius"]["start"]["values"][0].as_f64().unwrap_or(10.0) as f32;
                let mut source = Light::fixed(offset, radius, [channel(0), channel(1), channel(2), intensity]);
                if track["bone"].is_string() && light["loops"] == true
                    && matches!(profile["kind"].as_str(), Some("CURVE" | "RANDOM_BETWEEN_CURVES" | "RANDOM_BETWEEN")) {
                    let Some(ms) = light["duration"].as_f64().filter(|v| *v > 0.0) else {
                        log::warn!("{}", lang::trf("client.vfx.effects_bone_light_lacking_life", &[format_args!("{uri}"), format_args!("{path}")]));
                        continue;
                    };
                    source.cycle = Some(Box::new((ms as f32 * 0.001, sh_assets::cubemitter::parse_scalar(profile))));
                }
                tracks.lights.push(source);
            }
        }
        tracks
    }

    //已到击中帧的采集事件立即发射，整段演出仍按各轨道的开始时间等待。
    pub fn attach_to_rig(&self, emitters: &mut Vec<ActiveEmitter>, entity: glam::Mat4,
                         at_impact: bool, sample: impl Fn(&str, f32) -> glam::Mat4) {
        for track in &self.emitters {
            let transform = track.bone.as_deref().map_or(entity, |bone| {
                sample(sh_assets::rig::normalize_bone_name(bone), track.start)
            });
            let mut em = ActiveEmitter::new(track.def, transform.transform_point3(track.offset), 1.0);
            em.rotation = transform.to_scale_rotation_translation().1 * track.rotation;
            em.elapsed = if at_impact { 0.0 } else { -track.start };
            em.remaining = track.duration;
            em.force_one_shot = track.duration.is_none();
            em.looping = track.looping;
            emitters.push(em);
        }
    }

    //工坊动作的挂点由特效指定，同一骨骼上的多个发射器共用姿态。
    fn craft_bones(mut self) -> Vec<(Option<String>, Self)> {
        let mut groups = Vec::<(Option<String>, Self)>::new();
        for mut emitter in std::mem::take(&mut self.emitters) {
            let bone = emitter.bone.take();
            if let Some((_, tracks)) = groups.iter_mut().find(|(name, _)| *name == bone) {
                tracks.emitters.push(emitter);
            } else {
                groups.push((bone, Self { emitters: vec![emitter], ..Default::default() }));
            }
        }
        if !self.lights.is_empty() { groups.push((None, self)); }
        groups
    }

    //按施法动作的三个挂点分组，同一个骨骼每帧只需采样一次。
    fn cast_bones(self) -> [Self; 3] {
        let mut bones = [Self::default(), Self::default(), Self::default()];
        for emitter in self.emitters {
            let index = match emitter.bone.as_deref() {
                Some("mainHand") => 0,
                Some("offHand") => 1,
                Some("carry") => 2,
                _ => continue,
            };
            bones[index].emitters.push(emitter);
        }
        bones
    }

    //人物挂点随姿态更新。联机中途看到的施法从已经过的时间开始播放。
    pub(super) fn attach_bone(&self, active: &mut Vec<ActiveEmitter>, id: u32, kind: super::traits::CitizenEffect,
                               bone: glam::Mat4, elapsed: f32, defs: &[CubemitterDef]) {
        let rotation = bone.to_scale_rotation_translation().1;
        for track in &self.emitters {
            let pos = bone.transform_point3(track.offset);
            let Some(mut em) = track.resume(pos, rotation, elapsed, defs) else { continue };
            em.anchor = Some((id, kind, track.offset, track.rotation));
            active.push(em);
        }
    }

    //工位按实际操作进度挂接，载入已有订单时不补喷开工阶段的火花。
    pub(super) fn attach_workbench(&self, out: &mut Vec<ActiveEmitter>, pos: Vec3, yaw: f32,
                                   age: f32, defs: &[CubemitterDef]) {
        let rotation = Quat::from_rotation_y(yaw);
        for track in &self.emitters {
            if let Some(em) = track.resume(pos + rotation * track.offset, rotation, age, defs) {
                out.push(em);
            }
        }
    }

    //家具按自身朝向旋转挂点，限时轨道到期后停止继续生成粒子。
    pub fn attach(&self, emitters: &mut Vec<ActiveEmitter>, pos: Vec3, yaw: f32, persistent: bool) -> bool {
        self.attach_at(emitters, pos, yaw, persistent, None)
    }

    //按实体的世界坐标与朝向输出静态点光源。
    pub(super) fn push_lights(&self, out: &mut Vec<Light>, pos: Vec3, yaw: f32) {
        if self.lights.is_empty() { return; }
        let rotation = Quat::from_rotation_y(yaw);
        for light in &self.lights {
            out.push(Light::fixed(pos + rotation * light.offset, light.radius, light.color));
        }
    }

    //落锤通知已经到达轨道起点，固定使用当时的工位和朝向。
    pub(super) fn hammer_hit(&self, emitters: &mut Vec<ActiveEmitter>, pos: Vec3, yaw: f32, at: f32) {
        self.attach_at(emitters, pos, yaw + std::f32::consts::PI, false, Some(at));
    }

    //普通效果从头播放。按动作时点触发时只启动对应的发射器。
    fn attach_at(&self, emitters: &mut Vec<ActiveEmitter>, pos: Vec3, yaw: f32, persistent: bool, at: Option<f32>) -> bool {
        let before = emitters.len();
        let rotation = Quat::from_rotation_y(yaw);
        for track in &self.emitters {
            if at.is_some_and(|start| start != track.start) { continue; }
            let mut em = ActiveEmitter::new(track.def, pos + rotation * track.offset, 1.0);
            em.rotation = rotation * track.rotation;
            em.elapsed = at.unwrap_or(0.0) - track.start;
            em.remaining = track.duration;
            em.force_one_shot = !persistent && track.duration.is_none();
            em.looping = track.looping;
            emitters.push(em);
        }
        emitters.len() > before
    }
}

impl SceneEffects {
    //按装备物品编号获取去重后的换装粒子轨道。
    pub fn equip(&self, kind: sh_sim::ResourceId) -> Option<&Tracks> {
        let &index = self.equip_effects.get(&kind)?;
        self.equip_tracks.get(index)
    }

    //读取已挂载的灯具、工位、喷泉和模拟事件效果。
    pub fn load(assets: &AssetDatabase, models: &crate::model_cache::ModelCache, defs: &mut Vec<CubemitterDef>) -> Self {
        let mut cache = HashMap::new();
        let mut load = |uri: &str, offset| Tracks::load(assets, defs, &mut cache, uri, offset);
        let mut lamps = HashMap::new();
        let fixture_states = assets.resources.fixtures.visuals.iter()
            .map(|v| v.effect.as_ref().map(|uri| load(uri, Vec3::ZERO))).collect();
        let mut fountains = HashMap::new();
        let mut workshops = HashMap::new();
        let mut gizmos = HashMap::new();
        let mut weapon_effects: HashMap<_, _> = assets.vanilla.constants.archery.weapons.values().map(|w| {
            (w.flight.kind, (load(&w.effect, Vec3::ZERO), load(&w.impact, Vec3::ZERO)))
        }).collect();
        let mut summons = HashMap::new();
        let mut unit_fx = Vec::new();
        let mut enemy_fx = HashMap::new();
        let mut pet_fx = HashMap::new();
        let gm = &assets.vanilla.monsters_gm;
        for unit in assets.resources.creatures.mod_units.iter().filter(|d| !d.effects.is_empty()) {
            if let Some(m) = gm.mod_monsters.iter().find(|d| d.entity == unit.entity) {
                let mut lookup = HashMap::new();
                for (motion, _) in gm.monsters[&m.tuning_key].moves.clips() {
                    let Some(fx) = unit.effects.get(motion.effect()) else { continue };
                    lookup.insert(sh_sim::world_gameplay::strikes::animation(motion), unit_fx.len());
                    unit_fx.push((fx.bone.clone(), load(&fx.source, Vec3::ZERO)));
                }
                enemy_fx.insert(m.tuning_key.clone(), lookup);
            } else if let Some(index) = gm.mod_critters.iter().position(|d| d.entity == unit.entity) {
                let fx = &unit.effects["attack"];
                pet_fx.insert(index as u16, unit_fx.len());
                unit_fx.push((fx.bone.clone(), load(&fx.source, Vec3::ZERO)));
            }
        }
        for (slot, skill) in assets.resources.abilities.skills.iter().enumerate() {
            if let Some(uri) = skill.projectile.as_ref().and_then(|p| p.impact.as_deref()) {
                weapon_effects.insert(sh_sim::ProjectileKind::Skill(slot), (Tracks::default(), load(uri, Vec3::ZERO)));
            }
            if let Some(pack) = &skill.summon && !pack.effects.is_empty() {
                let mut combined = Tracks::default();
                for uri in &pack.effects {
                    let tracks = load(uri, Vec3::ZERO);
                    combined.emitters.extend(tracks.emitters);
                    combined.lights.extend(tracks.lights);
                }
                summons.insert(slot, combined);
            }
        }
        let mut wards = HashMap::new();
        let mut equip_tracks = Vec::new();
        let mut equip_effects = HashMap::new();
        let mut held_effects = HashMap::new();
        let mut equip_by_uri: HashMap<&str, usize> = HashMap::new();
        for item in &assets.resources.items {
            if let Some(spec) = &item.meta.siege_gizmo {
                gizmos.insert(item.id, load(&spec.effect, Vec3::ZERO));
                //机关的开火轨由动作事件播放，飞行物只额外绑定命中特效。
                if let Some(shot) = &spec.projectile && let Some(uri) = &shot.impact {
                    weapon_effects.insert(shot.flight.kind, (Tracks::default(), load(uri, Vec3::ZERO)));
                }
            }
            if let Some(spec) = &item.meta.titan_ward {
                for (hit, uri) in [(false, &spec.area_effect), (true, &spec.target_effect)] {
                    if let Some(uri) = uri { wards.insert((item.id, hit), load(uri, Vec3::ZERO)); }
                }
            }
            //按效果标识去重，共用同一换装效果的装备只加载一次。
            if let Some(uri) = item.meta.equipment.as_ref().and_then(|e| e.equip_effect.as_deref())
                .filter(|uri| !uri.is_empty()) {
                let index = *equip_by_uri.entry(uri).or_insert_with(|| {
                    let index = equip_tracks.len();
                    equip_tracks.push(load(uri, Vec3::ZERO));
                    index
                });
                equip_effects.insert(item.id, index);
            }
            //武器网格导入时镜像了局部 Z 轴，挂点和旋转也要做同一坐标变换。
            if let Some(uri) = item.meta.equipment.as_ref().and_then(|e| e.held_effect.as_deref()) {
                let mut tracks = load(uri, Vec3::ZERO);
                for track in &mut tracks.emitters {
                    track.offset.z = -track.offset.z;
                    let q = track.rotation;
                    track.rotation = Quat::from_xyzw(-q.x, -q.y, q.z, q.w);
                }
                for light in &mut tracks.lights { light.offset.z = -light.offset.z; }
                held_effects.insert(item.id, tracks);
            }
            if let Some(bench) = item.meta.furniture.as_ref().and_then(|s| s.workshop.as_ref()) {
                let tracks = [bench.idle_effect.as_deref(), bench.work_effect.as_deref()]
                    .map(|uri| uri.map(|u| load(u, Vec3::ZERO)).unwrap_or_default());
                if tracks.iter().any(|t| !t.emitters.is_empty() || !t.lights.is_empty()) {
                    workshops.insert(item.uri.clone(), tracks);
                }
            }
            if let Some(effect) = item.meta.lamp.as_ref().and_then(|lamp| lamp.light_effect.as_deref()) {
                let mut tracks = load(effect, Vec3::ZERO);
                //静态灯具的挂点相对模型原点，先转向再减掉与网格相同的枢轴偏移。
                if let Some(spec) = &item.meta.furniture {
                    let turn = Quat::from_rotation_y(spec.model_yaw);
                    let pivot = if spec.static_pivot { spec.model_origin } else { Vec3::ZERO };
                    for track in &mut tracks.emitters {
                        track.offset = turn * track.offset - pivot;
                        track.rotation = turn * track.rotation;
                    }
                    for light in &mut tracks.lights { light.offset = turn * light.offset - pivot; }
                }
                lamps.insert(item.uri.clone(), tracks);
            }
            if item.uri.contains("fountain") || item.uri.contains(":decoration:hearth:") || item.uri.ends_with(":blessed")
                || item.meta.titan_ward.is_some()
                || matches!(item.meta.geomancy, Some(sh_assets::vanilla::geomancy::Geomancy::Water { .. }
                    | sh_assets::vanilla::geomancy::Geomancy::Patch { .. })) {
                match assets.registry.load_merged_json(&assets.vfs, &item.uri) {
                    Ok(entity) => {
                        if let Some(effect) = entity.pointer("/components/effect_list/default").and_then(Value::as_str) {
                            fountains.insert(item.uri.clone(), load(effect, Vec3::ZERO));
                        }
                    }
                    Err(e) => log::warn!("{}", lang::trf("client.vfx.resident_effect_reading_scene_entity", &[format_args!("{}", item.uri), format_args!("{e}")])),
                }
            }
        }
        let spell = &assets.vanilla.constants.cleric_spell;
        Self {
            unit_fx, enemy_fx, pet_fx,
            lamps, fountains, workshops, gizmos, equip_tracks, equip_effects, held_effects, fixture_states,
            guest_effects: assets.resources.encounters.guest_effects.iter().enumerate().filter_map(|(i, effect)|
                effect.visual.as_ref().map(|uri| (i as u16, load(uri, Vec3::ZERO)))).collect(),
            symptoms: assets.resources.sleep_rules().health.special.iter().flat_map(|r| &r.conditions).enumerate()
                .filter_map(|(i, def)| def.visual.as_ref().map(|uri| (i, load(uri, Vec3::ZERO)))).collect(),
            purify: assets.resources.tonics().purify_effect.as_deref().map(|uri| load(uri, Vec3::ZERO)),
            craft: models.crafts.entries.iter().map(|action| load(&action.uri, Vec3::ZERO).craft_bones()).collect(),
            cleric_cast: load(&spell.casting, Vec3::ZERO).cast_bones(),
            receiving: load(&spell.receiving, Vec3::ZERO),
            healed: load(&spell.healed, Vec3::ZERO),
            pulse: load(&spell.pulse, Vec3::ZERO),
            pulse_target: load(&spell.pulse_target, Vec3::ZERO),
            impact: load("stonehearth:effects:hit_sparks:hit_effect", Vec3::ZERO),
            burning: assets.vanilla.constants.archery.arrows.fire_effect.as_deref()
                .map(|uri| load(uri, Vec3::ZERO)).unwrap_or_default(),
            weapon_effects,
            summons,
            flights: models.flights.iter().map(|(&kind, visual)| {
                let Some(effect) = &visual.effect else { return (kind, Tracks::default()) };
                let mut tracks = load(effect, Vec3::ZERO);
                for track in &mut tracks.emitters {
                    //效果朝负 Z，网格转换后朝正 Z。挂点坐标已经随网格转换。
                    let turn = Quat::from_rotation_y(std::f32::consts::PI);
                    track.rotation = turn * track.rotation;
                    track.offset = turn * track.offset;
                    if track.bone.as_deref() == Some("attPoint") { track.offset += visual.attachment; }
                }
                (kind, tracks)
            }).collect(),
            light_fire: load("stonehearth/data/rigs/entities/humans/effects/light_fire.json", Vec3::ZERO),
            spin: load("stonehearth/data/rigs/entities/humans/effects/combat_1h_forehand_spin.json", Vec3::ZERO),
            power_spike: load("stonehearth/data/rigs/entities/humans/effects/combat_power_spike.json", Vec3::ZERO),
            shield_block: load("stonehearth/data/rigs/entities/humans/effects/combat_1h_shield_block.json", Vec3::ZERO),
            parry: load("stonehearth/data/rigs/entities/humans/effects/combat_1h_parry.json", Vec3::ZERO),
            corrupt_cast: ["combat_1h_forehand", "combat_1h_backhand"].map(|name| load(
                &format!("stonehearth/data/rigs/entities/corruption/corrupt_hearthling/effects/{name}.json"),
                Vec3::ZERO,
            ).cast_bones()),
            entling_mage_attack: ["combat_1h_forehand", "combat_1h_backhand"].map(|name| load(
                &format!("stonehearth/data/rigs/entities/monster/forest/entling_mage/effects/{name}.json"),
                Vec3::ZERO,
            )),
            ogre_stomp: load("stonehearth/data/rigs/entities/monster/ogre/effects/combat_stomp.json", Vec3::ZERO),
            ogre_spin: load("stonehearth/data/rigs/entities/monster/ogre/effects/combat_1h_forehand_spin.json", Vec3::ZERO),
            zilla_fire: load("stonehearth/data/rigs/entities/monster/forest/zilla/effects/combat_cast.json", Vec3::ZERO),
            wolf_breath: load("stonehearth/data/rigs/entities/monster/undead/wolf_skeleton/effects/combat_1h_forehand.json", Vec3::ZERO),
            corrupt_wolf_breath: load("stonehearth/data/rigs/entities/corruption/corrupt_wolf/effects/combat_1h_forehand.json", Vec3::ZERO),
            firepit: load("stonehearth:effects:firepit_effect", Vec3::ZERO),
            item_created: load("stonehearth:effects:item_created", Vec3::ZERO),
            level_up: load("stonehearth:effects:level_up", Vec3::ZERO),
            titan: ["spawn", "emote_laugh", "on_hit", "on_hit_large", "on_hit_blast", "death", "cast"]
                .into_iter().map(|name| (name, load(
                    &format!("stonehearth/data/rigs/entities/titan/corrupt_squid/effects/{name}.json"), Vec3::ZERO
                ))).collect(),
            slayer: ["charging", "charged", "fire"].map(|name| load(
                &format!("stonehearth/data/rigs/entities/gizmos/titan_slayer/effects/{name}.json"), Vec3::ZERO
            )),
            rainbow: load("stonehearth:effects:rainbow_effect", Vec3::ZERO),
            dispatch: load("stonehearth:effects:poof_effect:small", Vec3::ZERO),
            dragon_departure: load("stonehearth:effects:poof_effect:grey", Vec3::ZERO),
            crypt_guards: load("stonehearth:effects:poof_effect", Vec3::ZERO),
            crypt_idle: load("stonehearth/data/rigs/entities/monster/undead/camp_pieces/crypt/effects/idle.json", Vec3::ZERO),
            crypt_candle: load("stonehearth:effects:tall_candle_effect", Vec3::new(0.0, 5.0, 0.0)),
            undead_dissolve: load("stonehearth:effects:fire_effect", Vec3::ZERO),
            undead_infection: load(&assets.vanilla.constants.melee.infection_effect, Vec3::ZERO),
            story_pet_arrived: load("stonehearth/data/effects/spawn_entity/spawn_entity.json", Vec3::ZERO),
            jacko_flash: load("stonehearth:effects:lightning_blast", Vec3::ZERO),
            night: assets.vanilla.kingdoms.iter().enumerate().filter_map(|(i,k)|
                Some((i as u8, load(k.night_effect.as_ref()?, Vec3::ZERO)))).collect(),
            cat_aura: ["pets/jacko", "pets/koda", "monster/forest/jacko"].map(|rig| load(
                &format!("stonehearth/data/rigs/entities/{rig}/effects/idle_breathe.json"), Vec3::ZERO)),
            destroyed: load("stonehearth:effects:object_destroyed", Vec3::ZERO),
            departure: load("stonehearth:effects:fursplosion_effect", Vec3::ZERO),
            goblin_work: load("stonehearth/data/rigs/entities/monster/goblins/goblin/effects/work.json", Vec3::ZERO),
            shelf_sale: load("stonehearth:effects:poof_sell_effect:small", Vec3::ZERO),
            terrain_patch: load("stonehearth:effects:terrain_patch_spawn", Vec3::ZERO),
            animal_renewed: load("stonehearth:effects:fursplosion_effect", Vec3::ZERO),
            trap_arm: load("stonehearth:effects:trap_arm", Vec3::ZERO),
            trap_trigger: load("stonehearth:effects:trap_trigger", Vec3::ZERO),
            snared: load("stonehearth:effects:abilities:snare_trap", Vec3::ZERO),
            trap_harvest: load("stonehearth:effects:gib_effect", Vec3::ZERO),
            snare: load(&assets.vanilla.tentacles.snare_effect, Vec3::ZERO),
            tentacle_close: load(&assets.vanilla.tentacles.close.effect, Vec3::ZERO),
            tentacle_hold: load(&assets.vanilla.tentacles.holding.effect, Vec3::ZERO),
            tentacle_vanish: load("stonehearth:effects:death", Vec3::ZERO),
            cast: load("stonehearth/data/rigs/entities/humans/effects/cast_geomancer.json", Vec3::ZERO).cast_bones(),
            hoe: crate::model_cache::CitizenRigKind::HOE_EFFECTS.map(|uri| load(uri, Vec3::ZERO)),
            chop: load("stonehearth/data/rigs/entities/humans/effects/chop.json", Vec3::ZERO),
            mine: load(sh_assets::vanilla::construction::MINE_EFFECT, Vec3::ZERO),
            tree_harvest: load("stonehearth:effects:terrain:tree_harvest", Vec3::ZERO),
            geomancer_work: load("stonehearth/data/rigs/entities/humans/effects/work_geomancer.json", Vec3::ZERO).cast_bones(),
            hammer: [sh_assets::vanilla::construction::WORK_EFFECT, "stonehearth/data/rigs/entities/humans/effects/smith.json"]
                .map(|path| load(path, Vec3::ZERO)),
            beard: load("stonehearth:effects:beard_epic", Vec3::ZERO),
            furious: load("stonehearth:effects:buff:hothead", Vec3::ZERO),
            teleport: load("stonehearth:effects:teleport", Vec3::ZERO),
            teleport_blast: load("stonehearth:effects:teleport_blast", Vec3::ZERO),
            teleport_end: load("stonehearth:effects:teleport_end", Vec3::ZERO),
            emotes: ["confetti", "watch_upward_effects"].map(|name| {
                load(&format!("stonehearth/data/rigs/entities/humans/effects/emote_{name}.json"), Vec3::ZERO)
            }),
            //人类和兔人的交谈粒子共用头部挂点及相同的发射参数。
            expressions: sh_sim::AnimState::CONVERSATION_ANIMS.iter().filter_map(|&(state, file, _)| {
                let tracks = load(&format!("stonehearth/data/rigs/entities/humans/effects/{file}"), Vec3::ZERO);
                (!tracks.emitters.is_empty()).then_some((state, tracks))
            }).collect(),
            summon: ["gong", "slayer"].map(|name| load(&format!("stonehearth:effects:titan_summoning:{name}"), Vec3::ZERO)),
            relic: [&assets.vanilla.orc_war.recruitment.cleanse, &assets.vanilla.orc_war.recruitment.monument]
                .map(|change| load(&change.effect, Vec3::ZERO)),
            lightning: [load("stonehearth:effects:lightning_effect", Vec3::ZERO),
                        load("stonehearth:effects:lightning_effect2", Vec3::ZERO)],
            corrupted: [load("stonehearth:effects:lightning_effect:corrupted", Vec3::ZERO),
                        load("stonehearth:effects:lightning_effect2:corrupted", Vec3::ZERO)],
            corrupt_ground: load("stonehearth:effects:lightning_impact_ground:corrupted", Vec3::ZERO),
            storm_head: load("stonehearth:effects:titanstorm:head", Vec3::ZERO),
            weather: ["rain", "tstorm", "snow", "blizzard"]
                .map(|name| load(&format!("stonehearth:effects:{name}_effect"), Vec3::ZERO)),
            wind: ["breeze_swirl", "breeze"]
                .map(|name| load(&format!("stonehearth:effects:wind:{name}"), Vec3::ZERO)),
            sandstorm: load("stonehearth:effects:sandstorm:head", Vec3::ZERO),
            portal: [load("stonehearth:effects:corrupt_camp_beacon", Vec3::ZERO),
                     load("stonehearth:effects:corruption:firepit", Vec3::ZERO)],
            flies: load("stonehearth:effects:rotten_food", Vec3::ZERO),
            fireworks: load("stonehearth:effects:fireworks", Vec3::ZERO),
            titan_explosion: load("stonehearth:effects:titan:corrupt_squid:explosion", Vec3::ZERO),
            hearth_blessing: load("stonehearth:effects:heal_aura_effect:aoe_effect", Vec3::ZERO),
            wards,
            upgrades: assets.vanilla.celebrations.effects.iter().map(|e| load(&e.uri, Vec3::ZERO)).collect(),
            market: assets.resources.encounters.market.iter().flat_map(|m| &m.effects)
                .map(|uri| load(uri, Vec3::ZERO)).collect(),
            alterations: assets.resources.encounters.alterations.effects.iter().map(|uri| load(uri, Vec3::ZERO)).collect(),
        }
    }
}
