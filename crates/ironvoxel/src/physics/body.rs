use glam::{IVec3, Vec3};

//轴对齐包围盒的最小和最大端点。
#[derive(Clone, Copy, Debug)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    //视线穿过实心盒的内部才算被遮挡。擦边和相机在盒内时保留绘制。
    pub fn hides(&self, eye: Vec3, target: Self) -> bool {
        let center = (target.min + target.max) * 0.5;
        if !self.blocks(eye, center) { return false; }
        (0..8).all(|i| {
            let corner = Vec3::new(
                if i & 1 == 0 { target.min.x } else { target.max.x },
                if i & 2 == 0 { target.min.y } else { target.max.y },
                if i & 4 == 0 { target.min.z } else { target.max.z },
            );
            self.blocks(eye, corner)
        })
    }

    //对每个轴求线段在盒子内的参数区间，平行轴单独判断。
    fn blocks(&self, from: Vec3, to: Vec3) -> bool {
        let (mut near, mut far) = (0.0f32, 1.0f32);
        for i in 0..3 {
            let d = to[i] - from[i];
            if d == 0.0 {
                if from[i] <= self.min[i] || from[i] >= self.max[i] { return false; }
                continue;
            }
            let a = (self.min[i] - from[i]) / d;
            let b = (self.max[i] - from[i]) / d;
            near = near.max(a.min(b));
            far = far.min(a.max(b));
            if near + 0.00001 >= far { return false; }
        }
        near > 0.0
    }
}

//体素刚体的坐标表示中心，半尺寸必须为正。位置由宿主在初始无碰撞处设置。
pub struct Body {
    pub center: Vec3,
    pub half: Vec3,
    pub velocity: Vec3,
}

impl Body {
    //按经过的整数面扫掠，快速物体不会跳过薄墙。返回各轴的接触法向。
    pub fn advance(&mut self, seconds: f32, gravity: Vec3, restitution: f32,
        solid: impl Fn(IVec3) -> bool) -> IVec3 {
        self.velocity += gravity * seconds;
        let mut normal = IVec3::ZERO;
        for axis in [1, 0, 2] {
            let delta = self.velocity[axis] * seconds;
            if delta == 0.0 { continue; }
            let dir = delta.signum();
            let face = self.center[axis] + dir * self.half[axis];
            let mut edge = if dir > 0.0 { face.ceil() } else { face.floor() } as i64;
            let (a,b) = ((axis + 1) % 3, (axis + 2) % 3);
            let lo = (self.center - self.half).floor().as_ivec3();
            let hi = (self.center + self.half).ceil().as_ivec3();
            let mut next = self.center[axis] + delta;
            while (edge as f32 - face) * dir < delta.abs() {
                let mut cell = IVec3::ZERO;
                cell[axis] = i32::try_from(edge - i64::from(dir < 0.0)).expect("刚体离开可表示的体素坐标");
                if (lo[a]..hi[a]).any(|u| (lo[b]..hi[b]).any(|v| {
                    cell[a] = u;
                    cell[b] = v;
                    solid(cell)
                })) {
                    next = edge as f32 - dir * self.half[axis];
                    self.velocity[axis] *= -restitution;
                    normal[axis] = -dir as i32;
                    break;
                }
                edge += dir as i64;
            }
            self.center[axis] = next;
        }
        normal
    }
}
