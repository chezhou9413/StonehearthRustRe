use glam::IVec3;
use ironvoxel::navigation::{AStar, Navigation, StepCosts, search_open};
use serde::{Deserialize, Serialize};

pub type Cell = u16;
pub const W: usize = 19;
pub const H: usize = 11;
pub const AREA: usize = W * H;

//井口、三处落点、矿藏、巡卫、守门人和宝箱。每次下井时按种子翻转矿道。
const PLAN: [&[u8; W]; H] = [
    b"###################",
    b"#...c#....g..#.i..#",
    b"#.1..#..i....#....#",
    b"#..2...#####...g..#",
    b"#E.3.#...g...###..#",
    b"#....###...c.#....#",
    b"##.###i....###..###",
    b"#..c.#..#.....s...#",
    b"#.g....##.i..#..V.#",
    b"#....#..c....#....#",
    b"###################",
];

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct Guard {
    pub at: Cell,
    pub hp: u32,
    pub boss: bool,
    pub alert: bool,
}

impl Guard {
    //守门人守住最后一间矿室。
    pub fn health(boss: bool) -> u32 {
        if boss { 94 } else { 38 }
    }
}

#[derive(Serialize, Deserialize)]
pub struct Mine {
    pub seed: u32,
    pub exit: Cell,
    pub guards: Vec<Guard>,
    pub copper: Vec<Cell>,
    pub iron: Vec<Cell>,
    pub vault: Option<Cell>,
}

//整个关卡使用一层可行走的地面，格子编号只在本张地图内有效。
pub fn point(at: Cell) -> IVec3 {
    IVec3::new((at as usize % W) as i32, 0, (at as usize / W) as i32)
}

//图外坐标不能绕到另一行。
fn index(p: IVec3) -> Option<Cell> {
    if p.y != 0 || !(0..W as i32).contains(&p.x) || !(0..H as i32).contains(&p.z) { return None; }
    Some((p.z * W as i32 + p.x) as Cell)
}

//正交步数也是近战、采掘和撤离的判定距离。
pub fn distance(a: Cell, b: Cell) -> u32 {
    (point(a) - point(b)).abs().element_sum() as u32
}

impl Mine {
    //只保存会变化的矿藏、敌人和箱子，地形从同一个布局复原。
    pub fn open(seed: u32) -> (Self, [Cell; 3]) {
        let mut mine = Self {
            seed, exit: 0, guards: vec![], copper: vec![], iron: vec![], vault: None,
        };
        let mut start = [0; 3];
        for at in 0..AREA as Cell {
            match mine.tile(at) {
                n @ b'1'..=b'3' => start[(n - b'1') as usize] = at,
                b'E' => mine.exit = at,
                b'V' => mine.vault = Some(at),
                b'g' | b's' => {
                    let boss = mine.tile(at) == b's';
                    mine.guards.push(Guard { at, boss, hp: Guard::health(boss), alert: false });
                }
                b'c' => mine.copper.push(at),
                b'i' => mine.iron.push(at),
                _ => {}
            }
        }
        (mine, start)
    }

    //平面翻转不改变矿道连通性。
    fn tile(&self, at: Cell) -> u8 {
        let mut x = at as usize % W;
        let mut z = at as usize / W;
        if self.seed & 1 == 1 { x = W - 1 - x; }
        if self.seed & 2 == 2 { z = H - 1 - z; }
        PLAN[z][x]
    }

    //岩壁不可挖穿，露出的矿脉挖掉后成为捷径。
    pub fn wall(&self, at: Cell) -> bool { self.tile(at) == b'#' }

    //实体和资源阻挡行进，编队内可以交错移动。
    pub fn solid(&self, at: Cell) -> bool {
        self.wall(at) || self.copper.contains(&at) || self.iron.contains(&at)
            || self.vault == Some(at) || self.guards.iter().any(|g| g.hp != 0 && g.at == at)
    }

    //远程攻击逐格核对遮挡，射线擦过墙角时检查两个轴。
    pub fn in_range(&self, a: Cell, b: Cell, range: u32) -> bool {
        if distance(a, b) > range { return false; }
        let mut pos = point(a);
        let delta = point(b) - pos;
        let step = delta.signum();
        let lengths = delta.abs();
        let (mut x, mut z) = (0, 0);
        let blocked = |p| index(p).is_none_or(|i| i != b && self.solid(i));
        while x < lengths.x || z < lengths.z {
            let cross = (2*x+1)*lengths.z - (2*z+1)*lengths.x;
            if cross == 0 && (blocked(pos + IVec3::X * step.x) || blocked(pos + IVec3::Z * step.z)) {
                return false;
            }
            if cross <= 0 { pos.x += step.x; x += 1; }
            if cross >= 0 { pos.z += step.z; z += 1; }
            if blocked(pos) { return false; }
        }
        true
    }

    //寻路至最接近指定目标的可达落点，同伴不占用同一个终点。
    pub fn route(&self, start: Cell, target: Cell, stop: u32, taken: &[Cell], search: &mut AStar) -> Option<Vec<Cell>> {
        let pursuing = self.guards.iter().any(|g| g.hp > 0 && g.at == start);
        let src = point(start);
        let dst = point(target);
        search.reset(self);
        let pad = IVec3::new(stop as i32, 0, stop as i32);
        let bounds = (dst - pad, dst + pad);
        search.visit(src, src, 0, bounds.0, bounds.1);
        let end = search_open(search, self, bounds, false, AREA, |_| None,
            |p,q| p.y == q.y && (p.x == q.x || p.z == q.z)
                && (!pursuing || index(q).is_some_and(|cell| !taken.contains(&cell))),
            |_, p| index(p).is_some_and(|i| !taken.contains(&i) && self.in_range(i, target, stop)))?;
        Some(search.path(src, end).into_iter().map(|p| index(p).unwrap()).collect())
    }
}

impl Navigation for Mine {
    //矿道只允许正交移动。
    fn rates(&self) -> StepCosts { StepCosts { straight: 1, diagonal: 2, step: 1, ladder: 1 } }
    //移动与战斗使用相同的阻挡数据。
    fn walk_costs(&self, p: IVec3) -> Option<(u8, u8)> {
        (!self.solid(index(p)?)).then_some((1, 2))
    }
    //本层没有竖井梯段。
    fn is_ladder(&self, _: i32, _: i32, _: i32) -> bool { false }
    //可行平面之上留出角色空间。
    fn is_blocked(&self, x: i32, y: i32, z: i32) -> bool {
        y <= 0 && self.walk_costs(IVec3::new(x, y, z)).is_none()
    }
}
