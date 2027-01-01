use glam::{IVec3, Vec3};

use super::{FeedPile, LivestockAnimal, PastureZone};
use crate::VoxelWorld;

//牲畜和地面饲料使用同一套栏内通路。
fn passable(terrain: &VoxelWorld, p: IVec3) -> bool {
    !terrain.pasture_barriers.contains(&p) && terrain.is_walkable(p.x, p.y, p.z)
}

impl FeedPile {
    //门关闭或饲料格被建筑占用时，供料盘点和进食都忽略该堆。
    pub(super) fn accessible(self, terrain: &VoxelWorld) -> bool {
        passable(terrain, self.cell)
    }

    //牲畜只能从同层的饲料格或正交邻格取食。
    pub(super) fn near(self, p: IVec3) -> bool {
        p.y == self.cell.y && (p.x - self.cell.x).abs() + (p.z - self.cell.z).abs() <= 1
    }
}

//牧羊人能绕到栏外，牲畜只能在本栏移动。零号区表示不可站立。
pub(super) struct FeedAreas {
    min: IVec3,
    width: usize,
    cells: Vec<u16>,
    portions: Vec<u32>,
}

impl PastureZone {
    //牧人和牲畜按同一列的实际地面确定落脚高度。
    pub(super) fn feed_surface(&self, terrain: &VoxelWorld, cell: IVec3) -> IVec3 {
        let ground = cell.with_y(self.center.y);
        if terrain.fixture_support_at(ground) { ground + IVec3::Y } else { ground }
    }
}

impl FeedAreas {
    //索引只在送料、交接和盘点时生成，按本次地形和饲料位置计算。
    pub(super) fn new(p: &PastureZone, terrain: &VoxelWorld) -> Self {
        let width = (p.max_xz[0] - p.min_xz[0] + 1) as usize;
        let height = (p.max_xz[1] - p.min_xz[1] + 1) as usize;
        let min = IVec3::new(p.min_xz[0], p.center.y, p.min_xz[1]);
        let mut map = Self { min, width, cells: vec![0; width * height], portions: vec![0] };
        //每列只登记一个通行面，抬高的畜舍地板和栏内地面按台阶净空连通。
        let mut pending = Vec::new();
        for z in 0..height {
            for x in 0..width {
                let start = p.feed_surface(terrain, min + IVec3::new(x as i32, 0, z as i32));
                let index = z * width + x;
                if map.cells[index] != 0 || !passable(terrain, start) { continue; }
                let id = map.portions.len() as u16;
                map.portions.push(0);
                map.cells[index] = id;
                pending.push(start);
                while let Some(cell) = pending.pop() {
                    for step in [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z] {
                        let adjacent = cell + step;
                        if !p.contains(adjacent) { continue; }
                        let index = map.index(adjacent);
                        if map.cells[index] != 0 { continue; }
                        let next = p.feed_surface(terrain, adjacent);
                        if !passable(terrain, next) || !crate::nav::topology::can_step_between(terrain, cell, next) { continue; }
                        map.cells[index] = id;
                        pending.push(next);
                    }
                }
            }
        }
        for &pile in &p.feed_piles { map.reserve(pile); }
        map
    }

    //传入的格子已由牧场边界检查确认在栏内。
    fn index(&self, cell: IVec3) -> usize {
        let d = cell - self.min;
        d.z as usize * self.width + d.x as usize
    }

    //在整栏的紧凑数组中查询区域编号。
    pub(super) fn area(&self, cell: IVec3) -> usize {
        usize::from(self.cells[self.index(cell)])
    }

    //同一区域还留有散料时，牧羊人先给其他区域送料。
    pub(super) fn supplied(&self, cell: IVec3) -> bool {
        self.portions[self.area(cell)] > 0
    }

    //不能把隔着关闭的门或围栏的另一侧算作同一投喂区域。
    pub(super) fn needs_bag(&self, p: &PastureZone, cell: IVec3, herd: &[LivestockAnimal], resources: &sh_assets::defs::ResourceCatalog) -> bool {
        let area = self.area(cell);
        area != 0 && self.portions[area] == 0 && herd.iter().any(|a| p.waiting_for_feed(a, resources)
            && self.area(Vec3::from_array(a.pos).floor().as_ivec3()) == area)
    }

    //同一片连通区域的已有散料和本次准备拆开的袋子只登记一次。
    pub(super) fn reserve(&mut self, pile: FeedPile) {
        let area = self.area(pile.cell);
        if area != 0 { self.portions[area] += u32::from(pile.servings); }
    }

    //按连通区域分别扣除已有的散料，余下缺口再折算为整袋。
    pub(super) fn bags(self, hungry: &[IVec3], servings: u8) -> u32 {
        let mut need = vec![0u32; self.portions.len()];
        for &cell in hungry { need[self.area(cell)] += 1; }
        need.into_iter().zip(self.portions).map(|(n, stock)| n.saturating_sub(stock).div_ceil(u32::from(servings))).sum()
    }
}

impl PastureZone {
    //空栏或全栏无料时无需检查地形，只有同时存在饥饿牲畜和散料才查通路。
    pub(crate) fn needs_delivery(&self, terrain: &VoxelWorld, herd: &[LivestockAnimal], resources: &sh_assets::defs::ResourceCatalog) -> bool {
        let mut areas = None;
        herd.iter().filter(|a| self.waiting_for_feed(a, resources)).any(|a| {
            self.feed_piles.is_empty() || !areas.get_or_insert_with(|| FeedAreas::new(self, terrain))
                .supplied(Vec3::from_array(a.pos).floor().as_ivec3())
        })
    }
}
