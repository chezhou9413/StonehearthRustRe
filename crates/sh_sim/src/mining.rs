mod faces;
mod zones;

use glam::{IVec2, IVec3, Vec3};
use ironvoxel::CHUNK_SIZE;
use crate::pathfinder::FastMap;

use crate::voxel_world::{NAV_BUILT_SOLID, NAV_TERRAIN_SOLID, VoxelMaterial, VoxelWorld};

// 矿区内单个待挖掘体素方块
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MiningCell {
    pub cell: IVec3,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
}

//矿道和自定义选框共用矿区，派工只查看外露的待挖方块。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct MiningZone {
    #[serde(default)]
    pub owner: u8,
    pub id: u32,
    pub min: IVec3,
    pub max: IVec3,
    pub is_tunnel: bool,
    pub paused: bool,
    pub cells: Vec<MiningCell>,
    #[serde(skip)]
    pub exposed_indices: Vec<usize>,
    #[serde(skip)]
    index: FastMap<IVec3, usize>,
    //每行按 X 轴压成位图，剖面和轮廓共用，预约不改变形状。
    #[serde(skip)]
    pub pending_chunks: FastMap<IVec3, Box<[u16; CHUNK_SIZE * CHUNK_SIZE]>>,
    #[serde(skip)]
    remaining: usize,
    #[serde(skip)]
    pub(crate) frontier_slots: Vec<usize>,
    #[serde(skip)]
    pub(crate) active: crate::pathfinder::FastMap<IVec2, usize>,
    #[serde(skip)]
    faces: faces::WorkFaces,
}

//派工索引可由矿格重建，不参与网络变化判断。
impl PartialEq for MiningZone {
    //比较可持久化的区域范围、挖掘进度和预约。
    fn eq(&self, other: &Self) -> bool {
        self.owner == other.owner && self.id == other.id && self.min == other.min && self.max == other.max
            && self.is_tunnel == other.is_tunnel && self.paused == other.paused && self.cells == other.cells
    }
}

impl MiningZone {
    //已划出的矿区按完整水平范围计算工位。
    pub(crate) fn worker_limit(&self, rules: &sh_assets::vanilla::construction::ConstructionRules) -> usize {
        Self::face_limit(self.max - self.min + IVec3::ONE, rules)
    }

    //每根承重列允许一人作业。核心包不设人数上限，模组可以指定正数限额。
    fn face_limit(size: IVec3, rules: &sh_assets::vanilla::construction::ConstructionRules) -> usize {
        let columns = size.x as usize * size.z as usize;
        if rules.miners_per_zone == 0 { columns } else { columns.min(rules.miners_per_zone) }
    }

    //只拷贝开挖状态和预约，矿区的反向索引在地图就绪后重建。
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            owner: self.owner, id: self.id, min: self.min, max: self.max, is_tunnel: self.is_tunnel, paused: self.paused,
            cells: self.cells.clone(), exposed_indices: Vec::new(),
            index: Default::default(), pending_chunks: Default::default(), remaining: 0,
            frontier_slots: Vec::new(), active: Default::default(), faces: Default::default(),
        }
    }

    //返回尚未完成的格子数。
    pub fn remaining_count(&self) -> usize {
        self.remaining
    }

    //在途和已到位的矿工都占用工作许可。
    pub fn miners(&self) -> usize {
        self.active.len()
    }

    //保留已挖位置的索引，回填时可直接恢复该格，不再创建重叠矿区。
    pub fn pending_at(&self, cell: IVec3) -> Option<usize> {
        self.index.get(&cell).copied().filter(|&i| !self.cells[i].done)
    }

    //矿区提示和定位共用实际选区中心。
    pub fn center_world(&self) -> Vec3 {
        Vec3::new(
            (self.min.x + self.max.x + 1) as f32 * 0.5,
            (self.min.y + self.max.y + 1) as f32 * 0.5,
            (self.min.z + self.max.z + 1) as f32 * 0.5,
        )
    }

    //创建、读档和裁剪矿区时重建索引，日常挖掘只更新六邻域。
    pub fn refresh_frontier(&mut self, terrain: &VoxelWorld) {
        self.index.clear();
        self.pending_chunks.clear();
        self.remaining = 0;
        self.exposed_indices.clear();
        self.frontier_slots.clear();
        self.active.clear();
        self.faces = Default::default();
        self.frontier_slots.resize(self.cells.len(), usize::MAX);
        for (i, mc) in self.cells.iter_mut().enumerate() {
            if self.index.contains_key(&mc.cell) {
                mc.done = true;
                mc.reserved_by = None;
                continue;
            }
            self.index.insert(mc.cell, i);
            if mc.done || !can_dig(terrain, mc.cell) {
                mc.done = true;
                mc.reserved_by = None;
                continue;
            }
            self.remaining += 1;
            set_pending_bit(&mut self.pending_chunks, mc.cell, true);
            if mc.reserved_by.is_some() { self.active.insert(IVec2::new(mc.cell.x, mc.cell.z), i); }
            if SIDES.iter().any(|&d| {
                let p = mc.cell + d;
                terrain.in_bounds(p.x, p.y, p.z) && !terrain.get(p.x, p.y, p.z).is_solid()
            }) {
                self.frontier_slots[i] = self.exposed_indices.len();
                self.exposed_indices.push(i);
            }
        }
    }

    //按水平坐标查询承重列，不随矿工人数重复遍历。
    pub(crate) fn column_free(&self, cell: IVec3) -> bool {
        !self.active.contains_key(&IVec2::new(cell.x, cell.z))
    }

    //预约以格为单位保存，整列互斥只在当前矿区内生效。
    pub(crate) fn reserve(&mut self, idx: usize, cid: u32) -> IVec3 {
        self.cells[idx].reserved_by = Some(cid);
        let p = self.cells[idx].cell;
        self.active.insert(IVec2::new(p.x, p.z), idx);
        self.faces.invalidate();
        self.cells[idx].cell
    }

    //中断和开挖都会归还整列的工作许可。
    pub(crate) fn release(&mut self, idx: usize) {
        self.cells[idx].reserved_by = None;
        let p = self.cells[idx].cell;
        let column = IVec2::new(p.x, p.z);
        if self.active.get(&column) == Some(&idx) { self.active.remove(&column); }
        self.faces.invalidate();
    }

    //交换移除封闭或已挖完的格子，同时更新被移动格的反向下标。
    fn expose(&mut self, i: usize, visible: bool) {
        let slot = self.frontier_slots[i];
        if visible && slot == usize::MAX {
            self.frontier_slots[i] = self.exposed_indices.len();
            self.exposed_indices.push(i);
        } else if !visible && slot != usize::MAX {
            self.frontier_slots[i] = usize::MAX;
            self.exposed_indices.swap_remove(slot);
            if let Some(&moved) = self.exposed_indices.get(slot) { self.frontier_slots[moved] = slot; }
        }
    }

    //矿工、地基与地卜师都可能改变相邻矿区的工作面，只有回填才需要重看六个面。
    pub(crate) fn terrain_changed(&mut self, terrain: &VoxelWorld, cell: IVec3, mat: VoxelMaterial) {
        self.faces.invalidate();
        let exposed = |p: IVec3| SIDES.iter().any(|d| {
            let q = p + *d;
            terrain.in_bounds(q.x, q.y, q.z) && !terrain.get(q.x, q.y, q.z).is_solid()
        });
        if let Some(&i) = self.index.get(&cell) {
            let dig = mat.is_solid() && mat != VoxelMaterial::Bedrock;
            if self.cells[i].done == dig {
                self.cells[i].done = !dig;
                set_pending_bit(&mut self.pending_chunks, cell, dig);
                self.faces.set_pending(i, cell, dig);
                if dig { self.remaining += 1; }
                else {
                    self.remaining -= 1;
                    self.release(i);
                }
                self.expose(i, dig && exposed(cell));
            }
        }
        for d in SIDES {
            let p = cell + d;
            if let Some(i) = self.pending_at(p) { self.expose(i, !mat.is_solid() || exposed(p)); }
        }
    }
}

//回填和开挖只改所在分块的一行，挖空的分块在合并轮廓时跳过。
fn set_pending_bit(chunks: &mut FastMap<IVec3, Box<[u16; CHUNK_SIZE * CHUNK_SIZE]>>, cell: IVec3, pending: bool) {
    let side = CHUNK_SIZE as i32;
    let p = cell % side;
    let rows = chunks.entry(cell / side).or_insert_with(|| Box::new([0; CHUNK_SIZE * CHUNK_SIZE]));
    let row = &mut rows[(p.y * side + p.z) as usize];
    if pending { *row |= 1 << p.x; } else { *row &= !(1 << p.x); }
}

const SIDES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

//玩家指定位置、由工人逐节搭建和拆除的木梯。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct StandaloneLadder {
    pub id: u32,
    pub owner: u8,
    pub built: Vec<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
    pub base: IVec3,
    pub height: i32,
    pub normal_xz: IVec2,
    //只跟踪开工后在矿区内新架设的木梯，既有木梯不随矿区消失。
    #[serde(default)]
    pub mining_zone: Option<u32>,
    #[serde(default)]
    pub teardown: bool,
}

//被捕动物脱离自由寻路，留在猎夹中等待捕兽者收取。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrappedAnimal {
    pub id: u32,
    pub kind: crate::CritterKind,
    pub caught_at: f32,
}

//单个猎场位置保留布设者的职业加成和本轮收获。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrapperTrap {
    pub cell: IVec3,
    pub armed: bool,
    pub caught: Option<TrappedAnimal>,
    pub enhanced: bool,
}

//狩猎区的布设和巡查交替进行。
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct TrappingZone {
    #[serde(default)]
    pub owner: u8,
    pub id: u32,
    pub min_xz: IVec2,
    pub max_xz: IVec2,
    pub target: Option<crate::TrapTarget>,
    pub floor_y: i32,
    pub rocky: bool,
    pub surveyed: bool,
    pub(crate) spawn_hours: f32,
    pub pending_trap: Option<IVec3>,
    pub trap_timer: f32,
    pub armed_traps: u8,
    #[serde(default)]
    pub traps: Vec<TrapperTrap>,
}

impl TrappingZone {
    //猎场只占划区时所在的楼层。
    pub(crate) fn contains(&self, cell: IVec3) -> bool {
        cell.y == self.floor_y && cell.x >= self.min_xz.x && cell.x <= self.max_xz.x
            && cell.z >= self.min_xz.y && cell.z <= self.max_xz.y
    }

    //勘察和选址沿用划区时的平面，挖穿中心格不能把整片猎场移到地下。
    pub fn center_world(&self) -> Vec3 {
        let cx = (self.min_xz.x + self.max_xz.x) / 2;
        let cz = (self.min_xz.y + self.max_xz.y) / 2;
        Vec3::new(cx as f32 + 0.5, self.floor_y as f32, cz as f32 + 0.5)
    }
}

//地基、矿区选框与现场开挖统一排除地图外、不可挖和已经清空的格子。
pub(crate) fn can_dig(terrain: &VoxelWorld, p: IVec3) -> bool {
    if p.y <= 0 || !terrain.in_bounds(p.x, p.y, p.z) { return false; }
    let mat = terrain.get(p.x, p.y, p.z);
    mat.is_solid() && mat != VoxelMaterial::Bedrock
}

//判断格子是否被实体地形、建成建筑或世界边界阻挡。
#[inline]
fn is_solid_obstacle(terrain: &VoxelWorld, cell: IVec3) -> bool {
    (terrain.nav_flags(cell.x, cell.y, cell.z) & (NAV_TERRAIN_SOLID | NAV_BUILT_SOLID)) != 0
}

//判断站位是否具备实体地面、支架或梯子支撑，排除深水漂浮格。
#[inline]
fn has_mining_support(terrain: &VoxelWorld, cell: IVec3) -> bool {
    terrain.is_ladder(cell.x, cell.y, cell.z)
        || terrain.is_solid_support(cell.x, cell.y - 1, cell.z)
}

//按从上到下的顺序收集选框内仍能开挖的格子。
pub fn collect_mining_cells(terrain: &VoxelWorld, min: IVec3, max: IVec3) -> Vec<MiningCell> {
    let mut cells = Vec::new();
    let max_x = terrain.size_x() - 2;
    let max_y = terrain.size_y() - 2;
    let max_z = terrain.size_z() - 2;
    for y in (min.y.max(1)..=max.y.min(max_y)).rev() {
        for z in min.z.max(1)..=max.z.min(max_z) {
            for x in min.x.max(1)..=max.x.min(max_x) {
                if can_dig(terrain, IVec3::new(x, y, z)) {
                    cells.push(MiningCell {
                        cell: IVec3::new(x, y, z),
                        done: false,
                        reserved_by: None,
                    });
                }
            }
        }
    }
    cells
}

pub(crate) const MINE_SIDES: [IVec3; 4] = [IVec3::X, IVec3::NEG_X, IVec3::Z, IVec3::NEG_Z];

impl crate::GameWorld {
    //矿区、地基和原地连挖使用相同的挥镐高度与水平邻柱。
    pub(crate) fn mine_heights(&self) -> std::ops::RangeInclusive<i32> {
        let rules = self.resources.construction_rules();
        let h = self.terrain.size_y();
        -rules.mine_reach_down.min(h)..=rules.mine_reach_up.min(h)
    }

    //检查当前工位时直接判定，避免为每次挥镐建立整张候选列表。
    pub(crate) fn can_mine_from(&self, target: IVec3, stand: IVec3) -> bool {
        let d = target - stand;
        d.x.abs() + d.z.abs() == 1 && self.mine_heights().contains(&d.y)
            && can_dig(&self.terrain, target) && self.terrain.is_walkable(stand.x, stand.y, stand.z)
            && has_mining_support(&self.terrain, stand) && clear_swing(&self.terrain, target, stand)
    }

    //四侧必须有脚下支撑且不隔地形或建筑实心块透挖。
    pub(crate) fn mining_stand_goals(&self, target: IVec3) -> Vec<IVec3> {
        if !can_dig(&self.terrain, target) { return Vec::new(); }
        self.mine_heights().flat_map(|dy| MINE_SIDES.map(|side| target + side - IVec3::Y * dy))
            .filter(|&g| self.terrain.is_walkable(g.x, g.y, g.z) && has_mining_support(&self.terrain, g)
                && clear_swing(&self.terrain, target, g)).collect()
    }
}

//现有落脚点和计划搭设的地基站板使用相同的挥镐净空。
pub(crate) fn clear_swing(terrain: &VoxelWorld, target: IVec3, stand: IVec3) -> bool {
    if stand.y > target.y { return !is_solid_obstacle(terrain, target + IVec3::Y); }
    if stand.y == target.y { return true; }
    (!is_solid_obstacle(terrain, stand.with_y(target.y)) || !is_solid_obstacle(terrain, target - IVec3::Y))
        && (stand.y + 1..target.y).all(|y| !is_solid_obstacle(terrain, stand.with_y(y)))
}
