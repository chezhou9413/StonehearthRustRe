use glam::{Vec2, Vec3};
use super::{Mount, MountPose, open, can_perch};
use crate::GameWorld;
use std::f32::consts::TAU;

//漫步按现实秒推进，固定距离上限保证不会越过薄墙。
#[derive(Default)]
pub struct Flight {
    pub speed: f32,
    pub aim: Vec2,
    pub lift: f32,
    pub tired: f32,
    pub danger: f32,
    pub landing: bool,
    launch: f32,
    stroke: f32,
    plunge: f32,
}

//最短的航向转角。
pub fn angle(delta: f32) -> f32 {
    delta.sin().atan2(delta.cos())
}

//低速下按当前位置垂直降落，不能落在海面或仅能容纳一个人的柱顶。
fn landing(world: &GameWorld, p: Vec3) -> Option<Vec3> {
    let t = &world.terrain;
    let cell = p.floor().as_ivec3();
    for y in (cell.y-10..=cell.y).rev() {
        if t.is_solid_support(cell.x,y-1,cell.z) {
            let feet = p.with_y(y as f32);
            return can_perch(t,feet).then_some(feet);
        }
    }
    None
}

impl Flight {
    //重新接管盘旋中的伙伴时保留航向和滑翔速度。
    pub fn resume(m: MountPose, speed: f32) -> Self {
        Self { speed, aim: Vec2::new(m.yaw, m.pitch), ..Default::default() }
    }

    //靠近迎风坡时有持续抬升，接近岩顶后逐渐减弱。
    fn updraft(world: &GameWorld, pos: Vec3) -> f32 {
        let Some(a) = &world.resources.biomes[world.biome.slot as usize].archipelago else { return 0.0 };
        let r = a.lift_radius as f32;
        let here = Vec2::new(pos.x, pos.z);
        let distance = world.terrain.updrafts.iter().map(|p| p.as_vec2().distance_squared(here))
            .fold(r * r, f32::min);
        (1.0 - distance / (r * r))
            * ((a.sea as f32 + 185.0 - pos.y) / 36.0).clamp(0.0,1.0)
    }

    //每次下拍给出一次推力，长按按翼展周期续拍。
    pub fn advance(&mut self, m: &mut MountPose, world: &GameWorld, movement: Vec2,
                   jump: bool, use_key: bool, dt: f32) -> bool {
        let spec = world.mount_spec().unwrap();
        self.danger = (self.danger - dt).max(0.0);
        if !m.airborne && jump {
            m.airborne = true;
            self.launch = 1.1;
            self.aim.y = -0.12;
            self.speed = spec.cruise * 0.68;
        }
        if !m.airborne {
            m.spread = (m.spread - dt*1.65).max(0.0);
            m.flap = 0.0;
            m.brake = (m.brake - dt*2.0).max(0.0);
            self.tired = (self.tired - dt*0.6).max(0.0);
            return false;
        }
        if use_key {
            self.landing = self.speed < 12.0 && landing(world,m.pos).is_some();
            if !self.landing { self.danger = 1.5; }
        }
        if jump { self.landing = false; }
        let beat = self.stroke <= 0.0 && jump;
        if beat {
            self.stroke = spec.flap_seconds;
            self.tired = (self.tired + 0.22).min(1.0);
        }
        let steps = (dt * spec.dive / 0.35).ceil().max(1.0) as usize;
        for _ in 0..steps {
            if !m.airborne { break; }
            self.step(m, world, spec, movement, dt / steps as f32);
        }
        beat
    }

    //速度决定转弯半径。头部先看向目标，身体倾侧后逐渐追上。
    fn step(&mut self, m: &mut MountPose, world: &GameWorld, spec: &Mount, movement: Vec2, dt: f32) {
        let t = &world.terrain;
        let ease = 1.0 - (-7.5 * dt).exp();
        m.spread = (m.spread + dt*2.0).min(1.0);
        self.launch = (self.launch-dt).max(0.0);
        self.stroke = (self.stroke-dt).max(0.0);
        m.phase = TAU * (1.0 - self.stroke / spec.flap_seconds);
        m.flap = (m.phase*0.5).sin().max(0.0).sqrt() * m.spread;
        self.tired = (self.tired - dt * if self.stroke > 0.0 { 0.04 } else { 0.31 }).max(0.0);
        self.lift = Self::updraft(world,m.pos);
        let brake = if self.landing { 1.0 } else { (-movement.y).max(0.0) };
        m.brake += (brake-m.brake)*ease;
        m.tuck += (movement.y.max(0.0)*(1.0-m.flap) - m.tuck)*ease;
        let turn_rate = (spec.cruise / self.speed.max(10.0)).clamp(0.65,1.65);
        self.aim.x -= movement.x * turn_rate * dt;
        let delta = angle(self.aim.x-m.yaw);
        let lean = (delta*1.65 - movement.x*0.42).clamp(-0.94,0.94);
        m.bank += (lean-m.bank)*ease;
        m.yaw += (delta*3.6).clamp(-turn_rate,turn_rate)*dt;
        let target_pitch = self.aim.y.clamp(-0.85,1.02);
        m.pitch += (target_pitch - m.pitch)*ease;
        let forward = Vec3::new(-m.yaw.sin(),0.0,-m.yaw.cos());
        let power = (1.0 - self.tired*0.68) * (-(m.phase-2.9).powi(2)).exp();
        //收翼时减小阻力，俯冲把高度换成速度，展开制动翼后仍能及时减到着陆速度。
        let accel = (spec.cruise-self.speed)*0.52 + m.pitch.sin()*22.0 + power*24.0
            + m.tuck*(6.0 + 6.0*m.pitch.sin().max(0.0)) - m.brake*31.0 - m.bank.abs()*1.6;
        self.speed = (self.speed+accel*dt).clamp(5.0, spec.dive);
        let mut climb = -m.pitch.sin()*self.speed - 0.85 + self.lift*17.0 + power*8.0
            + self.launch*10.0 - m.brake*3.7;
        if self.speed < 9.0 && brake < 0.3 {
            climb -= 3.0;
            self.aim.y = self.aim.y.max(0.12);
        }
        if self.landing {
            if let Some(dest) = landing(world,m.pos) {
                m.bank *= 1.0-ease;
                m.pitch *= 1.0-ease;
                m.pos.y = (m.pos.y-dt*5.5).max(dest.y);
                if m.pos.y == dest.y {
                    m.airborne = false;
                    m.pitch = 0.0;
                    m.bank = 0.0;
                    self.speed = 0.0;
                    self.landing = false;
                }
                return;
            }
            self.landing = false;
        }
        //收翼俯冲时略延迟拉平，脚下是水或地面时仍有抬头余量。
        self.plunge += (climb-self.plunge)*(1.0-(-9.0*dt).exp());
        let dy = Vec3::Y * self.plunge * dt;
        let next = m.pos + dy;
        if open(t,next) {
            m.pos = next;
        } else {
            self.plunge = 0.0;
            self.aim.y = if dy.y < 0.0 { -0.04 } else { 0.12 };
        }
        let travel = forward * self.speed * m.pitch.cos() * dt;
        let nose = m.pos + travel + forward*4.7 + Vec3::Y*(1.7-m.pitch.sin()*4.0);
        let nose_cell = nose.floor().as_ivec3();
        if open(t,m.pos+travel) && !t.is_blocked(nose_cell.x,nose_cell.y,nose_cell.z) {
            m.pos += travel;
        } else {
            self.speed = 5.0;
            self.danger = 0.7;
            self.aim.y = -0.46;
            //贴墙时只沿畅通的分量滑动，正对岩壁可原地转向或拍翼爬升。
            for d in [travel.with_x(0.0),travel.with_z(0.0)] {
                if d.length_squared() < travel.length_squared()*0.95 && open(t,m.pos+d) { m.pos += d; }
            }
        }
    }
}
