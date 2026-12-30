use glam::IVec3;

use super::{BuildVoxelKind, WallView};

//自由方块共用方块色板，类别决定剖视时是否作为屋面或某个方向的墙面处理。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum BlockKind {
    #[default]
    Solid,
    Roof,
    Wall(IVec3),
}

impl BlockKind {
    //从北顺时针排列。沿负 Z 向北看时，右侧的正 X 是东。
    pub const WALL_NORMALS: [IVec3; 4] = [IVec3::NEG_Z, IVec3::X, IVec3::Z, IVec3::NEG_X];

    //原版图纸的四个墙块编号与编辑器共用朝向顺序。
    pub(super) fn from_preset(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::Solid),
            1 => Some(Self::Roof),
            2..=5 => Some(Self::Wall(Self::WALL_NORMALS[code as usize - 2])),
            _ => None,
        }
    }

    //从已存入草图或工地的格子还原方块类别。
    pub fn from_voxel(kind: BuildVoxelKind, wall: WallView) -> Option<Self> {
        match kind {
            BuildVoxelKind::Block => Some(Self::Solid),
            BuildVoxelKind::Roof => Some(Self::Roof),
            BuildVoxelKind::Wall => {
                let [x, z] = wall.normal;
                let normal = IVec3::new(x.into(), 0, z.into());
                (normal.length_squared() == 1).then_some(Self::Wall(normal))
            }
            _ => None,
        }
    }

    //模板、手绘和改图都写入相同的施工类型与墙面方向。
    pub fn voxel(self, base: bool) -> (BuildVoxelKind, WallView) {
        match self {
            Self::Solid => (BuildVoxelKind::Block, WallView::default()),
            Self::Roof => (BuildVoxelKind::Roof, WallView::default()),
            Self::Wall(normal) => (BuildVoxelKind::Wall, WallView::new(normal, base)),
        }
    }
}
