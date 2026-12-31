use super::{Arc, AssetDatabase, AudioEngine, HashMap, Scope, SfxKind, Vec3, read_clip};
use sh_assets::orbital::{Kind, SOUNDS};
use sh_sim::GameWorld;

//在载入世界前缓存所有声部，齐射时不再读取文件。
pub(super) fn load(assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
    clips: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>) {
    clips.retain(|k, _| !matches!(k, SfxKind::Orbit(_)));
    if let Some(rules) = &assets.resources.orbit {
        for &cue in SOUNDS {
            if let Some(clip) = read_clip(assets, media, &rules.sounds[cue]) {
                clips.insert(SfxKind::Orbit(cue), vec![clip]);
            }
        }
    }
}

impl AudioEngine {
    //按两帧之间经过的模拟刻触发，联机合帧不丢落地声，读档不重放整轮弹幕。
    pub(crate) fn orbital(&mut self, world: &GameWorld, ear: Vec3) {
        let now = world.tick_count;
        let last = std::mem::replace(&mut self.orbit_tick, now);
        if last >= now || world.orbit.is_empty() { return; }
        let due = |t| t > last && t <= now && now - t < 24;
        let mut play = |name, p, volume, gap| {
            self.play_internal(SfxKind::Orbit(name), volume, gap, Some(p), Scope::World);
        };
        for c in &world.orbit.calls {
            if due(c.start + 1) {
                play("throw", c.origin, 0.56, 0.2);
                play(if c.owner % 2 == 0 { "call" } else { "call2" }, c.origin, 0.94, 1.2);
            }
            if due(c.bounce) && c.land == 0 { play("lock", c.pos, 0.33, 0.23); }
            if c.land == 0 { continue; }
            if due(c.land) { play("land", c.pos, 0.8, 0.18); }
            if due((c.land + 6).max(c.start + 30)) {
                let cue = match c.kind {
                    Kind::Laser => "laser_ack",
                    Kind::Gas => "gas_ack",
                    Kind::Smoke => "smoke_ack",
                    Kind::Ems | Kind::Confetti => "ems_ack",
                    Kind::Gatling | Kind::Light | Kind::Heavy | Kind::Walking | Kind::Napalm => "barrage_ack",
                    _ => "ack",
                };
                play(cue, c.pos, 0.88, 1.0);
            }
        }
        for s in &world.orbit.shots {
            let dist = s.pos.distance(ear);
            if dist > 360.0 { continue; }
            let sparse = s.number % 3 == 0;
            if s.kind == Kind::Gatling {
                if due(s.fire) && s.number % 27 == 0 { play("rumble", s.pos, 0.46, 0.8); }
                if due(s.hit) { play("gatling", s.pos, 0.42, 0.07); }
                continue;
            }
            if sparse && due(s.fire + 4) { play("gun", s.muzzle, 0.56, 0.42); }
            if sparse && s.hit - s.fire > 20 && due(s.hit - 20) { play("incoming", s.pos, 0.55, 0.75); }
            let arrival = s.hit + (dist / 17.0) as u64;
            if due(arrival) {
                let (name, volume) = match s.kind {
                    Kind::Confetti => ("ready", 0.7),
                    Kind::Laser => ("laser", 0.76),
                    Kind::Airburst => ("air", 0.82),
                    Kind::Napalm => ("napalm", 0.69),
                    Kind::Rail => ("rail", 0.95),
                    Kind::Light | Kind::Ems | Kind::Smoke | Kind::Gas => ("light", 0.67),
                    _ => ("blast", 0.94),
                };
                play(name, s.pos, volume, 0.18);
            }
            if sparse && due(arrival + 6) && matches!(s.kind, Kind::Heavy | Kind::Precision | Kind::Walking | Kind::Rail) {
                play("he", s.pos, 0.49, 0.65);
                play("debris", s.pos, 0.41, 0.7);
            }
            if now > arrival && now < s.end && sparse && matches!(s.kind, Kind::Laser | Kind::Napalm) {
                let (key, span) = if s.kind == Kind::Laser { ("laser", 78) } else { ("burn", 36) };
                let at = arrival + (now - arrival) / span * span;
                if at > arrival && due(at) { play(key, s.pos, 0.46, 0.55); }
            }
        }
    }
}
