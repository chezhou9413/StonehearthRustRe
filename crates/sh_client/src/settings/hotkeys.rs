use sh_assets::i18n::{self as lang, ExpectText as _};
use super::GameSettings;
use crate::ui::{ManagementPanel, ToolMode};
use winit::keyboard::{KeyCode, ModifiersState};

//根据当前工具和选区分发设计器操作，放置家具也共用旋转键。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildKey {
    Tool(ToolMode),
    Fixtures(u8),
    Templates,
    Level(bool),
    Rotate(i32),
    Foundation(bool),
    Remove,
    Blocks(usize),
    CycleWall,
    DropWalls,
    Slope(usize),
}

//全局指令与设计器指令可以共用组合键，优先响应当前界面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Panel(ManagementPanel),
    Map(ToolMode),
    Alert,
    Walk,
    Designer(BuildKey),
}

//第一列是持久化标识。没有默认绑定的建筑按键留空，上下楼使用翻页键。
pub(crate) type Binding = (&'static str, &'static str, &'static str, Command);
use Command::*;
use BuildKey::*;

pub(crate) const WALK: Binding = ("walk", "client.walk.title", "F6", Walk);

pub(crate) const GLOBAL: &[Binding] = &[
    ("town", "client.settings.town_overview", "I", Panel(ManagementPanel::Town)),
    ("citizens", "client.settings.hearthlings", "C", Panel(ManagementPanel::Citizens)),
    ("build", "client.settings.build_menu", "B", Panel(ManagementPanel::Build)),
    ("furniture", "client.settings.place_furniture", "P", Panel(ManagementPanel::Furniture)),
    ("harvest", "client.settings.harvest", "H", Map(ToolMode::Harvest)),
    ("mine", "client.settings.mine_tunnel", "M", Map(ToolMode::MineTunnel)),
    ("stockpile", "client.settings.create_stockpile", "O", Map(ToolMode::Stockpile)),
    ("town_alert", "client.settings.town_alert", "R", Alert),
    WALK,
];

pub(crate) const BUILD: &[Binding] = &[
    ("build:visup", "client.settings.previous_floor", "PageUp", Designer(Level(true))),
    ("build:visdown", "client.settings.next_floor", "PageDown", Designer(Level(false))),
    ("build:rotate:left", "client.settings.rotate_left", ",", Designer(Rotate(1))),
    ("build:rotate:right", "client.settings.rotate_right", ".", Designer(Rotate(-1))),
    ("build:sink_template", "client.settings.lower_foundation", "Shift+,", Designer(Foundation(true))),
    ("build:raise_template", "client.settings.raise_foundation", "Shift+.", Designer(Foundation(false))),
    ("build:erase", "client.settings.remove_part", "", Designer(Remove)),
    ("build:decoration", "client.settings.decorations", "", Designer(Fixtures(3))),
    ("build:furniture", "client.settings.furniture", "", Designer(Fixtures(2))),
    ("build:door", "client.settings.doors", "", Designer(Fixtures(0))),
    ("build:window", "client.settings.windows", "", Designer(Fixtures(1))),
    ("build:templates", "client.settings.template_library", "", Designer(Templates)),
    ("build:pointer", "client.settings.pointer", "", Designer(Tool(ToolMode::Select))),
    ("build:room", "client.settings.room", "", Designer(Tool(ToolMode::BuildCustomRoom))),
    ("build:wall", "client.settings.freestanding_wall", "", Designer(Tool(ToolMode::BuildCustomWall))),
    ("build:splitwall", "client.settings.split_wall", "", Designer(Tool(ToolMode::BuildSplitWall))),
    ("build:roof", "client.settings.roof", "", Designer(Tool(ToolMode::BuildRoof))),
    ("build:blocks", "client.settings.free_blocks", "", Designer(Tool(ToolMode::BuildBlocks))),
    ("build:paint", "client.settings.paint", "", Designer(Tool(ToolMode::BuildPaint))),
    ("build:hole", "client.settings.cut_hole", "", Designer(Tool(ToolMode::BuildEraser))),
    ("build:stairs", "client.settings.stairs", "", Designer(Tool(ToolMode::BuildStairs))),
    ("build:road", "client.settings.road", "", Designer(Tool(ToolMode::BuildRoad))),
    ("build:floor", "client.settings.freestanding_floor", "", Designer(Tool(ToolMode::BuildCustomFloor))),
    ("build:blocksRadio", "client.settings.basic_blocks", "", Designer(Blocks(0))),
    ("build:roofRadio", "client.settings.roof_blocks", "", Designer(Blocks(1))),
    ("build:wallRadio", "client.settings.wall_blocks", "", Designer(Blocks(2))),
    ("build:wallRadioCycle", "client.settings.wall_block_orientation", "", Designer(CycleWall)),
    ("build:roofDropWalls", "client.settings.create_gable", "", Designer(DropWalls)),
    ("build:roofFront", "client.settings.front_roof_slope", "", Designer(Slope(0))),
    ("build:roofBack", "client.settings.back_roof_slope", "", Designer(Slope(1))),
    ("build:roofLeft", "client.settings.left_roof_slope", "", Designer(Slope(2))),
    ("build:roofRight", "client.settings.right_roof_slope", "", Designer(Slope(3))),
];

//录制与游戏指令共用物理键名。保留系统功能键和编辑器已有的撤销、重做。
pub(crate) fn combination(code: KeyCode, mods: ModifiersState) -> Option<String> {
    use KeyCode::*;
    if mods.super_key() || (mods.control_key() && !mods.alt_key() && matches!(code, KeyZ | KeyY)) {
        return None;
    }
    let key = match code {
        PageUp => "PageUp",
        PageDown => "PageDown",
        Comma => ",",
        Period => ".",
        F1 => "F1", F2 => "F2", F3 => "F3", F4 => "F4", F5 => "F5",
        F6 => "F6", F7 => "F7", F8 => "F8", F9 => "F9", F10 => "F10",
        Digit0 => "0", Digit1 => "1", Digit2 => "2", Digit3 => "3", Digit4 => "4",
        Digit5 => "5", Digit6 => "6", Digit7 => "7", Digit8 => "8", Digit9 => "9",
        _ => super::key_name_from_code(code)?,
    };
    let mut combo = String::new();
    if mods.control_key() { combo.push_str("Ctrl+"); }
    if mods.alt_key() { combo.push_str("Alt+"); }
    if mods.shift_key() { combo.push_str("Shift+"); }
    combo.push_str(key);
    Some(combo)
}

impl GameSettings {
    //空字符串表示玩家主动清除了默认键。
    pub(crate) fn binding(&self, row: Binding, alternate: bool) -> &str {
        if alternate {
            self.secondary_hotkeys.get(row.0).map_or("", String::as_str)
        } else {
            self.hotkeys.get(row.0).map_or(row.2, String::as_str)
        }
    }

    //设置界面和游戏内使用同一套组合键比较。
    pub(crate) fn matches_key(&self, row: Binding, combo: &str) -> bool {
        !combo.is_empty() && [false, true].into_iter().any(|alt| self.binding(row, alt).eq_ignore_ascii_case(combo))
    }

    //组合主键和备用键，保留清空两个键的状态。
    pub(crate) fn binding_text(&self, row: Binding) -> Option<String> {
        match (self.binding(row, false), self.binding(row, true)) {
            ("", "") => None,
            (key, "") | ("", key) => Some(key.to_owned()),
            (a, b) => Some(format!("{a} / {b}")),
        }
    }

    //按设计器指令查找当前按键。
    fn build_keys(&self, command: BuildKey) -> Option<String> {
        let row = *BUILD.iter().find(|row| row.3 == Designer(command)).expect_text("client.settings.building_control_shortcut_name");
        self.binding_text(row)
    }

    //悬停工具按钮时只显示已分配的按键。
    pub(crate) fn build_tip(&self, command: BuildKey) -> Option<String> {
        self.build_keys(command).map(|keys| lang::trf("client.settings.shortcut", &[format_args!("{keys}")]))
    }

    //放置预览与选区共用当前的旋转提示。
    pub(crate) fn rotation_hint(&self) -> String {
        let left = self.build_keys(Rotate(1));
        let right = self.build_keys(Rotate(-1));
        lang::trf("client.settings.rotate_left_right", &[format_args!("{}", left.as_deref().unwrap_or(lang::tr("client.settings.unbound"))),
                    format_args!("{}", right.as_deref().unwrap_or(lang::tr("client.settings.unbound")))])
    }
}
