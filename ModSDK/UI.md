# 客户端 UI API

要在现有界面插入控件、替换菜单、增加标签页、调整主题或接管面板，请看[界面定义](Interface.md)。[施工手册](examples/town_notes/data/ui.json)演示了不含 DLL 的数据包。

[枪手源代码](gunner/src/lib.rs) 中的 `panel` 显示实装主手、攻击参数、射击记录与凝神状态。`order` 在权威端处理手动施放和自动战术开关。UI 只在客户端绘制。接口参数见 [玩法查询](Gameplay.md) 与 [战斗接口](Combat.md)。

## 注册窗口

在本包的原生 Def 数组里声明下列两条记录。相应方法需通过 DLL 入口绑定。

```json
[
  {"id":"my_pack:dashboard","target":"ui","method":"dashboard","label":"工坊记录","panel":"window"},
  {"id":"my_pack:sign","target":"action","method":"sign","label":"提交计划","remote":true}
]
```

| panel | 显示位置 |
| --- | --- |
| `inline` | 由界面定义的 `renderer` 指向，直接在标签页或窗口的内容区绘制，要求接口等级 12 |
| `event` | 订阅 `subject` 指定的面板开关及控件点击，多目标用竖线分隔，要求接口等级 12 |
| `scene` | 从「模组面板」进入的全屏场景，独占画面和地图输入，城镇继续模拟 |
| `window` | 从「模组面板」开关独立窗口，可拖动、调整大小、滚动 |
| `panel` | 「模组面板」内的可折叠分区 |
| `hud` | 游戏中的可移动常驻区域 |
| `workshop` | 工坊打开时出现的关联窗口，`subject` 为职业别名 |
| `citizen` | 人物详情打开时出现的关联窗口，`actor` 为居民编号，`subject` 为职业别名 |
| `hostile` | 选中本城可见的敌人时打开，`actor` 为敌人编号，省略 `subject` |
| `building` | 选中本城建筑时打开，`actor` 为建筑编号，省略 `subject` |
| `furniture` | 选中本城已安装家具时打开，`actor` 为家具编号，`subject` 为家具 URI |
| `object` | 选中本城地面实物或有实物编号的已安装家具时打开，`actor` 为实物编号，`subject` 为物品 URI |

`workshop`、`citizen` 可以在 Def 中加 `subject` 筛选，例如 `gunner:jobs:gunner`。多个职业用 `|` 分隔，例如 `stonehearth:jobs:carpenter|stonehearth:jobs:mason`，匹配后才会创建窗口。一个方法也能通过多条 Def 服务多个窗口。只需固定按钮时，直接在 `action` 上填写 `panel` 分组名称、`label` 与 `description`。

API 13 可给独立窗、场景和关联窗口填 `visibility`。省略或填 `auto` 时，独立窗与场景从菜单手动打开，关联窗口跟随人物详情、工坊或选中对象。填 `manual` 会为关联窗口也提供「模组面板」开关。填 `hidden` 时不列入菜单，使用本包 `UI_OPEN` 或界面定义中的 `open` 唤起。两种手动方式都保留上下文和权限筛选，切换到匹配的对象后才会显示，关闭窗口会取消开关。例如检查器在人物详情中提供按钮，避免打开人物卡片时自动弹窗。

## 绘制与输入

每次绘制调用 `send(op, key, label, n)`。Rust 常量见 [API 源码](sh_mod_api/src/lib.rs)，C 常量见 [头文件](include/sh_mod.h)，C 常量有 `SH_` 前缀。数字返回值为 `i64`，参数无效返回 `INVALID`。不需要的文本可传空串。每一帧按同样的局部键重画控件，控件状态按面板、玩家、居民编号、职业标识及局部键隔离。

| op | key | label | n | 返回值 |
| --- | --- | --- | --- | --- |
| `UI_LABEL`、`UI_HEADING` | | 文本 | | 1 |
| `UI_COLOR` | | 文本 | 0xRRGGBBAA | 1 |
| `UI_BUTTON` | 控件键 | 按钮文字 | 0 启用，非 0 禁用 | 点击时为 1 |
| `UI_CHECKBOX`、`UI_SECTION` | 控件键 | 文字 | 初始布尔值 | 当前开关值 |
| `UI_SLIDER` | 控件键 | 文字 | 正整数上界，下界为 0 | 当前值 |
| `UI_INPUT` | 控件键 | 输入提示 | | 发生编辑时为 1 |
| `UI_COMBO` | 控件键 | 用换行分隔非空选项 | 初始选项序号，从 0 开始 | 当前序号，选项缩短后会限制到有效范围 |
| `UI_RESET` | 控件键 | | | 清除输入框、开关、分区、滑条或下拉选择的本地值，下次绘制重新初始化 |
| `UI_PROGRESS` | | 条上文字 | 0 到 1000 的千分比 | 1 |
| `UI_SEPARATOR`、`UI_SPACE` | | | 间距点数 | 1 |
| `UI_IMAGE`、`UI_ICON_BUTTON` | 图标按钮键 | 已挂载图片的 VFS 路径 | 正方形边长 | 图片返回 1，按钮返回点击状态 |
| `UI_TOOLTIP` | | 悬停提示 | | 绑定上一个控件 |
| `UI_OPEN` | 本包窗口的局部名 | | 非 0 打开，0 关闭 | 1 |
| `UI_CAN_ACTION` | 操作局部名 | | | 当前玩家可以提交时为 1 |
| `UI_ACTION` | 操作局部名 | 传送文本 | 传送整数 | 进入本次提交队列时为 1 |
| `UI_MAP_PICK` | 操作局部名 | `point`、`area` 或 `route` | 传送整数 | 请求开始选点时为 1 |
| `GET`、`QUERY` | 计数键或查询名 | 可选物品键 | | 只读结果 |

- 组件面板先用 `select_entity` 选择 `actor` 对应的实体，再用 `COMP_HAS`、`COMP_GET` 和 `read_string(":component/组件名/字段名")` 读取数据。参见 [枪手面板](gunner/src/lib.rs) 的 `panel` 和 [组件查询](Components.md)。改变状态时通过 `UI_ACTION` 把操作交给模拟端。
- [自动派工](Automation.md) 使用 `AUTO_PRIORITY` 查询权重，`AUTO_WAIT` 查询剩余冷却步数，`AUTO_STATUS` 获取当前条件。后者可能扫描货源与工位，适合玩家展开详情后按需查询。`work_automatic` 可区分自动与手动任务。
- 用 `WORK_STATUS` 区分缺料、断路、无工位和工位占用。工作台按实体编号排序。将编号传给服务端，列表序号只用于绘制。工位集合变化时重新检查选中的编号。
- 用 `SELECT`、`SELECT_NTH` 和 `FIELD` 读取对象，调用 `CAN_WORK` 判断可否开工。`send(UI_COMBO, "style", "粗加工\n精加工", 0)` 返回选中项。需要重置选择时调用 `UI_RESET`。
- 用 `read_string("@name")` 取得本窗口 `name` 输入框里的内容。用 `read_string("memo")` 取本包已同步的持久文本。C 端先以空缓冲和容量 0 调用 `read` 取得长度，再提供足够的缓冲复制字节。
- `args[0]` 给出可用宽度。`owner` 是本地玩家。`flags & UI_REMOTE` 表示客机。只在当前绘制回调内调用宿主接口，控件状态留在本机。希望跨存档保留的值请由操作回调写入。
- 仅当控件被点击时提交 `UI_ACTION`。宿主在回调成功后发送。操作名是同包 `action` 的局部 ID，例如 `sign`。文本最多 4096 个 UTF-8 字节，整数限制在可无损转换成双精度的正负 2^53 范围内。
- 单机和房主默认可以提交，客机需 `remote: true`。权威端把发送者写入 `owner`、文本写入 `subject`、数值写入 `input`。作者仍须检查目标归属、参数、费用和操作频率。计数器、文本和组件由权威端提交后再同步。不要把直接改变世界的命令放进 UI 绘制函数。
- 已开放的菜单与标签栏可以使用 [JSON 补丁](Interface.md) 重排。需要改变尚未开放的绘制逻辑时，可使用[源码补丁](SourcePatches.md)。

## 三维视口

每个客户端一次显示一个 `scene`。点击左上角返回或使用游戏的返回键只关闭视图，不会自动改变队伍或世界状态。可以用 `UI_OPEN` 切换到同一个模组的其他场景。请求在城镇地图拾取时暂时切回主图，拾取结束后恢复场景。需要返城或结算时，由模组提交玩家命令。

接口等级 9 在可见窗口内支持 `Call::scene(key, focus, width, yaw, pitch, aspect, &blocks)`。参数分别为控件键、世界焦点、正交宽度、水平角、俯角、宽高比和 `SceneBox` 数组。角度使用弧度。方块给出中心、完整边长、RGB 和非零拾取编号。同编号的零件一起高亮。右键拖动旋转，双击右键恢复视角。

返回值为点击的编号、悬停编号的负值、空白处的 0 或参数无效时的 `INVALID`。俯角范围 0.05 至 1.55，宽度 0.1 至 10000，宽高比 0.5 至 4，每次提交 1 至 65536 个方块。C 接口将借用的 `ShSceneView` 指针作为 `SH_UI_SCENE` 的整数参数，文本参数为控件键和空串，数组只需在本次调用期间有效。

`UI_BUTTONS` 在一行中排布最多 63 个按钮，按换行符分隔标签，空间不足时自动换行。整数参数低位依次表示各按钮是否禁用。点击返回从 1 开始的序号，没有点击时返回 0。世界操作仍须由 `UI_ACTION` 发往模拟端。

## 地图选点

按钮点击时调用一次 `f.send(UI_MAP_PICK, "set_route", "route", party)`。操作名必须是本包的 `action`，客机需获 `remote` 许可。单点模式左键点击后提交。矩形模式依次选择两个对角，按点击顺序返回。路线模式用左键添加 2 到 64 个点，退格键撤回，回车键提交。右键或 Esc 取消。预览和未提交的点只保存在本机。

权威端在 `action` 中用 `f.subject.read()` 读取形如 `[{"cell":[10,5,12]},{"cell":[16,5,18]}]` 的 JSON，坐标为命中地形上方一格，原整数在 `input`。巡逻操作可将这段文本交给 [PATROL_ROUTE](Patrol.md)。自行处理区域时应根据 `owner` 核对边界、范围、归属与费用。客户端预览不代表授权。
