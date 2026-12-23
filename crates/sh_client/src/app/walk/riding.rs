use super::{Walk, Action, Target, Space, OrbitCamera, set_eye};
use glam::{Vec2, Vec3};
use sh_sim::{GameWorld, walk::mount::{MountPose, can_perch, flight::Flight}};
use winit::keyboard::KeyCode;
use crate::audio::{AudioEngine, SfxKind};

//视线和航向分开保存，松开自由观察后视线追赶当前航向。
#[derive(Default)]
pub(super) struct Riding {
    pub pose: Option<MountPose>,
    pub flight: Flight,
    pub held: Option<KeyCode>,
    pub call_drake: bool,
    pub mouse_fire: bool,
    pub pad_fire: bool,
    shot_press: f32,
    pub looking: bool,
    pub third_person: bool,
    pub rush: f32,
    pub blocked: f32,
    pat: f32,
    pub settle: f32,
}

impl Riding {
    //切换攻击后清掉上一种攻击的短按，保留环顾和转向输入。
    pub(super) fn toggle_attack(&mut self) {
        if let Some(m) = self.pose.as_mut().filter(|m| m.ridden && m.fire_drake) {
            m.fireball ^= true;
            m.breath_pitch = None;
            self.shot_press = 0.0;
        }
    }

    //短按火球跨过一次输入上报间隔，长按的连发间隔仍由房主控制。
    pub(super) fn press_fire(&mut self) {
        if self.pose.is_some_and(|m| m.ridden && m.fire_drake && m.fireball) {
            self.shot_press = 0.14;
        }
    }

    //漫步时只带回地面伙伴，选中盘旋中的伙伴可在空中接管。
    pub fn new(world: &GameWorld, motion: &crate::motion::RenderMotion, visiting: bool) -> Self {
        let pose = world.players.iter().find(|p| p.player_id == world.viewer)
            .and_then(|p| motion.companion(world, p))
            .filter(|m| if m.airborne { visiting } else { can_perch(&world.terrain, m.pos) });
        Self { pose, ..Self::default() }
    }

    //上鞍后由飞行控制器接管视角。
    pub fn mounted(&self) -> bool {
        self.pose.is_some_and(|m| m.ridden)
    }

    //两种视角共用上鞍动作，第一次上鞍时伙伴会回应骑手。
    pub fn board(&mut self, camera: &mut OrbitCamera, cruise: f32) {
        let m = self.pose.as_mut().unwrap();
        if !m.bonded { self.pat = 1.45; }
        m.bonded = true;
        m.ridden = true;
        m.ride_time = 0.0;
        self.flight = Flight::resume(*m, if m.airborne { cruise * 0.56 } else { 0.0 });
        if !m.airborne { self.flight.aim.y = 0.13; }
        camera.yaw = m.yaw;
        camera.pitch = self.flight.aim.y;
        self.settle = if m.airborne { 1.0 } else { 0.0 };
    }

    //鼠标改变目标航向，飞行中的实际转弯仍受速度限制。
    pub fn steer(&mut self, delta: Vec2) -> bool {
        if !self.mounted() || self.looking { return false; }
        self.flight.aim.x -= delta.x;
        self.flight.aim.y = (self.flight.aim.y + delta.y).clamp(-0.85,1.02);
        true
    }

    //从玩家周围的平地中选一处能看见的栖点，头朝海门方向。
    fn call(&mut self, world: &GameWorld, space: &Space, feet: Vec3, camera: &mut OrbitCamera) -> bool {
        let gate = world.terrain.sea_gates.iter().map(|p| p.as_vec2())
            .min_by_key(|p| p.distance_squared(Vec2::new(feet.x, feet.z)) as i32);
        let eye = camera.eye_position();
        let mut spot = None;
        //优先将鞍侧留给骑手，狭窄处保留第一个可用的落点。
        'search: for r in [5.5, 7.0, 4.0] {
            for k in [0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6] {
                let yaw = camera.yaw + k as f32 * std::f32::consts::FRAC_PI_6;
                let p = feet - Vec3::new(yaw.sin(), 0.0, yaw.cos()) * r;
                let pos = p.floor() + Vec3::new(0.5, 0.0, 0.5);
                let to = pos + Vec3::Y * 2.0 - eye;
                if !can_perch(&world.terrain, pos)
                    || sh_sim::VoxelWorld::trace_cells(eye, to, to.length(), |p| space.blocked(p)).is_some() { continue; }
                let yaw = gate.map_or(camera.yaw, |g| (pos.x - g.x).atan2(pos.z - g.y));
                if (pos - feet).dot(Vec3::new(yaw.cos(), 0.0, -yaw.sin())).abs() >= 3.8 {
                    spot = Some((pos, yaw));
                    break 'search;
                }
                spot.get_or_insert((pos, yaw));
            }
        }
        let Some((pos, yaw)) = spot else { self.blocked = 2.0; return false; };
        let fire_drake = self.call_drake && world.mount_spec().is_some_and(|s| s.fire_drake.is_some());
        let bonded = self.pose.is_some_and(|m| m.fire_drake == fire_drake && m.bonded);
        self.pose = Some(MountPose { pos, yaw, bonded, fire_drake, ..Default::default() });
        let delta = eye - (pos + Vec3::Y * 2.0);
        camera.yaw = delta.x.atan2(delta.z);
        camera.pitch = (delta.y / delta.length()).asin();
        self.blocked = 0.0;
        true
    }
}

impl Walk {
    //未骑乘时保留居民和门梯交互，朝空地询问才会呼唤伙伴。
    pub(super) fn ride(&mut self, world: &GameWorld, camera: &mut OrbitCamera, space: &Space,
                       audio: &mut AudioEngine, movement: Vec2, jump: bool, dt: f32) -> bool {
        let Some(spec) = world.mount_spec() else { return false; };
        let near = matches!(self.target, Some(Target::Mount { close: true }));
        let r = &mut self.riding;
        r.blocked = (r.blocked-dt).max(0.0);
        if !r.mounted() && matches!(self.target, None | Some(Target::Mount { .. })) && self.action == Some(Action::Ask) {
            self.action = None;
            if r.call(world, space, self.walker.feet, camera) { audio.play_mount(world.mount_slot(),1,0.8); }
            else { audio.play_ui(SfxKind::UiCancel); }
            return false;
        }
        let Some(m) = &mut r.pose else { return false };
        if !m.airborne && !can_perch(&world.terrain,m.pos) {
            if m.ridden { m.airborne = true; } else { r.pose = None; r.blocked = 2.0; return false; }
        }
        if (near || m.ridden) && self.action == Some(Action::Pat) {
            self.action = None;
            r.pat = 1.45;
            m.bonded = true;
            audio.play_mount(world.mount_slot(),1,0.58);
        }
        r.pat = (r.pat-dt).max(0.0);
        m.pet = (r.pat * std::f32::consts::PI/1.45).sin().max(0.0);
        if !m.ridden {
            if !near || self.action != Some(Action::Use) { return false; }
            self.action = None;
            self.target = None;
            self.reaction = None;
            r.board(camera, spec.cruise);
            audio.play_ui(SfxKind::UiConfirm);
        }
        let m = r.pose.as_mut().unwrap();
        let use_key = self.action.take() == Some(Action::Use);
        if use_key && !m.airborne {
            let side = Vec3::new(m.yaw.cos(),0.0,-m.yaw.sin());
            for sign in [-1.0,1.0] {
                if let Some(walker) = space.spawn(m.pos+side*(sign*3.8),None)
                    && walker.feet.distance(m.pos) >= 2.5 && walker.feet.distance(m.pos) <= 5.5
                    && world.terrain.has_line_of_sight(m.pos + Vec3::Y*2.0,walker.eye()) {
                    self.walker = walker;
                    let offset = self.walker.feet - m.pos;
                    camera.yaw = offset.x.atan2(offset.z);
                    //停止提交骑乘姿态，房主从上帧位置开始盘旋。
                    *r = Riding::default();
                    camera.distance = 1.0;
                    camera.roll = 0.0;
                    camera.fov_y = 70_f32.to_radians();
                    camera.pitch = -0.32;
                    set_eye(camera,self.walker.eye());
                    return true;
                }
            }
            r.blocked = 1.5;
        }
        m.ride_time += dt;
        let flap = jump || r.held.is_some();
        let launching = !m.airborne && flap;
        if r.flight.advance(m,world,movement,flap,use_key,dt) {
            audio.play_mount(world.mount_slot(),0,0.8);
        }
        if launching { r.flight.aim.y = 0.0; }
        if !m.airborne {
            m.yaw = r.flight.aim.x;
            r.flight.aim.y = r.flight.aim.y.clamp(-0.5,0.7);
        }
        //环顾不改变龙头的方向，松开扳机或鼠标左键就收火。
        m.breath_pitch = (m.fire_drake && (r.mouse_fire || r.pad_fire || r.shot_press > 0.0))
            .then(|| m.aim_pitch(r.flight.aim.y));
        r.shot_press = (r.shot_press - dt).max(0.0);
        r.follow(camera, space, spec, self.walker.eye(), dt);
        if r.flight.speed > 0.0 { audio.play_mount(world.mount_slot(), 2, 0.14 + r.rush * 0.79); }
        true
    }
}
