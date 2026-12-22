use glam::{Mat4, Vec2, Vec3, Vec4};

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
        self.test_box(min, max)
            || self.mirror.is_some_and(|h| {
                max.y > h && self.test_box(min.with_y(2.0 * h - max.y), max.with_y(2.0 * h - min.y.max(h)))
            })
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
        self.test_sphere(center, radius)
            || self
                .mirror
                .is_some_and(|h| center.y + radius > h && self.test_sphere(center.with_y(2.0 * h - center.y), radius))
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

//将窗口物理像素反投影为近裁剪面上的射线。
pub fn screen_ray(view_projection: Mat4, cursor: Vec2, viewport: Vec2) -> (Vec3, Vec3) {
    let ndc_x = (cursor.x / viewport.x.max(1.0)) * 2.0 - 1.0;
    let ndc_y = 1.0 - (cursor.y / viewport.y.max(1.0)) * 2.0;
    let inv_vp = view_projection.inverse();

    let near_p = inv_vp * Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
    let far_p = inv_vp * Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let near_w = near_p.truncate() / near_p.w;
    let far_w = far_p.truncate() / far_p.w;
    (near_w, (far_w - near_w).normalize())
}

//用实际阴影分辨率将光源投影对齐至整纹素，减轻镜头平移时的抖动。
pub fn build_snapped_light_vp(focus: Vec3, sun_dir: Vec3, extent: f32, size: u32) -> Mat4 {
    let up = if sun_dir.y.abs() > 0.96 { Vec3::Z } else { Vec3::Y };
    let light_view = Mat4::look_at_rh(focus + sun_dir * 220.0, focus, up);
    let light_proj = Mat4::orthographic_rh(-extent, extent, -extent, extent, 10.0, 480.0);
    let mut vp = light_proj * light_view;

    let half_tex = size as f32 * 0.5;
    let origin = vp * glam::Vec4::new(0.0, 0.0, 0.0, 1.0);
    let tx = origin.x * half_tex;
    let ty = origin.y * half_tex;
    let dx = (tx.round() - tx) / half_tex;
    let dy = (ty.round() - ty) / half_tex;
    vp.w_axis.x += dx;
    vp.w_axis.y += dy;
    vp
}
