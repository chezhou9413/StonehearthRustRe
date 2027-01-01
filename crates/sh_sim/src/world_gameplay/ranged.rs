use glam::{IVec3, Vec3};
use sh_assets::vanilla::{enemy_moves::EnemyRanged, jobs::FlightSpec};

use super::{flight, in_order_area, standing_cell};
use crate::nav::topology::can_step_between;
use crate::{VoxelWorld, pathfinder};

//远程按格计算射程，近战按实体间距判断。受令驻防时限制攻击者的落脚点。
#[derive(Clone, Copy)]
pub(super) struct AttackArea {
    pub range: f32,
    pub launch: Option<FlightSpec>,
    pub leash: Option<(Vec3, f32, bool)>,
}

//将寻路终点限制在目标可达范围与方形防区重叠的部分，路径本身可以绕开障碍。
pub(super) fn stand_bounds(target: Vec3, reach: i32, zone: Option<(Vec3, f32)>) -> Option<(IVec3, IVec3)> {
    let point = target.floor().as_ivec3();
    let mut lo = point - IVec3::splat(reach);
    let mut hi = point + IVec3::splat(reach);
    if let Some((center, radius)) = zone {
        let center = center.floor().as_ivec3();
        let radius = radius.floor() as i32;
        for axis in [0, 2] {
            lo[axis] = lo[axis].max(center[axis] - radius);
            hi[axis] = hi[axis].min(center[axis] + radius);
        }
    }
    lo.cmple(hi).all().then_some((lo, hi))
}

impl AttackArea {
    //敌方营地同样按方形防区约束站位，出征后解除限制。
    pub fn enemy(weapon: Option<&EnemyRanged>, range: f32, zone: Option<(Vec3, f32)>) -> Self {
        Self { range, launch: weapon.map(|w| w.flight), leash: zone.map(|(home, radius)| (home, radius, true)) }
    }

    //行军和自由作战不受固定区域限制。
    fn inside(self, pos: Vec3) -> bool {
        self.leash.is_none_or(|(center, radius, square)| in_order_area(center, radius, square, pos, 0.0))
    }

    //先检查身体到出手点的短段，再从箭头沿实际弹道检查遮挡，防止贴墙时越过墙角。
    pub fn can_attack(self, terrain: &VoxelWorld, pos: Vec3, target: Vec3) -> bool {
        if !self.inside(pos) { return false; }
        let Some(launch) = self.launch else {
            return super::melee_reaches(terrain, pos, target, self.range);
        };
        let cell = standing_cell(pos);
        if pos.floor().distance_squared(target.floor()) > self.range * self.range
            || terrain.is_ladder(cell.x, cell.y, cell.z) { return false; }
        let delta = target - pos;
        let from = flight::origin(launch, pos, delta.x.atan2(delta.z));
        terrain.has_line_of_sight(pos + Vec3::Y * launch.start[1], from)
            && terrain.has_line_of_sight(from, target + Vec3::Y * launch.height)
    }

    //追到原定站位时允许目标在这段路上移开少许。索敌、选位和远射仍使用正常距离。
    pub fn after_pursuit(mut self, terrain: &VoxelWorld, pos: Vec3, target: Vec3, arrived: bool, margin: f32) -> bool {
        if arrived && self.launch.is_none() { self.range += margin; }
        self.can_attack(terrain, pos, target)
    }

    //在能走到且可出手的格子停步，跨沟或隔墙时无需走到目标脚下。
    pub fn path(self, game: &crate::GameWorld, start: IVec3, target: Vec3, hostile: bool) -> Option<Vec<IVec3>> {
        let reach = if self.launch.is_some() { self.range.floor() } else { self.range.ceil() };
        let bounds = stand_bounds(target, reach as i32, self.leash.map(|(c, r, _)| (c, r)))?;
        pathfinder::path_to_stand(game, start, bounds, hostile, |cell| {
            cell != start && self.can_attack(&game.terrain, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5), target)
        })
    }

    //优先直退。居民被挡住时沿墙侧移或斜退，同时保留射界和防区限制。
    pub fn retreat(self, terrain: &VoxelWorld, pos: Vec3, target: Vec3, step: f32, margin: f32,
        hostile: bool) -> Option<(Vec3, f32)> {
        let delta = pos - target;
        let step = step.min(self.range - margin - delta.length());
        if step <= 0.0 { return None; }
        let away = Vec3::new(delta.x, 0.0, delta.z).try_normalize()?;
        let direct = self.retreat_along(terrain, pos, away, step, hostile);
        if direct.is_some() || hostile { return direct; }
        let side = away.cross(Vec3::Y);
        let diagonal = std::f32::consts::FRAC_1_SQRT_2;
        let axes = [Vec3::X * away.x.signum(), Vec3::Z * away.z.signum()];
        [(away + side) * diagonal, (away - side) * diagonal, axes[0], axes[1], side, -side]
            .into_iter()
            .filter_map(|dir| self.retreat_along(terrain, pos, dir, step, false))
            .filter(|(next, _)| next.distance_squared(target) > delta.length_squared()
                && self.can_attack(terrain, *next, target))
            .max_by(|(a, _), (b, _)| a.distance_squared(target).total_cmp(&b.distance_squared(target)))
    }

    //分段检查移动，转向时同样不能穿墙、抄过斜角或跨下断崖。
    fn retreat_along(self, terrain: &VoxelWorld, pos: Vec3, away: Vec3, mut left: f32,
        hostile: bool) -> Option<(Vec3, f32)> {
        let mut current = pos;
        let open = |cell: IVec3| {
            terrain.is_walkable(cell.x, cell.y, cell.z)
                && !terrain.is_ladder(cell.x, cell.y, cell.z)
                && (!hostile || !terrain.hostile_blocked(cell))
        };
        while left > 0.0 {
            let distance = left.min(0.5);
            let mut next = current + away * distance;
            let start = standing_cell(current);
            let end = standing_cell(next);
            if start.x != end.x && start.z != end.z {
                //与寻路一致，斜走要求同层的两个正交邻格都可通行。
                if !open(end) || !open(IVec3::new(start.x, start.y, end.z))
                    || !open(IVec3::new(end.x, start.y, start.z)) { break; }
            } else if end != start {
                let Some(cell) = [end, end + IVec3::Y, end - IVec3::Y].into_iter()
                    .find(|&cell| open(cell) && can_step_between(terrain, start, cell)) else { break };
                next.y = cell.y as f32;
            }
            if !self.inside(next) { break; }
            current = next;
            left -= distance;
        }
        (current != pos).then_some((current, away.x.atan2(away.z)))
    }
}
