use glam::{IVec3, Vec3};
use sh_assets::vanilla::{enemy_moves::EnemyRanged, jobs::FlightSpec};

use super::{flight, in_order_area, standing_cell};
use crate::nav::topology::can_step_between;
use crate::{VoxelWorld, pathfinder};

//射程按双方所在格计算，驻防按旗帜方区或营地半径限制射手的站位。
#[derive(Clone, Copy)]
pub(super) struct FiringArea {
    pub range: f32,
    pub launch: FlightSpec,
    pub leash: Option<(Vec3, f32, bool)>,
}

impl FiringArea {
    //敌方营地以出生点为圆心，出征后解除守卫限制。
    pub fn enemy(weapon: &EnemyRanged, zone: Option<(Vec3, f32)>) -> Self {
        Self { range: weapon.range, launch: weapon.flight, leash: zone.map(|(home, radius)| (home, radius, false)) }
    }

    //行军和自由作战不受固定区域限制。
    fn inside(self, pos: Vec3) -> bool {
        self.leash.is_none_or(|(center, radius, square)| in_order_area(center, radius, square, pos, 0.0))
    }

    //先检查身体到出手点的短段，再从箭头沿实际弹道检查遮挡，防止贴墙时越过墙角。
    pub fn can_shoot(self, terrain: &VoxelWorld, pos: Vec3, target: Vec3) -> bool {
        let cell = standing_cell(pos);
        if pos.floor().distance_squared(target.floor()) > self.range * self.range
            || !self.inside(pos) || terrain.is_ladder(cell.x, cell.y, cell.z) { return false; }
        let delta = target - pos;
        let from = flight::origin(self.launch, pos, delta.x.atan2(delta.z));
        terrain.has_line_of_sight(pos + Vec3::Y * self.launch.start[1], from)
            && terrain.has_line_of_sight(from, target + Vec3::Y * self.launch.height)
    }

    //在能走到且可出手的格子停步，跨沟或隔墙时无需走到目标脚下。
    pub fn path(self, terrain: &VoxelWorld, start: IVec3, target: Vec3, hostile: bool) -> Option<Vec<IVec3>> {
        let center = target.floor().as_ivec3();
        let radius = IVec3::splat(self.range.floor() as i32);
        pathfinder::path_to_stand(terrain, start, (center - radius, center + radius), hostile, |cell| {
            cell != start && self.can_shoot(terrain, cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5), target)
        })
    }

    //恢复期沿远离目标的直线移动，遇到墙角、悬崖或防区边缘即停。
    pub fn retreat(self, terrain: &VoxelWorld, pos: Vec3, target: Vec3, step: f32, margin: f32,
        hostile: bool) -> Option<(Vec3, f32)> {
        let delta = pos - target;
        let mut left = step.min(self.range - margin - delta.length());
        if left <= 0.0 { return None; }
        let away = Vec3::new(delta.x, 0.0, delta.z).try_normalize()?;
        let mut current = pos;
        let open = |cell: IVec3| {
            terrain.is_walkable(cell.x, cell.y, cell.z)
                && !terrain.is_ladder(cell.x, cell.y, cell.z)
                && (!hostile || !terrain.is_portal(cell.x, cell.y, cell.z))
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
