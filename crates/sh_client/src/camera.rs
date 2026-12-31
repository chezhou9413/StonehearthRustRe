use glam::{Mat4, Vec2, Vec3};
use sh_sim::VoxelWorld;

pub use ironvoxel_render::camera::Frustum;

//泰坦进入和离开场景时，保留转场起点和最短旋转角。
struct TitanTransition {
    origin: Vec3,
    focus: Vec3,
    start_angles: Vec3,
    end_angles: Vec3,
    elapsed: f32,
}

//围绕目标旋转并随地形高度平滑移动的相机。
pub struct OrbitCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
    pub distance: f32,
    pub fov_y: f32,
    pub aspect: f32,
    pub near: f32,
    pub far: f32,
    pub pan_speed_mult: f32,
    pub rot_speed_mult: f32,
    pub zoom_speed_mult: f32,
    desired_target: Vec3,
    desired_yaw: f32,
    desired_pitch: f32,
    desired_distance: f32,
    flight_focus: Option<Vec3>,
    move_velocity: Vec3,
    yaw_velocity: f32,
    observed_world: bool,
    last_titan: Option<Vec3>,
    transition: Option<TitanTransition>,
}

impl OrbitCamera {
    pub fn new(camp_center: Vec3, aspect: f32) -> Self {
        let yaw = std::f32::consts::FRAC_PI_4;
        let pitch = 0.66;
        let distance = 58.0;
        Self {
            target: camp_center,
            yaw,
            pitch,
            roll: 0.0,
            distance,
            fov_y: 45.0_f32.to_radians(),
            aspect: aspect.max(0.1),
            near: 0.5,
            far: 1100.0,
            pan_speed_mult: 1.0,
            rot_speed_mult: 1.0,
            zoom_speed_mult: 1.0,
            desired_target: camp_center,
            desired_yaw: yaw,
            desired_pitch: pitch,
            desired_distance: distance,
            flight_focus: None,
            move_velocity: Vec3::ZERO,
            yaw_velocity: 0.0,
            observed_world: false,
            last_titan: None,
            transition: None,
        }
    }

    pub fn set_aspect(&mut self, width: u32, height: u32) {
        if width > 0 && height > 0 {
            self.aspect = width as f32 / height as f32;
        }
    }

    //回营时恢复初始镜头。
    pub fn reset(&mut self, camp_center: Vec3) {
        self.observed_world = false;
        self.last_titan = None;
        self.focus_on(camp_center);
        self.desired_yaw = std::f32::consts::FRAC_PI_4;
        self.desired_pitch = 0.66;
        self.desired_distance = 58.0;
    }

    //切换世界时直接对准新地表，避免从菜单或上一张地图的镜头位置插值。
    pub fn enter_world(&mut self, center: Vec3, terrain: &VoxelWorld) {
        self.reset(center);
        self.update(0.0, terrain, false, None);
        self.target = self.desired_target;
        self.yaw = self.desired_yaw;
        self.pitch = self.desired_pitch;
        self.distance = self.desired_distance;
        self.roll = 0.0;
    }

    //从面板定位目标时保留玩家当前的朝向和缩放。
    pub fn focus_on(&mut self, pos: Vec3) {
        self.flight_focus = None;
        self.transition = None;
        self.desired_target = pos;
        self.move_velocity = Vec3::ZERO;
        self.yaw_velocity = 0.0;
    }

    //跟随手操居民时保留玩家的旋转和缩放惯性。
    pub(crate) fn follow_citizen(&mut self, feet: Vec3) {
        self.desired_target = feet + Vec3::Y;
    }

    //退出骑乘后俯看离鞍空域，平移离开时恢复地面跟随。
    pub fn watch_flight(&mut self, pos: Vec3, yaw: f32) {
        let focus = pos + Vec3::Y * 11.0;
        self.focus_on(focus);
        self.flight_focus = Some(focus);
        self.target = focus;
        self.yaw = yaw;
        self.desired_yaw = yaw;
        self.pitch = 0.53;
        self.desired_pitch = self.pitch;
        self.distance = 68.0;
        self.desired_distance = self.distance;
    }

    //按压测场景的范围直接切入全景，重测时清除上次的定位动画。
    pub fn set_stress_overview(&mut self, center: Vec3, yaw: f32, pitch: f32, distance: f32) {
        self.reset(center);
        self.target = center;
        self.yaw = yaw;
        self.desired_yaw = yaw;
        self.pitch = pitch;
        self.desired_pitch = pitch;
        self.distance = distance;
        self.desired_distance = distance;
    }

    // 主菜单状态下缓缓围绕营地盘旋
    pub fn orbit_demo(&mut self, dt: f32, center: Vec3) {
        self.desired_target = center + Vec3::new(0.0, 2.0, 0.0);
        self.desired_yaw += dt * 0.12;
        self.desired_pitch = 0.56;
        self.desired_distance = 68.0;
    }

    #[inline]
    pub fn flat_forward(&self) -> Vec3 {
        Vec3::new(-self.yaw.sin(), 0.0, -self.yaw.cos()).normalize()
    }

    #[inline]
    pub fn flat_right(&self) -> Vec3 {
        Vec3::new(self.yaw.cos(), 0.0, -self.yaw.sin()).normalize()
    }

    //按指数平滑键盘平移速度。
    pub fn pan_keyboard(&mut self, forward_axis: f32, right_axis: f32, dt: f32) {
        if forward_axis != 0.0 || right_axis != 0.0 {
            self.transition = None;
        }
        let mut dir = self.flat_forward() * forward_axis + self.flat_right() * right_axis;
        let target_vel = if dir.length_squared() > 1e-4 {
            dir = dir.normalize();
            let base_speed = (self.distance * 0.78).clamp(4.0, 150.0) * self.pan_speed_mult;
            dir * base_speed
        } else {
            Vec3::ZERO
        };

        let accel = 1.0 - (-dt * 12.0).exp();
        self.move_velocity = self.move_velocity.lerp(target_vel, accel);
        self.desired_target += self.move_velocity * dt;
    }

    // 键盘分别控制水平旋转和俯仰。
    pub fn rotate_keyboard(&mut self, yaw_axis: f32, pitch_axis: f32, dt: f32) {
        if yaw_axis != 0.0 || pitch_axis != 0.0 {
            self.transition = None;
        }
        let target_v = yaw_axis * 1.85 * self.rot_speed_mult;
        let accel = 1.0 - (-dt * 12.0).exp();
        self.yaw_velocity += (target_v - self.yaw_velocity) * accel;
        self.desired_yaw += self.yaw_velocity * dt;
        self.desired_pitch = (self.desired_pitch + pitch_axis * self.rot_speed_mult * 1.4 * dt)
            .clamp(0.22, 1.40);
    }

    //窗口接管输入时清除残余的移动惯性。
    pub fn stop_keyboard_motion(&mut self) {
        self.move_velocity = Vec3::ZERO;
        self.yaw_velocity = 0.0;
    }

    //按窗口逻辑像素位移旋转视角。
    pub fn rotate_mouse(&mut self, dx: f32, dy: f32) {
        self.transition = None;
        self.desired_yaw -= dx * 0.0042 * self.rot_speed_mult;
        self.desired_pitch = (self.desired_pitch + dy * 0.0036 * self.rot_speed_mult).clamp(0.22, 1.40);
    }

    //按窗口逻辑像素位移平移视角。
    pub fn pan_mouse(&mut self, dx: f32, dy: f32) {
        self.transition = None;
        //洞壁压缩镜距时仍按正常最近档拖动，避免贴墙后无法移出。
        let scale = self.distance.max(3.0) * 0.00145 * self.pan_speed_mult;
        self.desired_target -= self.flat_right() * (dx * scale);
        self.desired_target += self.flat_forward() * (dy * scale);
    }

    //滚轮贴近地面后仍可缩短镜距进入矿道。
    pub fn zoom(&mut self, scroll_delta: f32) {
        self.transition = None;
        let factor = (1.0 - scroll_delta * 0.13 * self.zoom_speed_mult).clamp(0.62, 1.42);
        self.desired_distance = (self.desired_distance * factor).clamp(3.0, 280.0);
    }

    //水平和垂直方向分别平滑，用周围九点的高度减轻跨越悬崖时的抖动。
    //只在泰坦的生死状态切换时转场，读档和暂停不会重新夺取镜头。
    pub fn observe_titan(&mut self, world: &sh_sim::GameWorld) {
        let live = world.hostiles.iter()
            .find(|m| m.kind == sh_sim::MonsterKind::TitanGary)
            .map(|m| Vec3::from(m.pos));
        let previous = std::mem::replace(&mut self.last_titan, live);
        if !std::mem::replace(&mut self.observed_world, true) || live.is_some() == previous.is_some() {
            return;
        }
        let Some(pos) = live.or(previous) else { return };
        self.focus_titan(pos, world);
    }

    //场外目标不能用普通地面定位，否则镜头会被地图边缘截住。
    pub fn is_titan_focus(&self, pos: Vec3) -> bool {
        self.last_titan == Some(pos)
    }

    //镜头停在城镇一侧的边界，视线朝向场外本体中心。
    pub fn focus_titan(&mut self, pos: Vec3, world: &sh_sim::GameWorld) {
        let to_center = Vec3::Z * if pos.z < 0.0 { 1.0 } else { -1.0 };
        let edge = pos.z.clamp(8.0, world.terrain.size_z() as f32 - 8.0);
        let delta = to_center.x.atan2(to_center.z) - self.yaw;
        let yaw = self.yaw + delta.sin().atan2(delta.cos());
        self.stop_keyboard_motion();
        self.transition = Some(TitanTransition {
            origin: self.target,
            focus: Vec3::new(pos.x, pos.y + 37.5, edge),
            start_angles: Vec3::new(self.yaw, self.pitch, self.distance),
            end_angles: Vec3::new(yaw, 0.22, 90.0),
            elapsed: 0.0,
        });
    }

    //按现实时间完成镜头移动，按键、拖动或缩放可随时接管。
    pub fn update(&mut self, dt: f32, terrain: &VoxelWorld, keep_focus_height: bool, slice: Option<i32>) {
        if let Some(motion) = &mut self.transition {
            motion.elapsed += dt;
            let t = (motion.elapsed / 2.2).min(1.0);
            let k = t * t * (3.0 - 2.0 * t);
            let view = motion.start_angles.lerp(motion.end_angles, k);
            self.target = motion.origin.lerp(motion.focus, k);
            self.yaw = view.x;
            self.pitch = view.y;
            self.distance = view.z;
            self.desired_target = self.target;
            self.desired_yaw = self.yaw;
            self.desired_pitch = self.pitch;
            self.desired_distance = self.distance;
            if t >= 1.0 { self.transition = None; }
            return;
        }

        if !terrain.has_layers() {
            let margin = 8.0;
            self.desired_target.x = self.desired_target.x.clamp(margin, terrain.size_x() as f32 - margin);
            self.desired_target.z = self.desired_target.z.clamp(margin, terrain.size_z() as f32 - margin);
        }
        if self.flight_focus.is_some_and(|p| p.distance_squared(self.desired_target) > 18.0 * 18.0 || slice.is_some()) {
            self.flight_focus = None;
        }
        let close = self.desired_distance <= 10.0 && !keep_focus_height && self.flight_focus.is_none();
        if close {
            self.follow_floor(terrain, slice.unwrap_or(terrain.size_y() - 1));
        } else if !keep_focus_height && self.flight_focus.is_none() {
            //切层隐藏的山体和水面均不参与抬高镜头。
            let ceiling = slice.unwrap_or(terrain.size_y() - 1);
            let avg_h = sample_smooth_terrain_height(terrain, self.desired_target.x, self.desired_target.z, ceiling);
            self.desired_target.y = avg_h.max(terrain.water_level as f32 + 0.5).min((ceiling + 1) as f32);
        }

        let smooth_xz = 1.0 - (-dt * 16.0).exp();
        let smooth_y = 1.0 - (-dt * 5.0).exp();
        let smooth_rot = 1.0 - (-dt * 18.0).exp();
        let smooth_zoom = 1.0 - (-dt * 13.0).exp();

        self.target.x += (self.desired_target.x - self.target.x) * smooth_xz;
        self.target.z += (self.desired_target.z - self.target.z) * smooth_xz;
        self.target.y += (self.desired_target.y - self.target.y) * smooth_y;
        self.yaw += (self.desired_yaw - self.yaw) * smooth_rot;
        self.pitch += (self.desired_pitch - self.pitch) * smooth_rot;
        self.distance += (self.desired_distance - self.distance) * smooth_zoom;
        if close {
            //从焦点向后找矿道顶和侧壁，离开遮挡后自动恢复玩家选定的镜距。
            let back = self.eye_position() - self.target;
            if let Some(hit) = VoxelWorld::trace_cells(self.target, back, self.distance, |p|
                slice.is_none_or(|y| p.y <= y) && terrain.get(p.x, p.y, p.z).is_solid())
            {
                self.distance = (hit.distance - 0.15).max(0.1);
            }
        }
        self.near = (self.distance * 0.2).clamp(0.075, 0.5);
    }

    //近景只跟随脚下相邻高度的开口，悬崖顶和山体背面的地表不参与平均。
    fn follow_floor(&mut self, terrain: &VoxelWorld, ceiling: i32) {
        let goal = self.desired_target;
        let y = (goal.y.floor() as i32).min(ceiling + 1);
        let passage = |mut pos: Vec3| {
            let p = pos.floor().as_ivec3();
            let solid = |h| h >= 0 && h <= ceiling && terrain.get(p.x, h, p.z).is_solid();
            //镜头只占一个空格，低矮洞口也能通过。先向下找矿道，避免吸到山顶。
            if let Some(h) = [0, -1, -2, -3, -4, -5, -6, 1].into_iter().map(|d| y + d)
                .find(|&h| solid(h - 1) && !solid(h)) {
                pos.y = h as f32 + 0.45;
            } else if solid(y) {
                return None;
            } else if let Some(h) = terrain.landscape_y(p.x, p.z) && h < y {
                pos.y = (h as f32 + 1.45).max(terrain.water_level as f32 + 0.5);
            }
            Some(pos)
        };
        //斜向贴墙时保留沿墙的位移，转过矿道拐角不必先把镜头拉远。
        self.desired_target = passage(goal)
            .or_else(|| passage(Vec3::new(goal.x, goal.y, self.target.z)))
            .or_else(|| passage(Vec3::new(self.target.x, goal.y, goal.z)))
            .unwrap_or(self.target);
        //仅在原高度会穿入地面或洞顶时立即换层，露天坡地保留平滑过渡。
        let eye = self.desired_target.with_y(self.target.y).floor().as_ivec3();
        if eye.y <= ceiling && terrain.get(eye.x, eye.y, eye.z).is_solid() {
            self.target.y = self.desired_target.y;
        }
    }

    //从焦点和当前镜距计算眼睛位置。
    pub fn eye_position(&self) -> Vec3 {
        let horiz = self.distance * self.pitch.cos();
        let offset = Vec3::new(
            horiz * self.yaw.sin(),
            self.distance * self.pitch.sin(),
            horiz * self.yaw.cos(),
        );
        self.target + offset
    }

    pub fn view_matrix(&self) -> Mat4 {
        let view = Mat4::look_at_rh(self.eye_position(), self.target, Vec3::Y);
        if self.roll == 0.0 { view } else { Mat4::from_rotation_z(-self.roll) * view }
    }

    pub fn proj_matrix(&self) -> Mat4 {
        Mat4::perspective_rh(self.fov_y, self.aspect, self.near, self.far)
    }

    pub fn view_proj(&self) -> Mat4 {
        self.proj_matrix() * self.view_matrix()
    }

    pub fn frustum(&self) -> Frustum {
        Frustum::from_view_proj(self.view_proj())
    }

    //从屏幕位置计算拾取射线。
    pub fn screen_ray(&self, cursor: Vec2, viewport: Vec2) -> (Vec3, Vec3) {
        ironvoxel_render::camera::screen_ray(self.view_proj(), cursor, viewport)
    }
}

//先裁去切面以上的高度，再用九点加权过滤单格阶梯跳变。
fn sample_smooth_terrain_height(terrain: &VoxelWorld, fx: f32, fz: f32, ceiling: i32) -> f32 {
    let cx = fx.floor() as i32;
    let cz = fz.floor() as i32;
    const SAMPLES: [(i32, i32, f32); 9] = [
        (0, 0, 2.0),
        (5, 0, 1.0),
        (-5, 0, 1.0),
        (0, 5, 1.0),
        (0, -5, 1.0),
        (4, 4, 0.7),
        (-4, 4, 0.7),
        (4, -4, 0.7),
        (-4, -4, 0.7),
    ];
    let mut sum = 0.0;
    let mut weight = 0.0;
    for (dx, dz, w) in SAMPLES {
        if let Some(y) = terrain.landscape_y(cx.saturating_add(dx), cz.saturating_add(dz)) {
            sum += (y.min(ceiling) + 1) as f32 * w;
            weight += w;
        }
    }
    if weight > 0.0 { sum / weight } else { 14.0 }
}
