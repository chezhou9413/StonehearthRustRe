mod appeal;
mod building;
mod widget;

pub use building::BuildingCut;
pub(crate) use widget::DOCK_WIDTH;
pub use widget::draw;

//建筑剖视依次切换完整外观、朝向镜头的敞开墙面和一格高的墙基。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BuildingVision {
    #[default]
    Normal,
    Xray,
    Flat,
}

//完整地下视图显示洞壁，平面地下视图仅保留可站立的洞底及其边缘。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum UndergroundMode {
    #[default]
    Full,
    Flat,
}

//同一处地形在一个时刻只采用一种显示方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TerrainMode {
    #[default]
    Normal,
    Slice(i32),
    Underground(UndergroundMode),
}

//地形按钮及键盘指令共享的局内视图状态。
#[derive(Default)]
pub struct TerrainVision {
    pub building: BuildingVision,
    pub mode: TerrainMode,
    last_underground: UndergroundMode,
    last_height: Option<i32>,
    mine_height_initialized: bool,
    pub appeal_enabled: bool,
    pub probe: appeal::AppealProbe,
}

impl TerrainVision {
    //定位地下邪根时打开空腔所在层，方便直接选择采集点或划定矿区。
    pub fn focus_root(&mut self, y: i32) {
        self.mode = TerrainMode::Slice(y + 3);
        self.last_height = Some(y + 3);
        self.mine_height_initialized = true;
    }

    //第一次划矿区时，以矿区底部所在五格层的顶点初始化切层高度。
    pub fn note_mining_zone(&mut self, min_y: i32, world_height: i32) {
        if self.mine_height_initialized {
            return;
        }
        self.mine_height_initialized = true;
        let height = (min_y.div_euclid(5) * 5 + 4).clamp(1, world_height - 1);
        self.last_height = Some(height);
        if matches!(self.mode, TerrainMode::Slice(_)) {
            self.mode = TerrainMode::Slice(height);
        }
    }

    //按原版按钮的顺序轮换建筑呈现方式。
    pub fn cycle_buildings(&mut self) {
        self.building = match self.building {
            BuildingVision::Normal => BuildingVision::Xray,
            BuildingVision::Xray => BuildingVision::Flat,
            BuildingVision::Flat => BuildingVision::Normal,
        };
    }

    //从上次查看的高度打开地层切面。
    pub fn toggle_slice(&mut self, world_height: i32) {
        self.mode = match self.mode {
            TerrainMode::Slice(_) => TerrainMode::Normal,
            _ => TerrainMode::Slice(self.last_height.unwrap_or(24).min(world_height - 1)),
        };
    }

    //粗调吸附至五格层的顶面，微调每次只移动一格。
    pub fn change_height(&mut self, up: bool, single: bool, world_height: i32) {
        let height = match self.mode {
            TerrainMode::Slice(height) => height,
            _ => self.last_height.unwrap_or(24).min(world_height - 1),
        };
        let remainder = (height + 1).rem_euclid(5);
        let delta = match (up, single, remainder) {
            (true, true, _) => 1,
            (false, true, _) => -1,
            (true, false, n) => 5 - n,
            (false, false, 0) => -5,
            (false, false, n) => -n,
        };
        let next = (height + delta).clamp(1, world_height - 1);
        self.mode = TerrainMode::Slice(next);
        self.last_height = Some(next);
    }

    //主按钮恢复上次选的地下模式，再点当前模式回到地面。
    pub fn toggle_underground(&mut self, choice: Option<UndergroundMode>) {
        let next = choice.unwrap_or(self.last_underground);
        self.mode = if matches!(self.mode, TerrainMode::Underground(current) if choice.is_none() || current == next)
        {
            TerrainMode::Normal
        } else {
            self.last_underground = next;
            TerrainMode::Underground(next)
        };
    }
}
