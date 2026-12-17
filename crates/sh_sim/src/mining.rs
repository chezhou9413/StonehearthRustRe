use std::collections::HashMap;

use glam::{IVec2, IVec3, Vec3};

use crate::voxel_world::{NAV_BUILT_SOLID, NAV_TERRAIN_SOLID, VoxelMaterial, VoxelWorld};

// 矿区内单个待挖掘体素方块
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MiningCell {
    pub cell: IVec3,
    pub done: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reserved_by: Option<u32>,
}

// 原版石炉挖掘区域（支持 4×4 隧道平层挖掘与自定义高度深矿区，维护外露边界索引）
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
    pub(crate) pending: HashMap<IVec3, usize>,
    #[serde(skip)]
    pub(crate) frontier_slots: Vec<usize>,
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
    //只拷贝开挖状态和预约，矿区的反向索引在地图就绪后重建。
    pub(crate) fn snapshot(&self) -> Self {
        Self {
            owner: self.owner, id: self.id, min: self.min, max: self.max, is_tunnel: self.is_tunnel, paused: self.paused,
            cells: self.cells.clone(), exposed_indices: Vec::new(),
            pending: HashMap::new(), frontier_slots: Vec::new(),
        }
    }

    //返回尚未完成的格子数。
    pub fn remaining_count(&self) -> usize {
        self.pending.len()
    }

    pub fn center_world(&self) -> Vec3 {
        Vec3::new(
            (self.min.x + self.max.x + 1) as f32 * 0.5,
            (self.min.y + self.max.y + 1) as f32 * 0.5,
            (self.min.z + self.max.z + 1) as f32 * 0.5,
        )
    }

    //创建、读档和裁剪矿区时重建索引，日常挖掘只更新六邻域。
    pub fn refresh_frontier(&mut self, terrain: &VoxelWorld) {
        self.pending.clear();
        self.exposed_indices.clear();
        self.frontier_slots.clear();
        self.frontier_slots.resize(self.cells.len(), usize::MAX);
        for (i, mc) in self.cells.iter_mut().enumerate() {
            if mc.done { continue; }
            if !can_dig(terrain, mc.cell) || self.pending.contains_key(&mc.cell) {
                mc.done = true;
                mc.reserved_by = None;
                continue;
            }
            self.pending.insert(mc.cell, i);
            if SIDES.iter().any(|&d| {
                let p = mc.cell + d;
                terrain.in_bounds(p.x, p.y, p.z) && !terrain.get(p.x, p.y, p.z).is_solid()
            }) {
                self.frontier_slots[i] = self.exposed_indices.len();
                self.exposed_indices.push(i);
            }
        }
    }

    //交换移除已完成格，更新被移动格的反向下标。相邻矿区也能收到开挖通知。
    pub(crate) fn on_cell_mined(&mut self, cell: IVec3) {
        if let Some(i) = self.pending.remove(&cell) {
            self.cells[i].done = true;
            self.cells[i].reserved_by = None;
            let slot = std::mem::replace(&mut self.frontier_slots[i], usize::MAX);
            if slot != usize::MAX {
                self.exposed_indices.swap_remove(slot);
                if let Some(&moved) = self.exposed_indices.get(slot) {
                    self.frontier_slots[moved] = slot;
                }
            }
        }
        for d in SIDES {
            if let Some(&i) = self.pending.get(&(cell + d)) && self.frontier_slots[i] == usize::MAX {
                self.frontier_slots[i] = self.exposed_indices.len();
                self.exposed_indices.push(i);
            }
        }
    }
}

const SIDES: [IVec3; 6] = [IVec3::X, IVec3::NEG_X, IVec3::Y, IVec3::NEG_Y, IVec3::Z, IVec3::NEG_Z];

// 玩家手动放置的独立木梯（对照 start_menu build_ladder，支持 MAX_LENGTH=40 与工人逐节拆除）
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

//仅允许四向水平邻柱站位（上 4 下 1），要求有脚下支撑且不隔地形或建筑实心块透挖。
pub fn mining_stand_goals(terrain: &VoxelWorld, target: IVec3) -> Vec<IVec3> {
    let mut goals = Vec::new();
    if !can_dig(terrain, target) { return goals; }
    const HORIZ: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
    let bottom_clear = !is_solid_obstacle(terrain, target - IVec3::Y);
    for dy in [-1, 0, 1, -2, -3, -4] {
        //从坑沿向下挖时，目标正上方必须留出工具落点。
        if dy == 1 && is_solid_obstacle(terrain, target + IVec3::Y) {
            continue;
        }
        for (dx, dz) in HORIZ {
            let g = target + IVec3::new(dx, dy, dz);
            if !terrain.is_walkable(g.x, g.y, g.z) || !has_mining_support(terrain, g) {
                continue;
            }
            //向上触及要求目标侧面或底面无阻挡，且站位上方到目标高度之间无实心隔断。
            if dy < 0 {
                let side_clear = !is_solid_obstacle(terrain, IVec3::new(target.x + dx, target.y, target.z + dz));
                if !side_clear && !bottom_clear {
                    continue;
                }
                let mut blocked = false;
                for cy in (g.y + 1)..target.y {
                    if is_solid_obstacle(terrain, IVec3::new(g.x, cy, g.z)) {
                        blocked = true;
                        break;
                    }
                }
                if blocked {
                    continue;
                }
            }
            goals.push(g);
        }
    }
    goals
}
