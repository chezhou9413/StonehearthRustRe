use glam::{IVec3, Vec3};
use sh_sim::GameWorld;
use sh_sim::walk::CLIMB_SPEED;

use super::{Space, Walker, overlaps};

//只保存所在梯节与朝外方向。上梯和翻上平台时分小步横移，不能穿墙。
#[derive(Clone, Copy)]
pub(in crate::app::walk) struct Ladder {
    rung: IVec3,
    out: IVec3,
    grip: Vec3,
    landing: Option<Vec3>,
}

//梯节和站立格都以底面中心定位。
fn center(cell: IVec3) -> Vec3 {
    cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)
}

impl Space<'_> {
    //以已建梯节为准，不允许攀爬蓝图、拆掉的梯子和空缺的梯段。
    fn rung(&self, p: IVec3) -> bool {
        self.terrain.is_ladder(p.x, p.y, p.z)
    }

    //水平移到梯面或出口前检查整段身体净空。
    fn clear_to(&self, from: Vec3, to: Vec3) -> bool {
        let steps = (from.distance(to) / 0.16).ceil() as i32;
        (1..=steps).all(|i| !overlaps(from.lerp(to, i as f32 / steps as f32), |p| self.blocked(p)))
    }
}

impl Walker {
    //从梯脚面向墙壁，或从平台边缘朝梯顶探身，都可以抓住木梯。
    pub fn nearby_ladder(&self, world: &GameWorld, space: &Space, forward: Vec3) -> Option<Ladder> {
        if self.velocity != 0.0 || self.feet.y.fract() != 0.0 || !space.supported(self.feet) { return None; }
        let cell = self.feet.floor().as_ivec3();
        for side in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            let at = cell + side;
            let rung = if space.rung(at) { at } else { at - IVec3::Y };
            if !space.rung(rung) { continue; }
            let Some(n) = world.ladder_normal_at(rung) else { continue };
            let out = IVec3::new(n.x, 0, n.y);
            let base = center(at);
            let delta = base - self.feet;
            let down = rung.y < cell.y;
            let facing = if down { delta.normalize_or_zero() } else { -out.as_vec3() };
            if forward.dot(facing) < 0.45 || delta.length_squared() > 1.55 * 1.55
                || !down && delta.cross(facing).length_squared() > 0.7 * 0.7 { continue; }
            //宽敞处留出看清横档的距离，窄井里贴近梯面。
            let grip = [0.64, 0.2].into_iter().map(|d| base + out.as_vec3() * d)
                .find(|&pos| space.clear_to(self.feet, pos));
            if let Some(grip) = grip {
                return Some(Ladder { rung, out, grip, landing: None });
            }
        }
        None
    }
}

impl Ladder {
    //攀爬动画本身已有向外偏移，联机模型使用梯节中心，登上平台时切回步行。
    pub fn mounted_pose(self, feet: Vec3) -> Option<(Vec3, f32)> {
        if self.landing.is_some() || self.grip.with_y(feet.y).distance_squared(feet) > 1e-6 { return None; }
        Some((center(self.rung).with_y(feet.y), (-self.out.x as f32).atan2(-self.out.z as f32)))
    }

    //从梯顶抓梯时脚底与上层平台齐平。
    pub fn from_top(self) -> bool {
        self.grip.y > self.rung.y as f32
    }

    //向上越过最后一节后，优先走到墙顶，其次选择两侧的可站立平台。
    fn exit(&self, space: &Space, feet: Vec3) -> Option<Vec3> {
        let top = self.rung + IVec3::Y;
        let side = IVec3::new(self.out.z, 0, -self.out.x);
        [-self.out, side, -side, self.out].into_iter().map(|d| center(top + d))
            .find(|&p| space.supported(p) && space.clear_to(feet, p))
    }

    //松开方向键即停在梯上。每跨一节重新确认下一节存在，不能跨越断口。
    pub(super) fn step(mut self, space: &Space, feet: &mut Vec3, axis: f32, dt: f32) -> Option<Self> {
        if !space.rung(self.rung) { return None; }
        let target = self.landing.unwrap_or(self.grip).with_y(feet.y);
        let shift = target - *feet;
        if shift.length_squared() > 1e-6 {
            let next = *feet + shift.clamp_length_max(4.2 * dt);
            if overlaps(next, |p| space.blocked(p)) {
                self.landing = None;
                self.grip = *feet;
                return Some(self);
            }
            *feet = next;
            return Some(self);
        }
        if self.landing.is_some() { return None; }
        if axis == 0.0 { return Some(self); }
        let bottom = self.rung.y as f32;
        let next = feet.with_y((feet.y + axis * CLIMB_SPEED * dt).clamp(bottom, bottom + 1.0));
        if overlaps(next, |p| space.blocked(p)) {
            //上层走廊可能比梯脚窄，先向梯面收拢再继续。
            let tucked = center(self.rung).with_y(feet.y) + self.out.as_vec3() * 0.2;
            if space.clear_to(*feet, tucked) { self.grip = tucked; }
            return Some(self);
        }
        *feet = next;
        if axis > 0.0 && next.y == bottom + 1.0 {
            if space.rung(self.rung + IVec3::Y) {
                self.rung += IVec3::Y;
            } else {
                self.landing = self.exit(space, next);
            }
        } else if axis < 0.0 && next.y == bottom {
            if space.rung(self.rung - IVec3::Y) {
                self.rung -= IVec3::Y;
            } else if space.supported(next) {
                return None;
            }
        }
        Some(self)
    }
}
