use super::RenderMotion;
use glam::Vec3;
use sh_sim::{ConnectedPlayer, GameWorld, VoxelWorld};
use sh_sim::walk::mount::{MountPose, Perch, flight::angle, open};
use std::f32::consts::TAU;

//房主同步离鞍点，各端按实际时间在附近飞行，不需要逐帧同步城镇资料。
pub(super) struct Patrol {
    anchor: Perch,
    pose: MountPose,
    age: f32,
    turn: f32,
}

impl Patrol {
    //从离鞍的方向出发，先展翼抬升再进入盘旋。
    fn new(anchor: Perch, terrain: &VoxelWorld) -> Self {
        let ground = terrain.is_solid_support(anchor.pos.x as i32, anchor.pos.y as i32 - 1, anchor.pos.z as i32);
        let pose = MountPose { airborne: true, spread: if ground { 0.0 } else { 1.0 }, ..anchor.into() };
        Self { anchor, pose, age: 0.0, turn: 0.0 }
    }

    //切线决定盘旋方向，径向修正让绕障后的伙伴重新回到离鞍点附近。
    fn advance(&mut self, terrain: &VoxelWorld, speed: f32, beat: f32, dt: f32) {
        let m = &mut self.pose;
        self.age += dt;
        let offset = (m.pos - self.anchor.pos).with_y(0.0);
        let radius = 18.0 + (self.age * 0.38).sin() * 3.0;
        let reach = offset.length();
        let normal = offset.normalize_or_zero();
        let desired = Vec3::Y.cross(normal) + normal * ((radius - reach) / 6.0).clamp(-2.5, 2.5);
        let mut delta = if reach < 1.0 { 0.0 } else { angle((-desired.x).atan2(-desired.z) - m.yaw) };
        let forward = Vec3::new(-m.yaw.sin(), 0.0, -m.yaw.cos());
        let obstacle = !open(terrain, m.pos + forward * 6.0 + Vec3::Y);
        self.turn = (self.turn - dt).max(0.0);
        if obstacle { self.turn = 0.55; }
        if self.turn > 0.0 { delta = 1.4; }
        let ease = 1.0 - (-5.0 * dt).exp();
        m.yaw += (delta * 3.0).clamp(-1.6, 1.6) * dt;
        m.bank += ((delta * 1.4).clamp(-0.68, 0.68) - m.bank) * ease;
        let target = (self.anchor.pos.y + 16.0 + 3.4 * (self.age * 0.71).sin()).min(terrain.size_y() as f32 - 8.0);
        let climb = if obstacle { 9.0 } else { ((target - m.pos.y) * 1.5).clamp(-5.0, 8.0) };
        let next = m.pos + Vec3::Y * (climb * dt);
        let rising = open(terrain, next);
        if rising { m.pos = next; }
        let pitch = if rising { -climb * 0.048 } else { 0.0 };
        m.pitch += (pitch - m.pitch) * ease;
        let velocity = Vec3::new(-m.yaw.sin(), 0.0, -m.yaw.cos()) * speed * m.spread;
        let steps = (speed * dt / 0.45).ceil().max(1.0) as usize;
        for _ in 0..steps {
            let next = m.pos + velocity * (dt / steps as f32);
            if !open(terrain, next) {
                self.turn = 0.8;
                break;
            }
            m.pos = next;
        }
        //爬升连续拍翼，巡航时每隔几拍滑翔一段。
        m.spread = (m.spread + dt * 1.9).min(1.0);
        m.phase = (self.age / beat).fract() * TAU;
        let flapping = climb > 3.0 || (self.age / beat) as u32 % 5 < 2;
        m.flap = if flapping { (m.phase * 0.5).sin() * m.spread } else { 0.0 };
    }
}

impl RenderMotion {
    //召回或再次骑乘后立即交回实时姿态。
    pub(crate) fn update_patrols(&mut self, world: &GameWorld, dt: f32) {
        let Some(spec) = world.mount_spec() else { return };
        self.patrols.resize_with(world.towns.len(), || None);
        for player in &world.players {
            let id = player.player_id as usize;
            let slot = &mut self.patrols[id];
            let Some(anchor) = player.perch.filter(|p| p.circling && world.walkers.get(&player.player_id).and_then(|w| w.mount).is_none())
                else { *slot = None; continue; };
            if slot.as_ref().is_none_or(|p| p.anchor != anchor) {
                *slot = Some(Patrol::new(anchor, &world.terrain));
            }
            slot.as_mut().unwrap().advance(&world.terrain, spec.cruise * 0.56, spec.flap_seconds, dt.min(0.1));
        }
    }

    //渲染、选取和重新上鞍都用同一个飞行位置。
    pub(crate) fn companion(&self, world: &GameWorld, player: &ConnectedPlayer) -> Option<MountPose> {
        let id = player.player_id as usize;
        if let Some(m) = world.walkers.get(&player.player_id).and_then(|w| w.mount) { return Some(m); }
        let anchor = player.perch?;
        if anchor.circling {
            self.patrols.get(id)?.as_ref().filter(|p| p.anchor == anchor).map(|p| p.pose)
        } else {
            (!world.walkers.contains_key(&player.player_id)).then(|| anchor.into())
        }
    }
}
