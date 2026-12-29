# 原版界面与模组扩展

[接口 13 的七个内嵌位置和地图预览](API13.md#查询嵌入-ui-与放置)沿用 `inline`，可同时接入多个扩展。面板控件与事件仍可使用下文的接口 12。

把 [town_notes](examples/town_notes) 目录复制到游戏的 `mods` 目录，在模组管理器启用「施工手册」。打开「放置」，梯子后面会出现手册入口。居民详情有施工页，木匠工坊有备料页。选中本城建筑也能打开同一本手册。这个示例不需要 DLL。

## 注册

在模组的 `manifest.json` 增加顶层字段 `"ui_defs": "file(data/ui.json)"` 并声明依赖 `sh_core`。界面文件包含可选的 `panels`、`patches`、`theme`。游戏按启用顺序读取每个包，先登记窗口，再按数组顺序应用补丁。调整后在模组管理器重新加载内容。引用其他包添加的锚点时，在清单声明依赖。

本体的默认布局和原生按钮标识见 [核心界面定义](../assets/core/data/ui.json)。下面的片段可直接放入名字为 `my_pack` 的包的 `data/ui.json`。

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

## 面板和上下文

下表所有目标都加 `stonehearth:ui:` 前缀。控件的 `subject` 字符串数组可按职业或物品完整标识筛选。省略数组表示全部匹配。

| 目标 | 扩展位置 | actor 和 subject |
| --- | --- | --- |
| `menu:root`、`menu:place`、`menu:harvest`、`menu:zone`、`menu:crafter`、`menu:fight` | 底栏及五组子菜单 | 0，空串 |
| `citizen` | 居民详情标签栏 | 居民编号，职业别名 |
| `workshop` | 工坊标签栏 | 职业索引，职业别名 |
| `town` | 城镇标签栏 | 0，空串 |
| `unit`、`furniture` | 居民和已安装家具的选中框按钮 | 实体编号，职业或家具标识 |
| `building`、`hostile`、`object` | 本城建筑、可见敌人、本城地面物品的选中框按钮 | 实体编号，地面物品另有物品标识 |
| `stockpile`、`filling` | 仓储区、容器、装填面板 | 区域或家具编号，家具另有物品标识 |
| `farm`、`pasture` | 农田与牧场管理 | 区域编号，空串 |
| `build`、`placement`、`citizens` | 建筑设计、家具目录、居民列表 | 0，空串 |

菜单和标签栏可以直接修改现有条目。选中框提供扩展按钮区，扩展按钮排在内置指令前面。仓储、装填、农牧、建筑设计、家具目录、居民列表支持整体接管。内部绘制的每个像素和私有控件没有独立标识。旧的 `panel: "citizen"`、`panel: "workshop"` 等关联窗口继续按 [UI API](UI.md) 处理。

## 补丁

| operation | 其他字段 | 行为 |
| --- | --- | --- |
| `append` | `widget` | 在目标的控件列表末尾插入 |
| `insert_before`、`insert_after` | `anchor`、`widget` | 以同面板控件 ID 定位 |
| `move_before`、`move_after` | `id`、`anchor` | 移动已有条目 |
| `hide` | `anchor` | 从列表移除，原生快捷键保持有效 |
| `update` | `anchor` 和可选的 `title`、`icon`、`width` | 保留原有行为，修改外观 |
| `replace` | `anchor`、`widget` | 替换内容和行为，省略新 ID 会保留旧锚点 |
| `add_tab` | `tab` | 追加标签页，可以包含 `widgets` 和 `renderer` |
| `style` | `style` | 按属性覆盖当前样式 |
| `replace_panel` | `title`、`widgets` 或 `renderer`，可选 `style` | 保留原生开启条件和关闭行为，改用自定义内容 |

所有补丁都要填 `target`。新窗口、插入的控件与标签页 ID 必须带本包命名空间。窗口内部和标签页内部的控件 ID 可以是局部名称。锚点不存在、ID 重复、同一面板重复接管、指向未知回调或找不到图标时会报告加载错误。菜单按按钮修改，不能整体接管。

## 控件与样式

- `button` 是默认类型。菜单和选中框需要 `icon`。用 `title` 或 `tooltip` 指定名称，支持 `i18n(my_pack:key)`。只选一种行为，`open` 打开本包窗口或场景，`action` 调用本包操作，`command` 复用核心菜单的原生指令。
- `action` 点击后向房主发送 `text` 和 `value`。默认文本为空，默认数值是当前上下文的 actor。客机只能使用显式允许 `remote` 的操作。处理器须核验玩家、目标和费用。
- `label`、`heading`、`separator`、`image`、`inline` 分别显示正文、标题、分隔线、图片和嵌入式回调。图片用 `icon` 指定 VFS 路径。选择 `type: "tab"` 时可把标签页插入任意原生标签之前或之后。原生页码只由核心包声明。
- `style.size` 和 `style.position` 是窗口宽高及初始坐标，使用界面逻辑点。自定义窗口和接管窗口支持两者。城镇、装填窗口也支持这两个字段，居民详情支持初始位置。已手动拖动的窗口沿用玩家位置。
- `style.spacing` 调整菜单或自定义控件间距。`font_size`、`text_color`、`background`、`border` 控制扩展内容区或子菜单标题及底色。颜色为 0 至 255 的 RGBA 数组。底栏按钮的 `width` 会改变排列和命中区域。
- 全局 `theme` 的 `frame` 和 `title_bar` 指定通用九宫格窗口皮肤，`title_color` 和 `title_size` 设置标题颜色和字号。工坊等使用独立整张背景图的面板保留职业专属美术。

## 嵌入动态控件

在清单的 `native` 中声明 `min_api: 12`，在 DLL 入口绑定以下方法。声明文件见 [UI API](UI.md)。

```json
[
  {"id":"my_pack:draw_magic","target":"ui","method":"draw_magic","panel":"inline","label":"魔法属性"},
  {"id":"my_pack:watch","target":"ui","method":"watch","panel":"event","label":"界面通知","subject":"stonehearth:ui:citizen|stonehearth:ui:workshop"}
]
```

将这条记录放入界面定义的 `patches` 数组。绘制回调用既有的 `UI_LABEL`、`UI_BUTTON`、`UI_PROGRESS`、`UI_ACTION` 等指令，在当前页正文绘制。

```json
{
  "target": "stonehearth:ui:citizen",
  "operation": "add_tab",
  "tab": {"id":"my_pack:magic","title":"魔法属性","renderer":"my_pack:draw_magic"}
}
```

事件回调检查 `flags` 中的 `UI_PANEL_OPENED`、`UI_PANEL_CLOSED`、`UI_WIDGET_CLICKED` 位，客机另有 `UI_REMOTE`。开关事件的 `Call.subject` 为面板 ID，点击事件为 `面板ID#控件ID`。同一面板切换 actor 时先关闭原实例再打开新实例。通知覆盖已注册的面板、菜单按钮、标签和声明式按钮，事件回调仅提供上下文和日志能力。需要改变游戏状态时使用按钮或内嵌回调提交本包的操作。
