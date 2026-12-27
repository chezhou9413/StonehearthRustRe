use sh_assets::i18n::ExpectText as _;
use std::collections::{HashMap, HashSet, hash_map::Entry};

use crate::motion::RenderMotion;
use super::{ActiveEmitter, ParticleSystem, PropKind, Vec3};

//同一件家具的灯焰和水流分别挂接，关灯只移除灯焰。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Slot {
    Rotten(u32),
    Portal(u32),
    CryptCore(u32),
    CryptCandle(u32, usize),
    Slayer(u32),
    Rainbow,
    Firepit(u32),
    Workshop(u32),
    Fountain(u32),
    FixtureState(u32, u16),
    Barrier(u32),
    Lamp(u32),
}

//工匠、订单和已完成批数共同区分工位上连续开工的两批。
#[derive(Clone, Copy, PartialEq, Eq)]
enum SlotState {
    None,
    Slayer(usize),
    Workshop(Option<(u32, u32, u32)>),
    Lamp(bool),
}

//即使限时发射器已经结束，也保留物件的状态，避免每帧重播。
struct SlotEntry {
    pos: Vec3,
    yaw: f32,
    uri: String,
    state: SlotState,
    seen: bool,
}

//暂存本帧要替换的发射器，保留其余发射器的播放时间和未满一颗的发射量。
#[derive(Default)]
pub(super) struct Scenery {
    entries: HashMap<Slot, SlotEntry>,
    stale: HashSet<Slot>,
    pending: Vec<ActiveEmitter>,
}

impl Scenery {
    //切换地图时清空旧物件记录。
    pub(super) fn clear(&mut self) {
        self.entries.clear();
        self.stale.clear();
        self.pending.clear();
    }

    //只为刚出现、移动或切换状态的物件挂接轨道。
    fn sync(
        &mut self,
        slot: Slot,
        pos: Vec3,
        yaw: f32,
        uri: &str,
        state: SlotState,
        attach: impl FnOnce(&mut Vec<ActiveEmitter>),
    ) {
        match self.entries.entry(slot) {
            Entry::Occupied(mut occ) => {
                let entry = occ.get_mut();
                entry.seen = true;
                if entry.pos == pos
                    && entry.yaw == yaw
                    && entry.uri == uri
                    && entry.state == state
                {
                    return;
                }
                entry.pos = pos;
                entry.yaw = yaw;
                if entry.uri != uri { uri.clone_into(&mut entry.uri); }
                entry.state = state;
                self.stale.insert(slot);
            }
            Entry::Vacant(vac) => {
                vac.insert(SlotEntry {
                    pos,
                    yaw,
                    uri: uri.to_owned(),
                    state,
                    seen: true,
                });
            }
        }
        let start = self.pending.len();
        attach(&mut self.pending);
        for emitter in &mut self.pending[start..] {
            emitter.scene = Some(slot);
        }
    }

    //清理本帧消失或变更的旧发射器并合入新增发射器。
    fn finish(&mut self, active: &mut Vec<ActiveEmitter>) {
        let stale = &mut self.stale;
        self.entries.retain(|&slot, entry| {
            if entry.seen {
                entry.seen = false;
                true
            } else {
                stale.insert(slot);
                false
            }
        });
        if !self.stale.is_empty() {
            active.retain(|e| e.scene.is_none_or(|slot| !self.stale.contains(&slot)));
            self.stale.clear();
        }
        if !self.pending.is_empty() {
            active.append(&mut self.pending);
        }
    }
}

impl ParticleSystem {
    //按对象状态增量同步场景常驻粒子发射器。
    pub(super) fn sync_scenery(
        &mut self,
        motion: &RenderMotion,
        world: &sh_sim::GameWorld,
        rainbow: Option<Vec3>,
        is_dark: bool,
        dt: f32,
    ) {
        let scenery = &mut self.scenery;
        let effects = &self.effects;
        let effect_lights = &mut self.effect_lights;
        let fire_defs = &self.fire_def_indices;
        let idx_forge_coals = self.idx_forge_coals;
        let idx_torch_fire = self.idx_torch_fire;

        for item in world.rotten_items() {
            let pos = item.pos;
            scenery.sync(Slot::Rotten(item.id), pos, 0.0, "", SlotState::None, |out| {
                effects.flies.attach(out, pos, 0.0, true);
            });
        }

        let portals = world.known_enemy_camps()
            .filter(|c| c.kind == sh_sim::CampKind::TitanRift && c.alive_props() > 0);
        for camp in portals {
            let pos: Vec3 = camp.center.into();
            scenery.sync(Slot::Portal(camp.id), pos, 0.0, "", SlotState::None, |out| {
                for track in &effects.portal {
                    track.attach(out, pos, 0.0, true);
                }
            });
        }

        //亡灵墓穴的主墓室持续喷出绿雾，两座烛台独立同步火苗与烛光。
        for camp in world.known_enemy_camps().filter(|c| c.kind == sh_sim::CampKind::UndeadCrypt) {
            let rules = &world.resources.vanilla.as_ref().expect_text("client.vfx.tomb_needs_original_data").crypt;
            for (pi, prop) in camp.props.iter().enumerate() {
                if prop.hp <= 0.0 {
                    continue;
                }
                if pi == rules.core {
                    let pos = camp.prop_world_pos(&world.terrain, pi);
                    scenery.sync(Slot::CryptCore(camp.id), pos, prop.yaw, "", SlotState::None, |out| {
                        effects.crypt_idle.attach(out, pos, prop.yaw, true);
                    });
                    effects.crypt_idle.push_lights(effect_lights, pos, prop.yaw);
                } else if rules.parts[pi].candle {
                    let pos = camp.prop_world_pos(&world.terrain, pi);
                    scenery.sync(Slot::CryptCandle(camp.id, pi), pos, prop.yaw, "", SlotState::None, |out| {
                        effects.crypt_candle.attach(out, pos, prop.yaw, true);
                    });
                    effects.crypt_candle.push_lights(effect_lights, pos, prop.yaw);
                }
            }
        }

        if let Some(pos) = rainbow {
            scenery.sync(Slot::Rainbow, pos, 0.0, "", SlotState::None, |out| {
                effects.rainbow.attach(out, pos, 0.0, true);
            });
        }

        for prop in &world.props {
            if prop.kind == PropKind::Firepit && prop.fire.is_lit() {
                let uri = prop
                    .hearth_uri
                    .as_deref()
                    .unwrap_or("stonehearth:decoration:firepit");
                if let Some(hearth) = effects.lamps.get(uri).or_else(|| effects.fountains.get(uri)) {
                    scenery.sync(
                        Slot::Firepit(prop.id),
                        prop.pos,
                        prop.yaw,
                        uri,
                        SlotState::None,
                        |out| {
                            hearth.attach(out, prop.pos, prop.yaw, true);
                        },
                    );
                }
            }
        }

        for f in world.furniture.iter().filter(|f| f.built) {
            let actions = &world.resources.encounters.alterations;
            if f.charge == 0 && let Some(index) = f.device_action
                && matches!(actions.options[index as usize].device, Some(sh_assets::encounters::devices::Device::Barrier { .. }))
                && let Some(effect) = actions.options[index as usize].effect_index {
                let tracks = &effects.alterations[effect as usize];
                scenery.sync(Slot::Barrier(f.id), f.pos, f.yaw, &f.uri, SlotState::None, |out| {
                    tracks.attach(out, f.pos, f.yaw, true);
                });
                tracks.push_lights(effect_lights, f.pos, f.yaw);
            }
            if let Some(id) = f.visual_state && let Some(tracks) = &effects.fixture_states[id as usize] {
                let pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
                scenery.sync(Slot::FixtureState(f.id, id), pos, f.yaw, &f.uri, SlotState::None, |out| {
                    tracks.attach(out, pos, f.yaw, true);
                });
                tracks.push_lights(effect_lights, pos, f.yaw);
            }
            if world.campaigns.titan.owner == Some(f.owner) && f.uri == sh_sim::campaigns_titan::SLAYER {
                let device = &world.town(f.owner).story.titan;
                let stage = if device.firing > 0.0 { 2 } else if device.ready() { 1 } else { 0 };
                scenery.sync(Slot::Slayer(f.id), f.pos, 0.0, "", SlotState::Slayer(stage), |out| {
                    effects.slayer[stage].attach(out, f.pos, 0.0, stage != 2);
                });
            }
            //断火时停止续挂待机余烬和工作火焰，已发出的粒子自然熄灭。
            if !f.has_fuel(&world.resources) { continue; }
            if let Some(pair) = effects.workshops.get(&f.uri) {
                let work = motion.bench(f.id);
                let pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
                scenery.sync(
                    Slot::Workshop(f.id),
                    pos,
                    f.yaw,
                    &f.uri,
                    SlotState::Workshop(work.map(|b| b.batch)),
                    |out| {
                        //本帧稍后统一推进一次，挂接起点须退回上一显示时刻。
                        if let Some(b) = work {
                            pair[1].attach_workbench(out, pos, f.yaw, b.age - dt, &self.defs);
                        } else {
                            pair[0].attach(out, pos, f.yaw, true);
                        }
                    },
                );
                continue;
            }
            if let Some(water) = effects.fountains.get(&f.uri) {
                scenery.sync(
                    Slot::Fountain(f.id),
                    f.pos,
                    f.yaw,
                    &f.uri,
                    SlotState::None,
                    |out| {
                        water.attach(out, f.pos, f.yaw, true);
                    },
                );
                if f.fire.is_pit() {
                    continue;
                }
            }
            if !f.is_lamp_lit(is_dark, &world.terrain) {
                continue;
            }
            let pos = world.resources.fixture_position(&f.uri, f.pos, f.yaw);
            let fire_source = f.is_fire_source();
            scenery.sync(
                Slot::Lamp(f.id),
                pos,
                f.yaw,
                &f.uri,
                SlotState::Lamp(fire_source),
                |out| {
                    if let Some(lamp) = effects.lamps.get(&f.uri)
                        && lamp.attach(out, pos, f.yaw, true) {
                        return;
                    }
                    if fire_source {
                        for &(def, height) in fire_defs {
                            out.push(ActiveEmitter::new(
                                def,
                                pos + Vec3::Y * (height + 0.35),
                                0.52,
                            ));
                        }
                    } else if f.uri.contains("forge")
                        || f.uri.contains("kiln")
                        || f.uri.contains("oven")
                    {
                        out.push(ActiveEmitter::new(
                            idx_forge_coals,
                            pos + Vec3::Y * 0.85,
                            0.45,
                        ));
                    } else if f.uri.contains("torch") {
                        out.push(ActiveEmitter::new(idx_torch_fire, pos + Vec3::Y * 1.35, 0.42));
                    }
                },
            );
        }

        scenery.finish(&mut self.active_emitters);
    }
}
