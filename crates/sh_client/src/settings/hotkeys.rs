use sh_assets::i18n::{self as lang, ExpectText as _};
use super::GameSettings;
use crate::ui::{ManagementPanel, StartSubMenu, ToolMode};
use winit::keyboard::{KeyCode, ModifiersState};
mod bindings;
pub(crate) use bindings::*;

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
    Undo,
    Redo,
    DeleteFixture,
    Search,
}

//持续操作只在按键或修饰键变化时重新匹配。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Hold {
    Forward, Back, Left, Right, TurnLeft, TurnRight, LookUp, LookDown,
    Drag, Sprint, MineWidth, MineDepth, SubtractMine, MultiSelect, AttackGroup,
}

//全局指令与设计器指令可以共用组合键，优先响应当前界面。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Panel(ManagementPanel),
    Map(ToolMode),
    Menu(StartSubMenu),
    Speed(u8),
    Height(bool, bool),
    BuildingView,
    Underground,
    Slice,
    Center,
    Zoom(i8),
    Held(Hold),
    Chat,
    Back,
    Log,
    Feedback,
    Profiler,
    Developer,
    Jump,
    Interact,
    Ask,
    Pat,
    RideView,
    DrakeAttack,
    MoveSelected,
    AttackSelected(u8),
    PackSelected,
    PackGolem,
    ClearNode,
    PickerUndo,
    PickerFinish,
    Alert,
    Walk,
    Designer(BuildKey),
}

//第一列是持久化标识。没有默认绑定的建筑按键留空，上下楼使用翻页键。
pub(crate) type Binding = (&'static str, &'static str, &'static str, Command);
use Command::*;
use BuildKey::*;

pub(crate) const WALK: Binding = ("walk", "client.walk.title", "F6", Walk);
pub(crate) const COMPENDIUM: Binding = ("compendium", "ui.compendium.title", "J", Panel(ManagementPanel::Compendium));

pub(crate) const GLOBAL: &[Binding] = &[
    ("town", "client.settings.town_overview", "I", Panel(ManagementPanel::Town)),
    ("citizens", "client.settings.hearthlings", "C", Panel(ManagementPanel::Citizens)),
    COMPENDIUM,
    ("build", "client.settings.build_menu", "B", Panel(ManagementPanel::Build)),
    ("furniture", "client.settings.place_furniture", "P", Panel(ManagementPanel::Furniture)),
    ("harvest", "client.settings.harvest", "H", Map(ToolMode::Harvest)),
    ("mine", "client.settings.mine_tunnel", "M", Map(ToolMode::MineTunnel)),
    ("stockpile", "client.settings.create_stockpile", "O", Map(ToolMode::Stockpile)),
    ("town_alert", "client.settings.town_alert", "R", Alert),
    ("bulletins", "ui.menu.bulletins", "Shift+1", Menu(StartSubMenu::Bulletins)),
    ("harvest_menu", "ui.menu.harvest_mine", "Shift+H", Menu(StartSubMenu::Harvest)),
    ("zones", "ui.menu.zones", "Z", Menu(StartSubMenu::Zone)),
    ("place_menu", "ui.menu.place", "", Menu(StartSubMenu::Place)),
    ("workshops", "ui.menu.workshops", "", Menu(StartSubMenu::Crafter)),
    ("fight", "ui.menu.fight_defend", "", Menu(StartSubMenu::Fight)),
    ("multiplayer", "ui.menu.multiplayer", "", Panel(ManagementPanel::Multiplayer)),
    ("chat", "ui.settings.keys.chat", "Enter", Chat),
    WALK,
];

pub(crate) const BUILD: &[Binding] = &[
    ("build:undo", "ui.settings.keys.undo", "Ctrl+Z", Designer(Undo)),
    ("build:redo", "ui.settings.keys.redo", "Ctrl+Y", Designer(Redo)),
    ("build:delete", "ui.settings.keys.delete_fixture", "Delete", Designer(DeleteFixture)),
    ("build:search", "ui.settings.keys.search", "Ctrl+F", Designer(Search)),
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

//修饰键单击在松开时录制，组合键使用主键按下时的修饰状态。
pub(crate) fn modifier(code: KeyCode) -> bool {
    use KeyCode::*;
    matches!(code, ControlLeft | ControlRight | ShiftLeft | ShiftRight | AltLeft | AltRight | SuperLeft | SuperRight)
}

//保存物理键名，字母、主键盘数字和标点使用键帽文字，其他键保留完整名称。
pub(crate) fn combination(code: KeyCode, mods: ModifiersState) -> String {
    use KeyCode::*;
    let mut combo = String::new();
    if !modifier(code) {
        if mods.control_key() { combo.push_str("Ctrl+"); }
        if mods.alt_key() { combo.push_str("Alt+"); }
        if mods.shift_key() { combo.push_str("Shift+"); }
        if mods.super_key() { combo.push_str("Super+"); }
    }
    let name;
    let key = match code {
        Comma => ",", Period => ".", Minus => "-", Equal => "=", Semicolon => ";",
        Backquote => "`", Quote => "'", BracketLeft => "[", BracketRight => "]",
        Backslash => "\\", Slash => "/",
        _ => {
            name = format!("{code:?}");
            name.strip_prefix("Key").or_else(|| name.strip_prefix("Digit")).unwrap_or(&name)
        }
    };
    combo.push_str(key);
    combo
}

//全部角色共用保存格式，漫步输入只在进入第一人称后生效。
pub(crate) fn bindings() -> impl Iterator<Item = Binding> {
    GROUPS.iter().flat_map(|(_, rows)| rows.iter().copied())
}

//同一物理键可以同时担当不同场景的修饰键。
pub(crate) type PressedKeys = std::collections::HashMap<KeyCode, Vec<Hold>>;

//保持动作由实际按住的键决定，松开其中一个备用键不打断另一个键。
pub(crate) fn held(keys: &PressedKeys, action: Hold) -> bool {
    keys.values().any(|actions| actions.contains(&action))
}

impl GameSettings {
    //在输入事件到达时解析持续操作，切换修饰键也立即更新已按住的方向。
    pub(crate) fn held_actions(&self, code: KeyCode, mods: ModifiersState, walk: bool) -> Vec<Hold> {
        let rows = if walk { WALKING } else { CAMERA };
        let combo = combination(code, mods);
        let find = |key: &str| rows.iter().chain(if walk { &[][..] } else { MAP })
            .filter_map(|&row| match row.3 {
                Held(action) if self.matches_key(row, key) => Some(action),
                _ => None,
            }).collect::<Vec<_>>();
        let actions = find(&combo);
        if actions.is_empty() && (walk || mods == ModifiersState::SHIFT) && !mods.is_empty() && !modifier(code) {
            return find(&combination(code, ModifiersState::empty()));
        }
        actions
    }

    //提示栏优先显示主键，主键清空后展示备用键。
    pub(crate) fn key_label(&self, row: Binding) -> &str {
        let primary = self.binding(row, false);
        if primary.is_empty() { self.binding(row, true) } else { primary }
    }

    //查找指定操作的当前绑定，供菜单和视角提示使用。
    pub(crate) fn command_label(&self, rows: &[Binding], command: Command) -> &str {
        rows.iter().find(|r| r.3 == command).map_or("", |&row| self.key_label(row))
    }

    //需要直接把按键写进操作说明时，显式标明未绑定的动作。
    pub(crate) fn shown_key(&self, rows: &[Binding], command: Command) -> &str {
        let key = self.command_label(rows, command);
        if key.is_empty() { lang::tr("ui.settings.unbound") } else { key }
    }

    //空字符串表示玩家主动清除了默认键。
    pub(crate) fn binding(&self, row: Binding, alternate: bool) -> &str {
        if alternate {
            self.secondary_hotkeys.get(row.0).map_or_else(|| default_secondary(row.0), String::as_str)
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
