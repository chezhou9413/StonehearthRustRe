# Original interface and mod extensions

Original Chinese document: [Interface.md](Interface.md)

The [seven embedded locations and map preview in API 13](API13-en.md#queries-embedded-ui-and-placement) retain `inline` and allow multiple extensions at the same time. Panel controls and events can still use the API 12 described below.

Copy the [town_notes](examples/town_notes) directory into the game's `mods` directory and enable "Builder's handbook" in Mod Manager. Open "Place" and the handbook entry appears after ladders. Hearthling details have a construction page, and Carpenter workshops have a materials preparation page. Selecting a building in this town also opens the same handbook. This example does not require a DLL.

## Registration

Add the top-level field `"ui_defs": "file(data/ui.json)"` to the mod's `manifest.json` and declare a dependency on `sh_core`. Interface files contain optional `panels`, `patches`, and `theme`. The game reads each package in enabled order, first registering windows and then applying patches in array order. Reload content in Mod Manager after making changes. When referencing anchors added by another package, declare the dependency in the manifest.

See the [core interface definition](../assets/core/data/ui.json) for the base game's default layout and native button identifiers. The following fragment can be placed directly in the `data/ui.json` of a package named `my_pack`.

```json
{
  "panels": [{
    "id": "my_pack:guide",
    "title": "建造笔记",
    "style": {"size":[420,290],"position":[60,90],"spacing":8},
    "widgets": [
      {"id":"intro","type":"heading","title":"开工前"},
      {"id":"route","type":"label","title":"给材料和工匠留出通道。"}
    ]
  }],
  "patches": [
    {
      "target": "stonehearth:ui:menu:place",
      "operation": "insert_after",
      "anchor": "build_ladder",
      "widget": {
        "id": "my_pack:guide_button",
        "icon": "stonehearth/ui/game/start_menu/images/build.png",
        "tooltip": "建造笔记",
        "open": "my_pack:guide"
      }
    },
    {
      "target": "stonehearth:ui:menu:place",
      "operation": "move_before",
      "id": "build_fence",
      "anchor": "build_ladder"
    }
  ]
}
```

## Panels and context

All targets in the table below are prefixed with `stonehearth:ui:`. A control's `subject` string array can filter by full job or item identifier. Omitting the array matches everything.

| Target | Extension location | actor and subject |
| --- | --- | --- |
| `menu:root`, `menu:place`, `menu:harvest`, `menu:zone`, `menu:crafter`, `menu:fight` | Bottom bar and five groups of submenus | 0, empty string |
| `citizen` | Hearthling details tab bar | Hearthling ID, job alias |
| `workshop` | Workshop tab bar | Job index, job alias |
| `town` | Town tab bar | 0, empty string |
| `unit`, `furniture` | Selection panel buttons for Hearthlings and installed furniture | Entity ID, job or furniture identifier |
| `building`, `hostile`, `object` | Selection panel buttons for this town's buildings, visible enemies, and this town's ground items | Entity ID; ground items also have an item identifier |
| `stockpile`, `filling` | Storage areas, containers, loading panels | Area or furniture ID; furniture also has an item identifier |
| `farm`, `pasture` | Farm and pasture management | Area ID, empty string |
| `build`, `placement`, `citizens` | Building design, furniture catalog, Hearthling list | 0, empty string |

Menus and tab bars can directly modify existing entries. Selection panels provide an extension button area, and extension buttons appear before built-in commands. Storage, loading, farming and herding, building design, furniture catalog, and Hearthling list support complete takeover. Individual internally rendered pixels and private controls do not have separate identifiers. Older associated windows such as `panel: "citizen"` and `panel: "workshop"` continue to be handled according to the [UI API](UI-en.md).

## Patches

| operation | Other fields | Behavior |
| --- | --- | --- |
| `append` | `widget` | Insert at the end of the target's control list |
| `insert_before`, `insert_after` | `anchor`, `widget` | Locate by control ID in the same panel |
| `move_before`, `move_after` | `id`, `anchor` | Move existing entries |
| `hide` | `anchor` | Remove from the list; native shortcuts remain active |
| `update` | `anchor` and optional `title`, `icon`, `width` | Retain original behavior and change appearance |
| `replace` | `anchor`, `widget` | Replace content and behavior; omitting the new ID retains the old anchor |
| `add_tab` | `tab` | Append tabs, which can contain `widgets` and `renderer` |
| `style` | `style` | Override the current style by property |
| `replace_panel` | `title`, `widgets` or `renderer`, optional `style` | Retain native opening conditions and closing behavior, and use custom content |

All patches must specify `target`. IDs for new windows, inserted controls, and tabs must include this package's namespace. Control IDs inside windows and tabs can be local names. Loading errors are reported if an anchor does not exist, an ID is duplicated, the same panel is taken over more than once, an unknown callback is referenced, or an icon cannot be found. Menus are modified button by button and cannot be taken over entirely.

## Controls and styles

- `button` is the default type. Menus and selection panels require `icon`. Use `title` or `tooltip` to specify a name; `i18n(my_pack:key)` is supported. Choose only one behavior: `open` opens this package's window or scene, `action` calls this package's operation, and `command` reuses native commands from the core menu.
- When clicked, `action` sends `text` and `value` to the host. The default text is empty, and the default number is the current context's actor. Clients can only use operations that explicitly allow `remote`. Handlers must verify the player, target, and cost.
- `label`, `heading`, `separator`, `image`, and `inline` display body text, headings, separators, images, and embedded callbacks respectively. Images specify a VFS path with `icon`. Choosing `type: "tab"` allows inserting a tab before or after any native tab. Native page numbers are only declared by the core package.
- `style.size` and `style.position` are window dimensions and initial coordinates, in UI logical points. Custom windows and takeover windows support both. Town and loading windows also support these two fields; Hearthling details support an initial position. Windows that the player has manually dragged retain the player's position.
- `style.spacing` adjusts spacing for menus or custom controls. `font_size`, `text_color`, `background`, and `border` control the headings and backgrounds of extension content areas or submenus. Colors are RGBA arrays from 0 to 255. A bottom bar button's `width` changes its arrangement and hit area.
- The global `theme`'s `frame` and `title_bar` specify a common nine-slice window skin; `title_color` and `title_size` set the title color and font size. Panels such as workshops that use a separate full background image retain job-specific artwork.

## Embedding dynamic controls

Declare `min_api: 12` in the manifest's `native`, and bind the following methods at the DLL entry point. See the [UI API](UI-en.md) for the declaration files.

```json
[
  {"id":"my_pack:draw_magic","target":"ui","method":"draw_magic","panel":"inline","label":"魔法属性"},
  {"id":"my_pack:watch","target":"ui","method":"watch","panel":"event","label":"界面通知","subject":"stonehearth:ui:citizen|stonehearth:ui:workshop"}
]
```

Place this record in the interface definition's `patches` array. Drawing callbacks use existing commands such as `UI_LABEL`, `UI_BUTTON`, `UI_PROGRESS`, and `UI_ACTION` to draw in the body of the current page.

```json
{
  "target": "stonehearth:ui:citizen",
  "operation": "add_tab",
  "tab": {"id":"my_pack:magic","title":"魔法属性","renderer":"my_pack:draw_magic"}
}
```

Event callbacks check the `UI_PANEL_OPENED`, `UI_PANEL_CLOSED`, and `UI_WIDGET_CLICKED` bits in `flags`; clients additionally have `UI_REMOTE`. For toggle events, `Call.subject` is the panel ID; for click events, it is `面板ID#控件ID`. When the same panel switches actor, the original instance is closed before the new instance opens. Notifications cover registered panels, menu buttons, tabs, and declarative buttons; event callbacks only provide context and logging capabilities. To change game state, use a button or an embedded callback to submit an operation from this package.
