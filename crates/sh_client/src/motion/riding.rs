use glam::{Mat4, Vec3};
use sh_assets::biomes::Mount;
use sh_net::protocol::SNAPSHOT_SECS;
use sh_sim::walk::mount::{MountPose, flight::angle};
use std::collections::VecDeque;
use std::f32::consts::{PI, TAU};

//本机和联机骑手共用鞍座偏移、侧倾和俯冲姿态。
pub(crate) fn rider_root(m: MountPose, spec: &Mount) -> Mat4 {
    let seat = Vec3::from_array(spec.seat) - Vec3::Y * 4.3;
    Mat4::from_rotation_translation(m.rotation(), m.center())
        * Mat4::from_translation(seat) * Mat4::from_rotation_x(-0.12 - m.tuck * 0.30)
        * Mat4::from_rotation_y(PI)
}

//漫步不随城镇暂停或变速。每名骑手按自己的时间轴播放，吸收房主转发的到包抖动。
pub(super) struct Ride {
    frames: VecDeque<MountPose>,
    clock: f32,
    age: f32,
    pub pose: MountPose,
}

impl Ride {
    //上鞍立即显示，预留半个快照间隔，随后在相邻两帧之间播放。
    pub fn new(m: MountPose) -> Self {
        Self { frames: VecDeque::from([m]), clock: m.ride_time - SNAPSHOT_SECS * 0.5, age: 0.0, pose: m }
    }

    //只接收新采样。离鞍重上、跨图或长时间断流后直接定位，避免穿过沿途地形。
    pub fn advance(&mut self, m: MountPose, dive: f32, dt: f32) {
        let last = self.frames.back().unwrap();
        let span = m.ride_time - last.ride_time;
        if span != 0.0 {
            //水平俯冲和垂直升降可以同时发生，不能套用步行的四格瞬移阈值。
            let reach = dive * span * 1.6 + 1.0;
            if !(0.0..=5.0 * SNAPSHOT_SECS).contains(&span) || last.pos.distance_squared(m.pos) > reach * reach {
                *self = Self::new(m);
                return;
            }
            self.frames.push_back(m);
            self.age = 0.0;
        } else {
            //断流时房主会收火，此时骑乘时间没有新采样。
            if last.breath_pitch.is_some() && m.breath_pitch.is_none() {
                self.frames.back_mut().unwrap().breath_pitch = None;
                self.pose.breath_pitch = None;
            }
            if self.frames.len() == 1 { return; }
            self.age += dt;
        }
        //用包龄抵消两次收包之间的自然消耗，匀速飞行时不会每隔一帧快照就加减速。
        let lag = m.ride_time - self.clock + self.age.min(SNAPSHOT_SECS);
        let rate = 1.0 + ((lag - 1.5 * SNAPSHOT_SECS) * 2.5).clamp(-0.25, 0.4);
        self.clock = (self.clock + dt * rate).min(m.ride_time);
        while self.frames.len() > 1 && (self.frames[1].ride_time <= self.clock || self.frames.len() > 6) {
            self.frames.pop_front();
        }
        let a = self.frames[0];
        let Some(&b) = self.frames.get(1) else {
            self.pose = a;
            return;
        };
        let t = ((self.clock - a.ride_time) / (b.ride_time - a.ride_time)).clamp(0.0, 1.0);
        let blend = |x: f32, y: f32| x + (y - x) * t;
        //朝向走最短弧，拍翼周期始终正向跨越零点。
        self.pose = MountPose {
            pos: a.pos.lerp(b.pos, t),
            yaw: a.yaw + angle(b.yaw - a.yaw) * t,
            pitch: blend(a.pitch, b.pitch),
            bank: blend(a.bank, b.bank),
            phase: a.phase + (b.phase - a.phase).rem_euclid(TAU) * t,
            spread: blend(a.spread, b.spread),
            flap: blend(a.flap, b.flap),
            tuck: blend(a.tuck, b.tuck),
            brake: blend(a.brake, b.brake),
            pet: blend(a.pet, b.pet),
            ride_time: self.clock,
            ..if t < 0.5 { a } else { b }
        };
    }
}
