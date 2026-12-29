use crate::i18n as lang;
use std::collections::BTreeMap;
use glam::{IVec2, IVec3};
use serde::{Deserialize, Serialize};
use super::{BuildMaterial, BuildVoxelKind, WallView, stairs::StairShape};

//保留手工涂色和被配件遮住的原墙格。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DraftVoxel {
    pub structure: u32,
    pub color: [f32; 3],
    pub kind: BuildVoxelKind,
    pub mat: BuildMaterial,
    pub wall: WallView,
    pub brush: String,
}

//两间房共用墙段时，遮住的一侧仍保有自己的墙高和画刷。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WallSide {
    pub height: i32,
    pub brush: String,
    pub column: String,
}

//端点按坐标递增排列，都位于楼板上方第一格。公共墙的法线由所属房间指向邻室。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Wall {
    pub a: IVec3,
    pub b: IVec3,
    pub normal: IVec3,
    //剖视朝向与墙线的几何法线分开，避免改变门窗挂点和房间边界。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub view_normal: Option<IVec3>,
    pub owner: u32,
    pub peer: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub peer_side: Option<WallSide>,
    pub height: i32,
    pub brush: String,
    pub column: String,
    pub free: bool,
}

impl Wall {
    //较高一侧提供当前可见的结构，两间房分开时再恢复另一侧。
    pub fn join(&mut self, mut other: Self) {
        if other.height > self.height { std::mem::swap(self, &mut other); }
        self.peer = Some(other.owner);
        self.peer_side = Some(WallSide { height: other.height, brush: other.brush, column: other.column });
    }

    //两个房间的墙线端点相同，朝向相反。
    pub fn take_peer(&mut self) -> Option<Self> {
        let owner = self.peer.take()?;
        let side = self.peer_side.take();
        let mut other = Self { owner, normal: -self.normal, ..self.clone() };
        if let Some(side) = side {
            other.height = side.height;
            other.brush = side.brush;
            other.column = side.column;
        }
        Some(other)
    }

    //沿墙面水平方向的格子增量。
    pub fn step(&self) -> IVec3 {
        IVec3::new(self.normal.z.abs(), 0, self.normal.x.abs())
    }

    //端点之间的水平距离。
    pub fn length(&self) -> i32 { (self.b - self.a).element_sum() }

    //门窗开口和手工挖空处仍然属于原墙段。
    pub fn contains(&self, p: IVec3) -> bool {
        p.cmpge(self.a).all() && p.cmple(self.b + IVec3::Y * (self.height - 1)).all()
    }

    //公共墙可以从任意一侧随房间选中。
    pub fn belongs(&self, id: u32) -> bool { self.owner == id || self.peer == Some(id) }

    //取整段墙脚，包含两根柱。
    pub fn feet(&self) -> impl Iterator<Item = IVec3> + '_ {
        (0..=self.length()).map(|n| self.a + self.step() * n)
    }

    //位移后保留墙面的材质和高度。
    pub fn shifted(&self, d: IVec3) -> Self {
        Self { a: self.a + d, b: self.b + d, ..self.clone() }
    }
}

//楼梯尺寸与画刷留在草图中，模板和施工仍按最后的实体格计费。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flight {
    pub shape: StairShape,
    pub brush: String,
}

//屋顶的快捷样式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum RoofStyle {
    Peaked,
    #[default]
    Gable,
    Flat,
    Crenellated,
}

impl RoofStyle {
    pub const ALL: [Self; 4] = [Self::Peaked, Self::Gable, Self::Flat, Self::Crenellated];

    pub fn label(self) -> &'static str {
        match self {
            Self::Peaked => lang::tr("assets.building_template.four_hills_top"),
            Self::Gable => lang::tr("assets.building_template.top_double_slopes"),
            Self::Flat => lang::tr("assets.building_template.flattop"),
            Self::Crenellated => lang::tr("assets.building_template.top_roof"),
        }
    }
}

//屋面坡向、坡长、挑檐、限高和山墙起坡高度。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoofConfig {
    pub style: RoofStyle,
    pub slope_front: bool,
    pub slope_back: bool,
    pub slope_left: bool,
    pub slope_right: bool,
    pub slope: i32,
    //挑檐宽度依次为左、右、后、前，随整个建筑旋转。
    pub overhang: [i32; 4],
    pub max_height: i32,
    pub y_offset: i32,
    pub drop_walls: bool,
}

impl Default for RoofConfig {
    fn default() -> Self {
        Self {
            style: RoofStyle::Gable,
            slope_front: true,
            slope_back: true,
            slope_left: false,
            slope_right: false,
            slope: 1,
            overhang: [1; 4],
            max_height: 4,
            y_offset: 0,
            drop_walls: true,
        }
    }
}

impl RoofConfig {
    //默认向前后落坡，关闭所有坡面时不再生成山墙。
    pub fn apply_style(&mut self, style: RoofStyle) {
        let slopes = matches!(style, RoofStyle::Peaked | RoofStyle::Gable);
        self.style = style;
        self.slope_front = slopes;
        self.slope_back = slopes;
        self.slope_left = style == RoofStyle::Peaked;
        self.slope_right = style == RoofStyle::Peaked;
        if slopes && self.max_height == 0 { self.max_height = 4; self.drop_walls = true; }
        self.normalize();
    }

    //截平屋顶、关闭山墙时分别清除不再生效的高度。
    pub fn normalize(&mut self) {
        if !(self.slope_front || self.slope_back || self.slope_left || self.slope_right) {
            self.max_height = 0;
            if self.style != RoofStyle::Crenellated { self.style = RoofStyle::Flat; }
        }
        if self.max_height == 0 { self.drop_walls = false; }
        if !self.drop_walls { self.y_offset = 0; }
    }
}

//屋顶的原始轮廓不含挑檐。保留天窗及涂色，改变坡向时可据此重新生成瓦面。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RoofPlan {
    pub structure: u32,
    //原始画刷方向为零，旋转整座模板时累加四分之一圈。
    #[serde(default)]
    pub brush_turns: u8,
    pub cells: Vec<IVec2>,
    pub y: i32,
    pub cfg: RoofConfig,
    pub walls: String,
    pub columns: String,
    pub tiles: String,
    pub edits: Vec<(IVec2, Option<DraftVoxel>)>,
    pub wall_edits: Vec<(IVec3, Option<DraftVoxel>)>,
}

//施工按墙段计价，编辑按原来所属的房间、屋顶或独立构件操作。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Part {
    pub owner: u32,
    pub brush: String,
    pub column: String,
}

impl Part {
    //立柱有独立画刷，其他格使用构件主画刷。
    pub fn brush_for(&self, kind: BuildVoxelKind) -> &str {
        if kind == BuildVoxelKind::Column { &self.column } else { &self.brush }
    }
}

//坐标均相对蓝图原点。颜色和建材沿用施工体素，仅额外保存可编辑参数。
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Design {
    pub ground: i32,
    pub parts: BTreeMap<u32, Part>,
    pub tiles: Vec<(IVec3, u32)>,
    pub walls: Vec<Wall>,
    pub stairs: BTreeMap<u32, Flight>,
    pub roofs: Vec<RoofPlan>,
    pub portal_fill: Vec<(IVec3, DraftVoxel)>,
    pub brush_edits: Vec<(IVec3, String)>,
}

impl Design {
    //门窗和屋顶编辑中还保留未显示的方块，导入后也要能按原材质继续施工。
    pub fn valid_materials(&self, slots: usize) -> bool {
        self.portal_fill.iter().all(|(_, v)| v.mat.slot() < slots) && self.roofs.iter().all(|r| {
            r.edits.iter().filter_map(|(_, v)| v.as_ref())
                .chain(r.wall_edits.iter().filter_map(|(_, v)| v.as_ref()))
                .all(|v| v.mat.slot() < slots)
        })
    }
}
