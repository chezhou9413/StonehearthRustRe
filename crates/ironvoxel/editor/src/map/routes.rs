use glam::IVec3;
use ironvoxel::{
    navigation::{self, AStar, Hierarchy, Navigation, StepCosts},
    stream::{Loaded, REGION_SIZE},
};

//角色脚下须有支撑，两格身高都不能进入未知地形。
pub(super) struct Ground<'a>(pub &'a Loaded<u8>);

impl Navigation for Ground<'_> {
    //本工具的各类地面使用同一套移动代价。
    fn rates(&self) -> StepCosts {
        StepCosts { straight: 10, diagonal: 14, step: 5, ladder: 12 }
    }

    //按角色脚部位置判断通行。
    fn walk_costs(&self, p: IVec3) -> Option<(u8, u8)> {
        (self.0.cell(p - IVec3::Y)? != 0 && self.0.cell(p)? == 0 && self.0.cell(p + IVec3::Y)? == 0).then_some((10, 14))
    }

    //编辑器的基础材质没有梯子。
    fn is_ladder(&self, _: i32, _: i32, _: i32) -> bool {
        false
    }

    //抬脚或下台阶时检查头顶空间。
    fn is_blocked(&self, x: i32, y: i32, z: i32) -> bool {
        self.0.cell(IVec3::new(x, y, z)) != Some(0)
    }
}

impl Ground<'_> {
    //从预计高度向上下两侧寻找最近的落脚面，避免把洞穴路线投影到顶层。
    fn surface(&self, near: IVec3) -> Option<IVec3> {
        (0..REGION_SIZE).flat_map(|i| [i, -i - 1]).map(|dy| near + IVec3::Y * dy)
            .find(|&p| self.walk_costs(p).is_some())
    }
}

//每张图复用搜索内存，每次仅规划一个已驻留的行走区段。
#[derive(Default)]
pub(super) struct Routes {
    fine: AStar,
    coarse: Hierarchy,
}

impl Routes {
    //只接收细搜逐格验证过的路线。
    fn connect(&mut self, ground: &Ground, from: IVec3, to: IVec3) -> Option<Vec<IVec3>> {
        self.fine.reset(ground);
        self.fine.visit(from, from, 0, to, to);
        navigation::search_open(&mut self.fine, ground, (to, to), false, 4096, |_| None, |_, _| true, |_, p| p == to)?;
        Some(self.fine.path(from, to))
    }

    //远距离目标先投影到当前窗口，选取前方路标，走完再向下一片区域推进。
    pub(super) fn plan(&mut self, ground: &Ground, start: IVec3, target: IVec3, depth: bool) -> Option<Vec<IVec3>> {
        let delta = target.as_dvec3() - start.as_dvec3();
        let distance = delta.abs().max_element();
        //井壁上下两圈可能有相同的水平坐标，沿螺旋坡道逐段前进，避免直线插值选回原地。
        if depth && delta.y.abs() > 6.0 && super::terrain::on_ramp(start) && super::terrain::on_ramp(target) {
            let angle = (start.z as f32).atan2(start.x as f32) - delta.y.signum() as f32 * 0.4;
            let p = IVec3::new((59.0 * angle.cos()).round() as i32, start.y, (59.0 * angle.sin()).round() as i32);
            let next = ground.surface(p)?;
            if next.y.abs_diff(target.y) < start.y.abs_diff(target.y) {
                return self.connect(ground, start, next);
            }
            return None;
        }
        let goal = if distance > 48.0 {
            let p = (start.as_dvec3() + delta * (40.0 / distance)).round().as_ivec3();
            let next = ground.surface(p)?;
            if next == start { return None; }
            next
        } else {
            target
        };
        if distance > 24.0 {
            let waypoints = self.coarse.waypoints(
                start,
                goal,
                8,
                256,
                |x, z| ground.surface(IVec3::new(x * 8 + 4, start.y, z * 8 + 4)),
                |a, b| {
                    let rise = a.y.abs_diff(b.y);
                    (rise <= 6).then_some(rise * 2)
                },
            );
            if let Some(path) = waypoints
                && path.len() > 4
            {
                let waypoint = path[2];
                let remaining = (target.as_dvec3() - waypoint.as_dvec3()).abs();
                if remaining.max_element() < distance
                    && let Some(segment) = self.connect(ground, start, waypoint)
                {
                    return Some(segment);
                }
            }
        }
        self.connect(ground, start, goal)
    }
}
