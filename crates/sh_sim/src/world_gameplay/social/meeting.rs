use std::collections::VecDeque;
use glam::{IVec3, Vec3};

use crate::GameWorld;
use crate::pathfinder::{find_path, find_path_to_any};
use crate::scheduler::adjacent_or_self_cells;

//使用实际行走终点的脚底位置判断站距。
fn center(cell: IVec3) -> Vec3 {
    cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)
}

//从路径两端相向推进，允许任意一方多走一步，双方不能进入同一格或交叉。
fn meeting_steps(a: Vec3, b: Vec3, path: &[IVec3], can_talk: impl Fn(Vec3, Vec3) -> bool) -> Option<(usize, usize)> {
    let (mut left, mut right) = (a, b);
    let n = path.len();
    for k in 0..n.div_ceil(2) {
        if can_talk(left, right) { return Some((k, k)); }
        if k + 1 >= n - k { break; }
        //寻路结果不含起点而包含终点，反向走第一步要跳过末格。
        let next_left = center(path[k]);
        let next_right = center(path[n - 2 - k]);
        if can_talk(next_left, right) { return Some((k + 1, k)); }
        if can_talk(left, next_right) { return Some((k, k + 1)); }
        left = next_left;
        right = next_right;
    }
    None
}

impl GameWorld {
    //问候结束后按双方半径选择停步位置。宠物交谈时发起者是动物。
    pub(crate) fn conversation_paths(&mut self, a: Vec3, b: Vec3, pet_radius: Option<f32>) -> Option<[VecDeque<IVec3>; 2]> {
        let rules = *self.resources.social_rules();
        let stop_sq = rules.standing_distance(pet_radius.unwrap_or(rules.human_radius)).powi(2);
        let eyes = if pet_radius.is_some() { [0.5, 1.0] } else { [1.4, 1.4] };
        let distance = a.distance_squared(b);
        let together = distance > rules.move_together.powi(2);
        let cells = [a, b].map(|p| IVec3::new(p.x.floor() as i32, p.y.round() as i32, p.z.floor() as i32));
        let mut paths = [VecDeque::new(), VecDeque::new()];
        if cells[0] != cells[1] && distance <= stop_sq
            && self.terrain.has_line_of_sight(a + Vec3::Y * eyes[0], b + Vec3::Y * eyes[1]) {
            return Some(paths);
        }
        let walker = usize::from(!together && self.next_rand_f32() >= rules.initiator_chance);
        let can_talk = |p: Vec3, q: Vec3| p.distance_squared(q) <= stop_sq
            && self.terrain.has_line_of_sight(p + Vec3::Y * eyes[0], q + Vec3::Y * eyes[1]);
        if together {
            let path = find_path(&self.terrain, cells[0], cells[1])?;
            let (left, right) = meeting_steps(a, b, &path, can_talk)?;
            paths[0].extend(path.iter().take(left).copied());
            paths[1].extend(path.iter().rev().skip(1).take(right).copied());
        } else {
            let target = cells[1 - walker];
            let mut goals = adjacent_or_self_cells(&self.terrain, target);
            goals.retain(|p| *p != target);
            let path = find_path_to_any(&self.terrain, cells[walker], &goals)?;
            let last = path.iter().position(|&p| p != target && if walker == 0 {
                can_talk(center(p), b)
            } else { can_talk(a, center(p)) })?;
            paths[walker].extend(path[..=last].iter().copied());
        }
        Some(paths)
    }
}
