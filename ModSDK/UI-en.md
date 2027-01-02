# Client UI API

Original Chinese document: [UI.md](UI.md)

To insert controls into the existing interface, replace menus, add tabs, adjust themes, or take over panels, see [Interface definitions](Interface-en.md). The [Builder's handbook](examples/town_notes/data/ui.json) demonstrates a data package without a DLL.

The `panel` in the [gunner source code](gunner/src/lib.rs) shows the equipped main-hand weapon, attack parameters, shooting record and focus state. `order` handles manual casting and the automatic tactics toggle on the authoritative side. UI is only drawn on the client. For API parameters, see [gameplay queries](Gameplay-en.md) and the [combat API](Combat-en.md).

## Registering windows

Declare the two records below in this package's native Def array. The corresponding methods must be bound through the DLL entry point.

```json
[
  {"id":"my_pack:dashboard","target":"ui","method":"dashboard","label":"工坊记录","panel":"window"},
  {"id":"my_pack:sign","target":"action","method":"sign","label":"提交计划","remote":true}
]
```

| panel | Where it's shown |
| --- | --- |
| `inline` | Referenced by the interface definition's `renderer`; draws directly in a tab's or window's content area; requires API level 12 |
| `event` | Subscribes to panel toggles and control clicks specified by `subject`; separate multiple targets with vertical bars; requires API level 12 |
| `scene` | Full-screen scene opened from "Mod Panel"; takes over the screen and map input while the town continues to simulate |
| `window` | A separate window toggled from "Mod panels"; can be dragged, resized and scrolled |
| `panel` | A collapsible section inside "Mod panels" |
| `hud` | A movable, always-visible area during the game |
| `workshop` | An associated window that appears when the workshop is open; `subject` is the job alias |
| `citizen` | An associated window that appears when character details are open; `actor` is the hearthling ID, `subject` is the job alias |
| `hostile` | Opens when an enemy visible to this town is selected; `actor` is the enemy ID; `subject` is omitted |
| `building` | Opens when a building in this town is selected; `actor` is the building ID; `subject` is omitted |
| `furniture` | Opens when installed furniture in this town is selected; `actor` is the furniture ID; `subject` is the furniture URI |
| `object` | Opens when a physical item on the ground in this town, or installed furniture with a physical item ID, is selected; `actor` is the item ID; `subject` is the item URI |

`workshop` and `citizen` can add `subject` filters in Def, for example `gunner:jobs:gunner`. Separate multiple jobs with `|`, for example `stonehearth:jobs:carpenter|stonehearth:jobs:mason`; the window is only created on a match. One method can also serve multiple windows through multiple Defs. If you only need fixed buttons, enter the `panel` group name, `label`, and `description` directly on `action`.

API 13 can set `visibility` for standalone windows, scenes, and associated windows. If omitted or set to `auto`, standalone windows and scenes open manually from the menu, and associated windows follow character details, workshops, or selected objects. Setting `manual` also provides a "Mod Panel" toggle for associated windows. Setting `hidden` excludes it from the menu; open it using this package's `UI_OPEN` or `open` in the interface definition. Both manual methods retain context and permission filtering: the window only appears after switching to a matching object, and closing the window turns off the toggle. For example, the inspector provides a button in character details to avoid automatically opening a popup when a character card is opened.

## Drawing and input

Each draw calls `send(op, key, label, n)`. Rust constants are in the [API source](sh_mod_api/src/lib.rs), and C constants are in the [header](include/sh_mod.h); C constants have an `SH_` prefix. Numeric return values are `i64`; invalid parameters return `INVALID`. Text that isn't needed can be passed as an empty string. Controls are redrawn every frame with the same local keys; control state is kept separate by panel, player, hearthling ID, job identifier and local key.

| op | key | label | n | Return value |
| --- | --- | --- | --- | --- |
| `UI_LABEL`, `UI_HEADING` | | Text | | 1 |
| `UI_COLOR` | | Text | 0xRRGGBBAA | 1 |
| `UI_BUTTON` | Control key | Button text | 0 enabled, non-zero disabled | 1 when clicked |
| `UI_CHECKBOX`, `UI_SECTION` | Control key | Text | Initial boolean value | Current on/off value |
| `UI_SLIDER` | Control key | Text | Positive integer upper bound; lower bound is 0 | Current value |
| `UI_INPUT` | Control key | Input hint | | 1 when edited |
| `UI_COMBO` | Control key | Non-empty options separated by newlines | Initial option index, starting from 0 | Current index; clamped to the valid range if the options get shorter |
| `UI_RESET` | Control key | | | Clears the local value of an input box, toggle, section, slider or dropdown; the next draw re-initializes it |
| `UI_PROGRESS` | | Text on the bar | Per-mille value from 0 to 1000 | 1 |
| `UI_SEPARATOR`, `UI_SPACE` | | | Spacing in points | 1 |
| `UI_IMAGE`, `UI_ICON_BUTTON` | Icon button key | VFS path of a mounted image | Side length of the square | Images return 1; buttons return the click state |
| `UI_TOOLTIP` | | Hover tooltip | | Bound to the previous control |
| `UI_OPEN` | Local name of a window in this package | | Non-zero opens, 0 closes | 1 |
| `UI_CAN_ACTION` | Local action name | | | 1 if the current player can submit |
| `UI_ACTION` | Local action name | Text to send | Integer to send | 1 if it entered this submit queue |
| `UI_MAP_PICK` | Local action name | `point`, `area` or `route` | Integer to send | 1 if picking started being requested |
| `GET`, `QUERY` | Counter key or query name | Optional item key | | Read-only result |

- Component panels first use `select_entity` to select the entity corresponding to `actor`, then use `COMP_HAS`, `COMP_GET` and `read_string(":component/组件名/字段名")` to read data. See `panel` in the [gunner panel](gunner/src/lib.rs) and [component queries](Components-en.md). To change state, hand the operation to the simulation side through `UI_ACTION`.
- [Automatic assignment](Automation-en.md) uses `AUTO_PRIORITY` to query weights, `AUTO_WAIT` to query remaining cooldown steps, and `AUTO_STATUS` to get the current conditions. The last one may scan supplies and stations, so it's best to query it on demand after the player expands the details. `work_automatic` can tell automatic and manual tasks apart.
- Use `WORK_STATUS` to tell apart missing materials, blocked paths, no station and occupied stations. Workbenches are sorted by entity ID. Pass IDs to the server; list indexes are only used for drawing. Recheck the selected ID when the set of stations changes.
- Use `SELECT`, `SELECT_NTH` and `FIELD` to read objects, and call `CAN_WORK` to check whether work can start. `send(UI_COMBO, "style", "粗加工\n精加工", 0)` returns the selected item. Call `UI_RESET` if the selection needs resetting.
- Use `read_string("@name")` to get the contents of this window's `name` input box. Use `read_string("memo")` to get this package's synced persistent text. From C, first call `read` with an empty buffer and capacity 0 to get the length, then provide a large enough buffer to copy the bytes.
- `args[0]` gives the available width. `owner` is the local player. `flags & UI_REMOTE` means a client. Only call host APIs inside the current draw callback; control state stays on the local machine. Values that should be kept across saves should be written by operation callbacks.
- Only submit `UI_ACTION` when a control is clicked. The host sends it after the callback succeeds. The action name is the local ID of an `action` in the same package, for example `sign`. Text is at most 4096 UTF-8 bytes, and the integer is limited to the positive and negative 2^53 range that can be converted losslessly to double precision.
- Single-player and the host can submit by default; clients need `remote: true`. The authoritative side writes the sender into `owner`, the text into `subject` and the number into `input`. Authors must still check target ownership, parameters, costs and operation frequency. Counters, text and components are committed by the authoritative side and then synced. Don't put commands that directly change the world inside UI draw functions.
- Exposed menus and tab bars can be rearranged using [JSON patches](Interface-en.md). To change rendering logic that has not been exposed, use [source patches](SourcePatches-en.md).

## 3D viewports

Each client displays one `scene` at a time. Clicking Back in the top-left corner or using the game's back key only closes the view; it does not automatically change squad or world state. Use `UI_OPEN` to switch to other scenes of the same mod. Requests to pick a point on the town map temporarily switch back to the main map and restore the scene after picking. When returning to town or settling results is needed, the mod submits player commands.

API level 9 supports `Call::scene(key, focus, width, yaw, pitch, aspect, &blocks)` in visible windows. The parameters are, in order, the control key, world focus, orthographic width, horizontal angle, downward angle, aspect ratio, and `SceneBox` array. Angles are in radians. Blocks specify a center, full side length, RGB, and a non-zero picking ID. Parts with the same ID are highlighted together. Right-drag to rotate; double right-click to reset the view.

The return value is the clicked ID, the negative of the hovered ID, 0 for empty space, or `INVALID` for invalid parameters. The downward angle ranges from 0.05 to 1.55, width from 0.1 to 10000, and aspect ratio from 0.5 to 4; submit 1 to 65536 blocks at a time. The C API uses the borrowed `ShSceneView` pointer as the integer parameter of `SH_UI_SCENE`; the text parameters are the control key and an empty string. The array only needs to remain valid during the current call.

`UI_BUTTONS` arranges up to 63 buttons in a row, with labels separated by newlines, and wraps automatically when space is insufficient. The low bits of the integer parameter indicate, in order, whether each button is disabled. Clicking returns a one-based index; if nothing is clicked, it returns 0. World operations must still be sent to the simulation through `UI_ACTION`.

## Map picking

When the button is clicked, call `f.send(UI_MAP_PICK, "set_route", "route", party)` once. The action name must be an `action` in this package, and clients need `remote` permission. In single-point mode, left-clicking submits. Rectangle mode picks two opposite corners in turn, returned in click order. Route mode uses left-click to add 2 to 64 points, Backspace to undo, and Enter to submit. Right-click or Esc cancels. The preview and unsubmitted points are only kept on the local machine.

On the authoritative side, `action` uses `f.subject.read()` to read JSON like `[{"cell":[10,5,12]},{"cell":[16,5,18]}]`; coordinates are one cell above the terrain hit, and the original integer is in `input`. Patrol operations can pass this text to [PATROL_ROUTE](Patrol-en.md). If you handle areas yourself, check boundaries, range, ownership and costs based on `owner`. A client-side preview doesn't mean authorization.
