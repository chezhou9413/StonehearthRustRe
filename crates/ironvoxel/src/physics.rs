mod body;
pub use body::{Body, Bounds};
use glam::{IVec3, Vec3};

//角色的碰撞尺寸和运动参数，位置取脚底中心。
pub struct Character {
    pub radius: f32,
    pub height: f32,
    pub jump_speed: f32,
    pub gravity: f32,
    pub terminal_speed: f32,
}

//地形和动态物件共同决定身体阻挡与脚下支撑。
pub trait Collision {
    fn blocked(&self, cell: IVec3) -> bool;
    fn supported(&self, feet: Vec3) -> bool;
}

impl Character {
    //检查整个身体覆盖的格子，含斜向贴墙时的两个角。
    pub fn overlaps(&self, feet: Vec3, mut test: impl FnMut(IVec3) -> bool) -> bool {
        let lo = (feet - Vec3::new(self.radius, 0.0, self.radius)).floor().as_ivec3();
        let hi = (feet + Vec3::new(self.radius, self.height - 0.001, self.radius)).floor().as_ivec3();
        (lo.x..=hi.x).any(|x| (lo.z..=hi.z).any(|z| (lo.y..=hi.y).any(|y| test(IVec3::new(x, y, z)))))
    }

    //沿脚下四角查找地板，离开最后一块踏面才下台阶。
    pub fn supported(&self, feet: Vec3, solid: impl Fn(i32, i32, i32) -> bool) -> bool {
        let y = feet.y.floor() as i32 - 1;
        [-self.radius, self.radius].into_iter().any(|dx| {
            [-self.radius, self.radius]
                .into_iter()
                .any(|dz| solid((feet.x + dx).floor() as i32, y, (feet.z + dz).floor() as i32))
        })
    }

    //分轴滑墙。踏上一级前，原地抬头和前移后的身体都必须有净空。
    fn slide(&self, space: &impl Collision, feet: &mut Vec3, delta: Vec3, grounded: bool) {
        if delta == Vec3::ZERO {
            return;
        }
        let next = *feet + delta;
        if self.overlaps(next, |p| space.blocked(p)) {
            let up = next + Vec3::Y;
            if grounded
                && space.supported(up)
                && !self.overlaps(*feet + Vec3::Y, |p| space.blocked(p))
                && !self.overlaps(up, |p| space.blocked(p))
            {
                *feet = up;
            }
        } else if !grounded || space.supported(next) {
            *feet = next;
        } else {
            //普通移动止于高落差边缘，主动跳跃时才允许越过。
            let down = next - Vec3::Y;
            if space.supported(down) && !self.overlaps(down, |p| space.blocked(p)) {
                *feet = down;
            }
        }
    }

    //离开梯子后恢复重力，地面移动仍按原有方式跨越楼梯。
    pub fn ground_step(
        &self,
        space: &impl Collision,
        feet: &mut Vec3,
        velocity: &mut f32,
        speed: Vec3,
        jump: bool,
        step: f32,
    ) {
        let grounded = *velocity == 0.0 && feet.y.fract() == 0.0 && space.supported(*feet);
        if jump && grounded {
            *velocity = self.jump_speed;
        }
        let walking = grounded && *velocity == 0.0;
        self.slide(space, feet, Vec3::X * speed.x * step, walking);
        self.slide(space, feet, Vec3::Z * speed.z * step, walking);
        if !walking {
            *velocity = (*velocity - self.gravity * step).max(-self.terminal_speed);
            let next = *feet + Vec3::Y * *velocity * step;
            if !self.overlaps(next, |p| space.blocked(p)) {
                *feet = next;
            } else if *velocity > 0.0 {
                feet.y = (next.y + self.height).floor() - self.height;
                *velocity = 0.0;
            } else {
                feet.y = next.y.ceil();
                *velocity = 0.0;
            }
        }
    }
}
