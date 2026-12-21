use glam::{Mat4, Vec2, Vec3, Vec4};
use sh_sim::VoxelWorld;

//视锥体的六个平面用来裁剪区块和实体。
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [Vec4; 6],
    mirror: Option<f32>,
}

impl Frustum {
    //从视图投影矩阵取出朝向视锥内部的单位平面。
    pub fn from_view_proj(vp: Mat4) -> Self {
        let r0 = vp.row(0);
        let r1 = vp.row(1);
        let r2 = vp.row(2);
        let r3 = vp.row(3);

        let mut planes = [
            r3 + r0, // 左
            r3 - r0, // 右
            r3 + r1, // 下
            r3 - r1, // 上
            r2,      //近平面，深度范围为零到一
            r3 - r2, // 远
        ];
        for p in &mut planes {
            let len = p.truncate().length();
            if len > 1e-6 {
                *p /= len;
            }
        }
        Self { planes, mirror: None }
    }

    //场景和倒影共用绘制列表。主画面外的岸边物体也要保留到镜像裁剪。
    pub fn with_mirror(mut self, height: f32) -> Self {
        self.mirror = (height >= 0.0).then_some(height);
        self
    }

    //只在原包围盒被剔除时检查水面以上的镜像。
    #[inline]
    pub fn intersects_aabb(&self, min: Vec3, max: Vec3) -> bool {
        self.test_box(min, max) || self.mirror.is_some_and(|h| max.y > h &&
            self.test_box(min.with_y(2.0 * h - max.y), max.with_y(2.0 * h - min.y.max(h))))
    }

    //按各平面法线选择最远角点。
    #[inline]
    fn test_box(&self, min: Vec3, max: Vec3) -> bool {
        for p in &self.planes {
            let px = if p.x >= 0.0 { max.x } else { min.x };
            let py = if p.y >= 0.0 { max.y } else { min.y };
            let pz = if p.z >= 0.0 { max.z } else { min.z };
            if p.x * px + p.y * py + p.z * pz + p.w < 0.0 {
                return false;
            }
        }
        true
    }

    //只有整个分块在主视锥内时才跳过逐个实体检查。
    #[inline]
    pub fn contains_aabb(&self, min: Vec3, max: Vec3) -> bool {
        self.test_box(max, min)
    }

    //物体或其水中倒影可见时保留实例。
    #[inline]
    pub fn intersects_sphere(&self, center: Vec3, radius: f32) -> bool {
        self.test_sphere(center, radius) || self.mirror.is_some_and(|h| center.y + radius > h &&
            self.test_sphere(center.with_y(2.0 * h - center.y), radius))
    }

    //球体完全落到任一裁剪平面背后时剔除。
    #[inline]
    fn test_sphere(&self, center: Vec3, radius: f32) -> bool {
        for p in &self.planes {
            if p.x * center.x + p.y * center.y + p.z * center.z + p.w < -radius {
                return false;
            }
        }
        true
    }
}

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

    //从面板定位目标时保留玩家当前的朝向和缩放。
    pub fn focus_on(&mut self, pos: Vec3) {
        self.flight_focus = None;
        self.transition = None;
        self.desired_target = pos;
        self.move_velocity = Vec3::ZERO;
        self.yaw_velocity = 0.0;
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
            let base_speed = (self.distance * 0.78).clamp(16.0, 150.0) * self.pan_speed_mult;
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

    // 原始鼠标位移旋转视角
    pub fn rotate_mouse(&mut self, dx: f32, dy: f32) {
        self.transition = None;
        self.desired_yaw -= dx * 0.0042 * self.rot_speed_mult;
        self.desired_pitch = (self.desired_pitch + dy * 0.0036 * self.rot_speed_mult).clamp(0.22, 1.40);
    }

    // 原始鼠标中键拖拽平移
    pub fn pan_mouse(&mut self, dx: f32, dy: f32) {
        self.transition = None;
        let scale = self.distance * 0.00145 * self.pan_speed_mult;
        self.desired_target -= self.flat_right() * (dx * scale);
        self.desired_target += self.flat_forward() * (dy * scale);
    }

    // 滚轮指数平滑缩放（支持超大地图全局俯瞰）
    pub fn zoom(&mut self, scroll_delta: f32) {
        self.transition = None;
        let factor = (1.0 - scroll_delta * 0.13 * self.zoom_speed_mult).clamp(0.62, 1.42);
        self.desired_distance = (self.desired_distance * factor).clamp(10.0, 280.0);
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
        let margin = 8.0;
        let max_x = terrain.size_x() as f32 - margin;
        let max_z = terrain.size_z() as f32 - margin;
        self.desired_target.x = self.desired_target.x.clamp(margin, max_x);
        self.desired_target.z = self.desired_target.z.clamp(margin, max_z);

        if self.flight_focus.is_some_and(|p| p.distance_squared(self.desired_target) > 18.0 * 18.0 || slice.is_some()) {
            self.flight_focus = None;
        }
        if !keep_focus_height && self.flight_focus.is_none() {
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
    }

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

    pub fn screen_ray(&self, cursor: Vec2, viewport: Vec2) -> (Vec3, Vec3) {
        let ndc_x = (cursor.x / viewport.x.max(1.0)) * 2.0 - 1.0;
        let ndc_y = 1.0 - (cursor.y / viewport.y.max(1.0)) * 2.0;
        let inv_vp = self.view_proj().inverse();

        let near_p = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
        let far_p = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
        let near_w = near_p.truncate() / near_p.w;
        let far_w = far_p.truncate() / far_p.w;
        (near_w, (far_w - near_w).normalize())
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
        if let Some(y) = terrain.surface_y(cx + dx, cz + dz) {
            sum += (y.min(ceiling) + 1) as f32 * w;
            weight += w;
        }
    }
    if weight > 0.0 { sum / weight } else { 14.0 }
}
