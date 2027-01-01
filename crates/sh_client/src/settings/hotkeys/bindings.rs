use super::{BUILD, Binding, Command::*, GLOBAL, Hold, ManagementPanel, ToolMode};

pub(crate) const SYSTEM: &[Binding] = &[
    ("back", "ui.settings.keys.back", "Escape", Back),
    ("feedback", "ui.feedback.quick", "F8", Feedback),
    ("log", "ui.settings.view_log", "F11", Log),
    ("profiler", "ui.settings.profiler", "Ctrl+F11", Profiler),
    ("developer", "ui.settings.developer_mode_label", "F12", Developer),
];

pub(crate) const TIME: &[Binding] = &[
    ("pause", "ui.menu.pause", "1", Speed(0)),
    ("speed_1", "ui.menu.normal_speed", "2", Speed(1)),
    ("speed_2", "ui.menu.double_speed", "3", Speed(2)),
    ("speed_4", "ui.menu.speed", "4", Speed(4)),
];

pub(crate) const CAMERA: &[Binding] = &[
    ("camera:forward", "ui.settings.keys.forward", "W", Held(Hold::Forward)),
    ("camera:back", "ui.settings.keys.backward", "S", Held(Hold::Back)),
    ("camera:left", "ui.settings.keys.left", "A", Held(Hold::Left)),
    ("camera:right", "ui.settings.keys.right", "D", Held(Hold::Right)),
    ("camera:turn_left", "ui.settings.keys.turn_left", "Q", Held(Hold::TurnLeft)),
    ("camera:turn_right", "ui.settings.keys.turn_right", "E", Held(Hold::TurnRight)),
    ("camera:up", "ui.settings.keys.up", "Shift+W", Held(Hold::LookUp)),
    ("camera:down", "ui.settings.keys.down", "Shift+S", Held(Hold::LookDown)),
    ("camera:drag", "ui.settings.keys.drag", "Space", Held(Hold::Drag)),
    ("camera:center", "ui.settings.keys.center", "G", Center),
    ("camera:in", "ui.settings.keys.zoom_in", "=", Zoom(1)),
    ("camera:out", "ui.settings.keys.zoom_out", "-", Zoom(-1)),
    ("camera:buildings", "ui.settings.toggle_building_view", "V", BuildingView),
    ("camera:underground", "ui.settings.toggle_underground_view", "X", Underground),
    ("camera:slice", "ui.settings.toggle_slice_view", "\\", Slice),
    ("height:down", "ui.settings.keys.lower", "[", Height(false, false)),
    ("height:up", "ui.settings.keys.raise", "]", Height(true, false)),
    ("height:down_one", "ui.settings.keys.lower_one", "Ctrl+[", Height(false, true)),
    ("height:up_one", "ui.settings.keys.raise_one", "Ctrl+]", Height(true, true)),
];

pub(crate) const MAP: &[Binding] = &[
    ("party_1", "ui.menu.red_party", "7", Panel(ManagementPanel::Party(0))),
    ("party_2", "ui.menu.blue_party", "8", Panel(ManagementPanel::Party(1))),
    ("party_3", "ui.menu.green_party", "9", Panel(ManagementPanel::Party(2))),
    ("party_4", "ui.menu.purple_party", "0", Panel(ManagementPanel::Party(3))),
    ("attack_1", "ui.hud.attack_red", "Shift+7", AttackSelected(0)),
    ("attack_2", "ui.hud.attack_blue", "Shift+8", AttackSelected(1)),
    ("attack_3", "ui.hud.attack_green", "Shift+9", AttackSelected(2)),
    ("attack_4", "ui.hud.attack_purple", "Shift+0", AttackSelected(3)),
    ("attack_group", "ui.settings.keys.attack_group", "ShiftLeft", Held(Hold::AttackGroup)),
    ("loot", "ui.menu.loot_items", "Shift+L", Map(ToolMode::LootItem)),
    ("custom_mine", "ui.settings.custom_mining", "N", Map(ToolMode::MineCustom)),
    ("ladder", "ui.menu.build_ladder", "L", Map(ToolMode::BuildLadder)),
    ("place", "ui.menu.place_item", "K", Panel(ManagementPanel::Furniture)),
    ("farm", "ui.menu.farm", "F", Map(ToolMode::Farm)),
    ("trap", "ui.menu.trapping_grounds", "T", Map(ToolMode::ZoneTrapping)),
    ("pasture", "ui.menu.pasture", "", Map(ToolMode::ZonePasture)),
    ("cancel_task", "ui.menu.cancel_tasks", "", Map(ToolMode::Cancel)),
    ("clear_items", "ui.menu.clear_items", "", Map(ToolMode::ClearItem)),
    ("forage", "ui.menu.forage", "", Map(ToolMode::Forage)),
    ("hunt", "ui.menu.hunt", "Ctrl+Shift+H", Map(ToolMode::Hunt)),
    ("clear_node", "ui.settings.keys.clear_node", "Delete", ClearNode),
    ("move_selected", "ui.settings.keys.move_selected", "Shift+M", MoveSelected),
    ("pack_selected", "ui.settings.keys.pack_selected", "Shift+U", PackSelected),
    ("uproot", "ui.dock.uproot", "", Map(ToolMode::Uproot)),
    ("pack_golem", "ui.settings.keys.pack_golem", "U", PackGolem),
    ("picker:undo", "ui.settings.keys.picker_undo", "Backspace", PickerUndo),
    ("picker:finish", "ui.settings.keys.picker_finish", "Enter", PickerFinish),
    ("mine:width", "ui.settings.keys.mine_width", "ShiftLeft", Held(Hold::MineWidth)),
    ("mine:depth", "ui.settings.keys.mine_depth", "AltLeft", Held(Hold::MineDepth)),
    ("mine:subtract", "ui.settings.keys.subtract", "ControlLeft", Held(Hold::SubtractMine)),
    ("build:multi", "ui.settings.keys.multi", "ShiftLeft", Held(Hold::MultiSelect)),
];

pub(crate) const WALKING: &[Binding] = &[
    ("walk:forward", "ui.settings.keys.walk_forward", "W", Held(Hold::Forward)),
    ("walk:back", "ui.settings.keys.walk_back", "S", Held(Hold::Back)),
    ("walk:left", "ui.settings.keys.left", "A", Held(Hold::Left)),
    ("walk:right", "ui.settings.keys.right", "D", Held(Hold::Right)),
    ("walk:turn_left", "ui.settings.keys.turn_left", "ArrowLeft", Held(Hold::TurnLeft)),
    ("walk:turn_right", "ui.settings.keys.turn_right", "ArrowRight", Held(Hold::TurnRight)),
    ("walk:up", "ui.settings.keys.up", "ArrowUp", Held(Hold::LookUp)),
    ("walk:down", "ui.settings.keys.down", "ArrowDown", Held(Hold::LookDown)),
    ("walk:sprint", "ui.settings.keys.sprint", "ShiftLeft", Held(Hold::Sprint)),
    ("walk:jump", "ui.settings.keys.jump", "Space", Jump),
    ("walk:use", "ui.settings.keys.use", "E", Interact),
    ("walk:ask", "ui.settings.keys.ask", "Q", Ask),
    ("walk:pat", "ui.settings.keys.pat", "F", Pat),
    ("walk:ride_view", "client.walk.ride_view", "V", RideView),
    ("walk:drake_attack", "client.walk.drake_attack", "R", DrakeAttack),
];

//设置、冲突检测和配置补全共用这份顺序。
pub(crate) const GROUPS: &[(&str, &[Binding])] = &[
    ("ui.settings.general", GLOBAL),
    ("ui.settings.keys.time", TIME),
    ("ui.settings.keys.camera", CAMERA),
    ("ui.settings.keys.map", MAP),
    ("client.walk.title", WALKING),
    ("ui.settings.building_designer", BUILD),
    ("ui.settings.keys.system", SYSTEM),
];

//没有填写备用键时沿用原有的方向键、数字小键盘和左右修饰键。
pub(crate) fn default_secondary(id: &str) -> &'static str {
    match id {
        "camera:forward" => "ArrowUp",
        "camera:back" => "ArrowDown",
        "camera:left" => "ArrowLeft",
        "camera:right" => "ArrowRight",
        "camera:turn_left" => "Shift+ArrowLeft",
        "camera:turn_right" => "Shift+ArrowRight",
        "camera:up" => "Shift+ArrowUp",
        "camera:down" => "Shift+ArrowDown",
        "camera:center" => "Home",
        "camera:in" => "NumpadAdd",
        "camera:out" => "NumpadSubtract",
        "walk:sprint" | "mine:width" | "build:multi" | "attack_group" => "ShiftRight",
        "mine:depth" => "AltRight",
        "mine:subtract" => "ControlRight",
        "chat" | "picker:finish" => "NumpadEnter",
        _ => "",
    }
}
