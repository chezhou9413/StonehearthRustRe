use super::{Access, Column, FastSet, IVec3, SIDES, hammer_path};
use crate::nav::topology::can_step_between;

impl Access<'_> {
    //楼层与室外断开时，允许困在上方的工人挂下木梯，也允许坑底工人向上接到地面边缘。
    pub(super) fn escape(&self, region: u32, outside: &FastSet<u32>, exits: &[IVec3]) -> Option<(Column, IVec3)> {
        let terrain = &self.world.terrain;
        let topology = &self.world.topology;
        let mut best = None;
        let mut consider = |mut column: Column, upper: IVec3, start: IVec3| {
            if !terrain.is_walkable(start.x, start.y, start.z) || !hammer_path(terrain, start, column.next) { return; }
            column.landing = Some(upper);
            let score = (column.height, (start - self.feet).length_squared(), start.z, start.x, start.y);
            if best.as_ref().is_none_or(|&(previous, _, _)| score < previous) {
                best = Some((score, column, start));
            }
        };
        let outside_foot = |p| outside.contains(&topology.region_of(p));
        for (p, ladder) in self.landings() {
            if topology.region_of(p) != region { continue; }
            let mut lower = |top, normal| {
                if !can_step_between(terrain, top, p) { return; }
                if let Some(col) = self.project_to(top, normal, true, outside_foot) {
                    consider(Column { next: top, ..col }, p, p);
                }
            };
            //中断的悬梯沿原来的轴线接续，平台从外沿下方的第一格起步。
            if let Some(n) = ladder {
                lower(p - IVec3::Y, IVec3::new(n.x, 0, n.y));
            } else {
                for n in SIDES {
                    lower(p + n - IVec3::Y, n);
                }
            }
        }
        for &p in exits {
            if p.y <= self.feet.y || !outside_foot(p) { continue; }
            for n in SIDES {
                if let Some(col) = self.ladder_to(p + n, n) {
                    let q = col.next;
                    let start = if terrain.is_ladder(q.x, q.y - 1, q.z) { q - IVec3::Y } else { q };
                    consider(col, p, start);
                }
            }
        }
        best.map(|(_, col, start)| (col, start))
    }
}
