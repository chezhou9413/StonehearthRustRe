use glam::{IVec2, IVec3};

use super::{Change, VoxelWorld, ground};
use crate::nav::topology::can_step_between;
use crate::pathfinder::FastMap;

//每个落脚点只记录朝室外的下一步，出口指向自己。
#[derive(Debug, Default, Clone, PartialEq)]
pub(super) struct ExitRoutes {
    next: FastMap<IVec3, IVec3>,
}

//楼梯上方要能抬头，原地升降必须有真实梯段。
fn connected(t: &VoxelWorld, a: IVec3, b: IVec3, change: Change<'_>) -> bool {
    if a.y == b.y { return true; }
    let lower = if a.y < b.y { a } else { b };
    if let Change::Close(cells) = change && cells.contains(&(lower + IVec3::Y * 2)) {
        return false;
    }
    if a.x == b.x && a.z == b.z {
        t.is_ladder(a.x, a.y, a.z) || t.is_ladder(b.x, b.y, b.z)
    } else {
        can_step_between(t, a, b)
    }
}

impl ExitRoutes {
    //从外围永久地面同时出发，范围限制在工地及外墙三格内，不对楼层数或步数设限。
    pub(super) fn build(t: &VoxelWorld, bounds: (IVec2, IVec2), exits: &[IVec3], change: Change<'_>) -> Self {
        let mut routes = Self::default();
        let mut queue = Vec::with_capacity(exits.len());
        for &p in exits {
            if change.allows(t, p) {
                routes.next.insert(p, p);
                queue.push(p);
            }
        }
        routes.expand(t, bounds, queue, change);
        routes
    }

    //新楼板或梯段接入已有回程后，只扩展从这里刚刚打通的区域。
    pub(super) fn attach(&mut self, t: &VoxelWorld, bounds: (IVec2, IVec2), stand: IVec3) {
        if self.contains(stand) || !t.is_walkable(stand.x, stand.y, stand.z) { return; }
        let unchanged = Change::Close(&[]);
        for dir in [IVec3::ZERO, IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
            for dy in [-1, 0, 1] {
                let p = stand + dir + IVec3::Y * dy;
                if self.contains(p) && t.is_walkable(p.x, p.y, p.z) && connected(t, stand, p, unchanged)
                    && self.follows(t, p, unchanged) {
                    self.next.insert(stand, p);
                    self.expand(t, bounds, vec![stand], unchanged);
                    return;
                }
            }
        }
    }

    //每格只登记一个经过净空和台阶检查的前驱。
    fn expand(&mut self, t: &VoxelWorld, (lo, hi): (IVec2, IVec2), mut queue: Vec<IVec3>, change: Change<'_>) {
        let mut head = 0;
        while head < queue.len() {
            let p = queue[head];
            head += 1;
            for dir in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z, IVec3::ZERO] {
                let side = p + dir;
                if side.x < lo.x - 3 || side.x > hi.x + 3 || side.z < lo.y - 3 || side.z > hi.y + 3 { continue; }
                for dy in [0, 1, -1] {
                    let q = side + IVec3::Y * dy;
                    if !t.is_walkable(q.x, q.y, q.z) || self.contains(q)
                        || !change.allows(t, q) || !connected(t, p, q, change) { continue; }
                    self.next.insert(q, p);
                    queue.push(q);
                }
            }
        }
    }

    //当前批次刚生成的路线可以直接查表。
    pub(super) fn contains(&self, start: IVec3) -> bool {
        self.next.contains_key(&start)
    }

    //核对已铺好的路线。下楼取货只走到交接层，防困检查则必须一直走到室外。
    fn trace(&self, t: &VoxelWorld, mut p: IVec3, change: Change<'_>, level: i32,
        mut visit: impl FnMut(IVec3)) -> bool {
        while let Some(&q) = self.next.get(&p) {
            if !change.allows(t, p) { return false; }
            visit(p);
            if p.y <= level { return true; }
            if p == q { return ground(t, p.x, p.z) == Some(p); }
            if !t.is_walkable(q.x, q.y, q.z) || !connected(t, p, q, change) { return false; }
            p = q;
        }
        false
    }

    //普通落锤只复核已有路线，不复制途经格。
    pub(super) fn follows(&self, t: &VoxelWorld, start: IVec3, change: Change<'_>) -> bool {
        self.trace(t, start, change, 0, |_| {})
    }

    //保留两端站位，方便取料和送装共用同一条双向通道。
    pub(super) fn descent(&self, t: &VoxelWorld, start: IVec3, level: i32) -> Option<Vec<IVec3>> {
        if !self.contains(start) || !t.is_walkable(start.x, start.y, start.z) { return None; }
        let mut leg = Vec::new();
        self.trace(t, start, Change::Close(&[]), level, |p| leg.push(p)).then_some(leg)
    }
}
