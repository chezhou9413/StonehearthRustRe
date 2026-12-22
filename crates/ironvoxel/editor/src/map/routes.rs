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
    //粗搜只取已知的最高可站立面，细搜仍然允许走洞穴或桥下。
    fn surface(&self, x: i32, z: i32) -> Option<IVec3> {
        for y in (0..REGION_SIZE).rev() {
            let p = IVec3::new(x, y, z);
            if self.0.cell(p)? != 0 {
                return (y + 2 < REGION_SIZE).then_some(p + IVec3::Y);
            }
        }
        None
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
    pub(super) fn plan(&mut self, ground: &Ground, start: IVec3, target: IVec3) -> Option<Vec<IVec3>> {
        let delta = target.as_dvec3() - start.as_dvec3();
        let distance = delta.x.abs().max(delta.z.abs());
        let goal = if distance > 48.0 {
            let p = (start.as_dvec3() + delta * (40.0 / distance)).round().as_ivec3();
            ground.surface(p.x, p.z)?
        } else {
            target
        };
        if distance > 24.0 {
            let waypoints = self.coarse.waypoints(
                start,
                goal,
                8,
                256,
                |x, z| ground.surface(x * 8 + 4, z * 8 + 4),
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
                if remaining.x.max(remaining.z) < distance
                    && let Some(segment) = self.connect(ground, start, waypoint)
                {
                    return Some(segment);
                }
            }
        }
        self.connect(ground, start, goal)
    }
}
