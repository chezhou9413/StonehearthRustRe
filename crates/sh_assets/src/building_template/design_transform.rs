use glam::{IVec2, IVec3};

use super::design::{Design, RoofConfig, Wall};
use super::{BlueprintFixture, WallView, stairs::StairShape};

//蓝图坐标正向旋转一格对应绕 Y 轴九十度。
pub(super) fn rotate(p: IVec3, steps: i32) -> IVec3 {
    match steps {
        1 => IVec3::new(p.z, p.y, -p.x),
        2 => IVec3::new(-p.x, p.y, -p.z),
        3 => IVec3::new(-p.z, p.y, p.x),
        _ => p,
    }
}

impl RoofConfig {
    //有独立挑檐的模板旋转后仍沿原有的坡面落水。
    fn rotate(&mut self, steps: i32) {
        for _ in 0..steps {
            let [left, right, back, front] = self.overhang;
            self.overhang = [back, front, right, left];
            (self.slope_left, self.slope_right, self.slope_back, self.slope_front) =
                (self.slope_back, self.slope_front, self.slope_right, self.slope_left);
        }
    }
}

//整栋模板和编辑中的单件共用整数格变换。先绕竖轴转向，再平移到目标位置。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GridTransform {
    steps: i32,
    shift: IVec3,
}

impl GridTransform {
    //正负步数统一到四个方向。
    pub fn new(steps: i32, shift: IVec3) -> Self {
        Self { steps: steps.rem_euclid(4), shift }
    }

    //平移允许更新邻室边界，转向只改变选中构件。
    pub fn rotates(self) -> bool { self.steps != 0 }

    //奇偶边长互换时校正取整后的中心，连续旋转四次仍落在原格。
    pub fn around_bounds(steps: i32, min: IVec3, max: IVec3) -> Self {
        let mut transform = Self::new(steps, IVec3::ZERO);
        let center = |v: IVec3| IVec3::new(v.x.div_euclid(2), 0, v.z.div_euclid(2));
        let sum = min + max;
        transform.shift = center(sum) - center(transform.direction(sum));
        transform
    }

    //方向和相对位移只旋转，不叠加世界坐标。
    pub fn direction(self, delta: IVec3) -> IVec3 { rotate(delta, self.steps) }

    //墙柱、脚点与实体格使用相同的格心坐标。
    pub fn point(self, p: IVec3) -> IVec3 { self.direction(p) + self.shift }

    //重建楼板和墙面时反查原有涂色与手工洞口。
    pub fn source(self, p: IVec3) -> IVec3 {
        rotate(p - self.shift, (-self.steps).rem_euclid(4))
    }

    //房间的方格以四个角中坐标最小的那个点登记。
    pub fn tile(self, p: IVec3) -> IVec3 {
        self.point(p) + self.direction(IVec3::X + IVec3::Z).min(IVec3::ZERO)
    }

    //屋面轮廓和天窗仅保存水平位置。
    pub fn flat(self, p: IVec2) -> IVec2 {
        let q = self.point(IVec3::new(p.x, 0, p.y));
        IVec2::new(q.x, q.z)
    }

    //剖视方向随实体转动，底行标志保持不变。
    pub fn view(self, wall: WallView) -> WallView {
        let [x, z] = wall.normal;
        WallView::new(self.direction(IVec3::new(i32::from(x), 0, i32::from(z))), wall.base)
    }

    //旋转后重新按递增顺序登记端点，室内外仍由法线决定。
    pub fn wall(self, wall: &mut Wall) {
        let (a, b) = (self.point(wall.a), self.point(wall.b));
        wall.a = a.min(b);
        wall.b = a.max(b);
        wall.normal = self.direction(wall.normal);
    }

    //楼梯为半开区间，先转动最后一个实际占用格，再恢复上界。
    pub fn stairs(self, shape: &mut StairShape) {
        let corner = IVec3::X + IVec3::Z;
        let (a, b) = (self.point(shape.min), self.point(shape.max - corner));
        shape.min = a.min(b);
        shape.max = a.max(b) + corner;
        shape.facing = self.direction(shape.facing);
    }

    //坡向、独立挑檐和瓦片纹理与屋顶轮廓转过相同角度。
    pub fn roof(self, y: &mut i32, turns: &mut u8, cfg: &mut RoofConfig) {
        *y += self.shift.y;
        *turns = (i32::from(*turns) + self.steps).rem_euclid(4) as u8;
        cfg.rotate(self.steps);
    }

    //双扇门等偶数宽配件的锚点不在格心，按转向前后的占位边缘对齐。
    pub fn fixture(self, f: &mut BlueprintFixture, catalog: &crate::defs::ResourceCatalog) {
        f.local_pos = self.point(f.local_pos);
        if !self.rotates() { return; }
        let angle = (f.rotation_deg + self.steps * 90).rem_euclid(360);
        if let Some(spec) = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) {
            let (lo, hi) = spec.fixture_bounds(f.rotation_deg);
            let min = self.direction(lo).min(self.direction(hi - IVec3::ONE));
            f.local_pos += min - spec.fixture_bounds(angle).0;
        }
        f.rotation_deg = angle;
    }
}

impl Design {
    //构件参数、门窗遮住的原墙和手绘笔触一起移到目标位置。
    pub fn transform(&mut self, steps: i32, shift: IVec3) {
        let t = GridTransform::new(steps, shift);
        self.ground += shift.y;
        for (p, _) in &mut self.tiles { *p = t.tile(*p); }
        for w in &mut self.walls { t.wall(w); }
        for f in self.stairs.values_mut() { t.stairs(&mut f.shape); }
        for r in &mut self.roofs {
            t.roof(&mut r.y, &mut r.brush_turns, &mut r.cfg);
            for p in &mut r.cells { *p = t.flat(*p); }
            for (p, v) in &mut r.edits {
                *p = t.flat(*p);
                if let Some(v) = v { v.wall = t.view(v.wall); }
            }
            for (p, v) in &mut r.wall_edits {
                *p = t.point(*p);
                if let Some(v) = v { v.wall = t.view(v.wall); }
            }
        }
        for (p, v) in &mut self.portal_fill {
            *p = t.point(*p);
            v.wall = t.view(v.wall);
        }
        for (p, _) in &mut self.brush_edits { *p = t.point(*p); }
    }
}
