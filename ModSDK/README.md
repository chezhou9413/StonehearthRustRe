# Stonehearth Rust 模组开发手册

**当前支持 API 6，DLL 调用帧为 ABI 1。** 编写居民工作和生产结算可参考 [玩法接口](Gameplay.md)。让自定义职业主动选择工作可参考 [职业 AI 与自动派工](Automation.md)。给单件物品加署名、给居民记录成长、为家具和建筑保存数据可参考 [实体组件](Components.md)。

适用于 Windows x64。安装目录里的 `assets/core` 是核心玩法包 `sh_core`，`mods/<命名空间>` 放扩展。核心包和扩展共用清单、定义合并、DLL 绑定与排序。资源包 `stonehearth` 和核心包固定启用。引擎负责模拟、渲染、联网和内容编译。

## 枪手示例

1. 主菜单打开「模组管理」，点击「生成枪手示例」。已有同名目录时，生成器会保留自己的副本。
2. 核对来源后勾选「信任此模组的原生代码」，保存并热重载。新建地图后，由 1 级铁匠制作铜雀手铳，让 2 级步兵转职为枪手。
3. 打开人物详情查看已装备火器的伤害、射程、穿甲和射击记录。可以手动开启屏息凝神，也可以让枪手自行决定施放时机。

详见 [枪手使用说明](gunner/README.md)、[装备预览](gunner/preview.png)、[清单](gunner/manifest.json)、[DLL 绑定表](gunner/data/native.json) 和 [Rust 源码](gunner/src/lib.rs)。

**信任是按命名空间记录的。** DLL、源码补丁以及自建工具链均可用当前用户权限执行代码，没有沙箱。安装、更新、同名替换包前请检查来源。更换 DLL 需要先关闭所有使用它的进程。不要把存档或联机同步当作分发二进制的方式。

## 选择扩展方式

| 作者的需求 | 入口 | 生效时间 |
| --- | --- | --- |
| 物品、职业、配方、剧情、资源、翻译、平衡 | `aliases`、`mixintos`、`overrides`、JSON 规则 | 加载或重载 |
| 按合并结果生成定义 | `definition` 绑定和 `PATCH_DEF` | 静态内容合并后、Rust 建索引前 |
| 改写已开放的数值和行为 | DLL 前置、跳过原计算、后置 | 对应模拟操作发生时 |
| 剧情分支、世界事件、定时器、玩家操作 | DLL 事件和宿主命令 | 单机、房主或独立服务器 |
| 查询本城居民、可用材料和已学配方，安排工作并按结果结算 | [玩法 API](Gameplay.md) | 窗口只读，模拟端执行 |
| 战斗技能、叠层状态、伤害补丁、集火和战斗面板 | [战斗接口](Combat.md) · [枪手战术面板](gunner/src/lib.rs) | 战斗模拟、城镇战术计划和玩家操作 |
| 工作分步、分支、循环、移动与中断 | [分步任务](WorkSteps.md) | 每个指定处理器的步骤完成时 |
| 职业工作优先级、上工时段、补库存、按居民选择工作台 | [自动派工与批量计划](Automation.md) | 模拟端挑选空闲居民时 |
| 居民、建筑、家具、单件物品的状态与变更事件 | [组件定义与 DLL](Components.md) | 默认值随定义加载，写入由模拟端结算 |
| 窗口、HUD、职业、人物和选中实体的面板 | [UI API](UI.md) | 客户端可见时 |
| 其他有源码的函数和私有方法 | [源码补丁](SourcePatches.md) | 重新构建定制版 |

本版使用 JSON Def 和原生 DLL，原版包中存在的 Lua 文件不会作为扩展入口执行。运行时没有 Lua 虚拟机。

## 建立自己的包

从 [枪手](gunner) 目录中选取需要的部分，复制到 `mods/my_pack`。将清单中的命名空间和跨文件的标识、绝对资源路径一同换成自己的命名空间。路径统一使用正斜杠。纯数据内容不需要 `native` 和 `bin` 目录。

[职业与装备](gunner/jobs/gunner.json) 使用命名空间别名引用初始主手，[武器](gunner/entities/sparrow/weapon.json) 通过 `file(...)` 引用相邻文件。使用 [配方索引](gunner/data/recipes.json) 给铁匠添加独立的分类，可以保留本体工坊的其他配方。

[原生定义](gunner/data/native.json) 是一个数组，每条记录的 `id` 必须带本包命名空间。一个 DLL 的同一方法可以绑定多个不同的 Def。按物品、配方或职业筛选时可写 `subject`。不填时匹配该目标全部操作。参数始终为四个浮点数。

## 加载顺序与冲突

- 清单的 `info.dependencies` 表示必须存在且先加载的包。`load_after`、`load_before` 表示双方都启用时的先后关系。`incompatible_with` 表示互斥。填写模组命名空间。无依赖关系时优先采用玩家在模组管理器排列的顺序。
- `stonehearth` 和 `sh_core` 固定排在最前。其他包按拓扑顺序加载。静态 `overrides` 竞争时后加载者生效，管理器显示提示。`mixintos` 依次合并。
- 同一目标、同一阶段的 `before` 和 `after` 填完整补丁 ID。显式约束优先。前置和事件的 `priority` 从高到低，后置从低到高。同优先级按最终包顺序、包内声明顺序排列。未安装的可选引用不产生约束。先决包请另写到 `dependencies`。
- 前置可以修改 `input`。返回 `SKIP` 时由该补丁提供 `result`，停止后续前置和原计算，所有匹配的后置仍可读取 `SKIPPED` 和修改 `result`。正常返回 `CONTINUE`。重复 ID、跨目标或跨阶段排序、循环依赖会拒绝加载。
- 在模组管理器的原生扩展页查看实际绑定顺序。配置保存在游戏根目录 `mods_config.json`，包含 `active_order`、`disabled` 和 `trusted_native`。独立服务器读取相同结构。只在确认来源后配置可信包。

## 原生入口

Rust 使用 [sh_mod_api](sh_mod_api/src/lib.rs) 的 `handlers!` 宏。其他可输出 Windows x64 C ABI DLL 的语言可参照 [sh_mod.h](include/sh_mod.h)。DLL 导出 `sh_mod_bind_v1`，按宿主帧大小和 UTF-8 方法名返回处理器。动态加载只支持目录包。请把依赖 DLL 放在主 DLL 旁。

在游戏目录执行下面的命令可单独编译示例。Rust 工具链需支持 2024 Edition。

```powershell
cargo build --release --manifest-path .\ModSDK\Cargo.toml -p sh_gunner --target-dir "$env:LOCALAPPDATA\StonehearthModBuild"
```

关掉使用旧 DLL 的客户端和服务端，将编译目录下的 `release/sh_gunner.dll` 复制到自己模组的 `bin`。

- `Call` 的 `id` 是 Def ID，`subject` 是目标名称、合并后的 JSON 或提交的文本。`owner`、`actor`、`pos`、`tick`、`level` 和 `args` 按入口提供，未提供时为零。`params` 取自 Def。
- 字符串按 UTF-8 字节长度读取。不得保留帧、上下文、字符串和回调的指针，不得跨线程使用。不得让 panic 或外部语言异常跨过 C 边界。数值回调没有世界写入接口，可能由不同线程调用。
- 回调返回 `ERROR` 时，宿主放弃该次尚未提交的世界命令。原生崩溃、外部写文件和插件自己的全局状态无法回滚。不要在 DLL 全局变量里保存跨存档进度。

### 数值目标

| target | subject | 约定 |
| --- | --- | --- |
| `experience` | 当前职业完整别名 | 本次入账经验 |
| `career_threshold` | 当前职业完整别名 | 初始门槛，核心后置按每级增量及累计等级追加 |
| `promotion` | 目标职业完整别名 | 要求的前置等级，`args[0]` 为居民已有等级 |
| `attack_damage` | 攻击居民职业完整别名 | 对敌伤害，`args` 为敌人编号、受击前生命、伤害类型、最大生命 |
| `damage` | 受伤居民职业完整别名 | 当次伤害，`args[0]` 为当前生命值 |
| `craft_time` | 配方完整编号 | 前置接收配方工作量或基础时长，后置接收换算后的制作时长 |
| `craft_yield` | 产物 URI | 调整当批该产物数量 |
| `mining_yield` | 矿物目标标识 | 调整本次产出份数 |

这些入口需写 `phase` 为 `prefix` 或 `postfix`。其他入口默认 `event`。

### 定义、事件与命令

- `definition` 的 Def 用 `subject` 指定已有定义。回调收到已合并的 JSON 文本，可调用一次 `send(PATCH_DEF, 补丁对象文本, "", 0)`。多个定义补丁能读取前序结果。API 2 还能通过 `read_string("命名空间:别名")` 读取其他已合并定义的 JSON，`read_string(":aliases")` 返回排序后的别名数组。
- [战斗接口](Combat.md) 提供 `combat_planner`、`combat_hit`、`skill_cast` 和 `status_changed`。工作定义可以指定 [`work_step` 处理器](WorkSteps.md) 控制下一步。
- 世界事件有 `world_init`、`day_start`、`day_phase`、`slow_tick`、`harvest_complete`、`item_delivered`、`crop_planted`、`crop_grown`、`crop_harvested`、`building_placed`、`building_completed`、`furniture_built`、`season_changed`、`citizen_promoted`、`craft_completed`、`component_changed` 和 `work_planner`。恢复世界时 `world_init` 带 `LOADED`，避免重复发放开局奖励。低频回调每两秒模拟时间触发一次。
- `story` 供 剧情节点 的 `{"type":"native","handler":"命名空间:处理器"}` 使用。`timer` 由 `AFTER` 预约，保存完整处理器 ID。按钮和表单使用 `action`。
- `send(op, a, b, n)` 的返回值为整数，参数无效返回 `INVALID`。本包局部键无需添加命名空间。下表中空参数分别传空字符串或 0。

| op | a | b | n |
| --- | --- | --- | --- |
| `GET`、`SET` | 计数键 | | 写入数值 |
| `PUT_TEXT` | 文本键 | 文本 | |
| `QUERY` | 查询名 | 可选物品键 | |
| `AFTER` | 同包 timer 局部键 | 可选回调文本 | 延迟模拟步数，最少 1 步 |
| `NOTIFY`、`BULLETIN` | 标题 | 正文 | |
| `DROP` | 物品键或 URI | | 发放数量，1 到 65535 |
| `CITIZEN` | 姓名 | 职责 | |
| `SEASON` | 季节键 | | |
| `CAMP` | 营地类型 | 名称 | |
| `GONG` | | | |
| `LOG` | 信息 | | |

查询名支持 `citizens`、`farms`、`buildings`、`completed`、`day`、`hour`、`season`、`gold`、`tier`、`worth`、`morale`、`inventory`、`resources`、`crops`、`recipes`。计数器和持久文本会随存档和联机世界同步，切勿保存私密信息。

## 自定义职业

参考 [职业索引](gunner/data/jobs.json)、[职业定义](gunner/jobs/gunner.json) 和 [配方表](gunner/data/recipes.json)。在 `stonehearth:jobs:index` 的 `jobs` 中加入 `本包:jobs:短名`，用 `description` 指向清单别名。可继承已有职业的动画、装备、工具和任务组。自定义配方使用完整职业别名加配方键，避免两个作者使用相同短名时串单。

基础职业可由不同王国分别覆盖，跨王国应保持同一职业的工匠与战斗类型一致。职业数由实际目录决定。职业槽、队列和等级表会随目录分配。增加职业会增加每个居民的进度存储。已有任务组可以复用。在 `work` 中声明职业、工位、原料、产物、工时和结算入口。引擎会寻找货源，逐件取料、送达并执行工作。更换底层寻路算法或自行编排任意 AI 步骤仍需源码扩展。

当前存档格式为 76，联机协议为 96。请使用匹配的客户端、服务端和模组组合新建地图。联机双方需相同的加载顺序、定义、DLL 和源码补丁版本。
