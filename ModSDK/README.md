# Stonehearth Rust 模组开发手册

本手册面向 Windows x64 模组开发者。核心玩法包位于 `assets/core`，扩展放在 `mods/<命名空间>`。引擎先加载原版资源包 `stonehearth` 和核心玩法包 `sh_core`，再按依赖关系和玩家设置加载扩展。

模组清单的 `info.version` 可填写版本字符串（如 `"0.1.0"`）或整数。模组管理器、存档与联机校验共用这个值，发布时请与下载包的版本号保持一致。

给清单、物品、职业、任务和 DLL 面板添加翻译，请看[多语言词典与动态消息](Localization.md)。枪手和山谷铸造坊都随包提供简体中文和英文词典。

[API 14 开发指南](API14.md)介绍固定模拟步、地形查询、骑乘寻路、动画采样率和连发武器。[API 13 开发指南](API13.md)提供数据补丁、Rust 回调、离线数据工作台和配套示例。格式 14 的旧城镇请保留在配套版本中。

## 枪手示例

1. 主菜单打开「模组管理」，点击「生成枪手示例」。如果 `mods/gunner` 已存在，生成器会拒绝覆盖。
2. 核对来源后勾选「信任此模组的原生代码」，保存并热重载。新建地图后，由 1 级铁匠制作铜雀手铳，让 2 级步兵转职为枪手。
3. 打开人物详情查看已装备火器的伤害、射程、穿甲和射击记录。可以手动开启屏息凝神，也可以让枪手自行决定施放时机。

详见 [枪手使用说明](gunner/README.md)、[装备预览](gunner/preview.png)、[清单](gunner/manifest.json)、[DLL 绑定表](gunner/data/native.json) 和 [Rust 源码](gunner/src/lib.rs)。

**信任是按命名空间记录的。** DLL、源码补丁以及自建工具链均可用当前用户权限执行代码，没有沙箱。安装、更新、同名替换包前请检查来源。更换 DLL 需要先关闭所有使用它的进程。不要把存档或联机同步当作分发二进制的方式。

## 选择扩展方式

| 作者的需求 | 入口 | 生效时间 |
| --- | --- | --- |
| 物品、职业、配方、剧情、资源、翻译、平衡 | `aliases`、`mixintos`、`overrides`、JSON 规则 | 加载或重载 |
| 扩展建材、色板、每件格数和工地用料 | [建材与建筑画刷](BuildingMaterials.md) | 加载时编译，施工按格结算 |
| 按合并结果生成定义 | `definition` 绑定和 `PATCH_DEF` | 静态内容合并后、Rust 建索引前 |
| 改写已开放的数值和行为 | DLL 前置、跳过原计算、后置 | 对应模拟操作发生时 |
| 剧情分支、世界事件、定时器、玩家操作 | DLL 事件和宿主命令 | 单机、房主或独立服务器 |
| 查询本城居民、可用材料和已学配方，安排工作并按结果结算 | [玩法 API](Gameplay.md) | 窗口只读，模拟端执行 |
| 战斗技能、叠层状态、伤害补丁、集火和战斗面板 | [战斗接口](Combat.md) · [枪手战术面板](gunner/src/lib.rs) | 战斗模拟、城镇战术计划和玩家操作 |
| 工作分步、分支、循环、移动与中断 | [分步任务](WorkSteps.md) | 每个指定处理器的步骤完成时 |
| 职业工作优先级、上工时段、补库存、按居民选择工作台 | [自动派工与批量计划](Automation.md) | 模拟端挑选空闲居民时 |
| 居民、建筑、家具、单件物品的状态与变更事件 | [组件定义与 DLL](Components.md) | 默认值随定义加载，写入由模拟端结算 |
| 原版菜单、标签页、选中框按钮、主题和窗口接管 | [界面定义](Interface.md) · [施工手册示例](examples/town_notes/data/ui.json) | 加载时合并，客户端绘制 |
| 窗口、HUD、职业、人物和选中实体的面板 | [UI API](UI.md) | 客户端可见时 |
| 其他有源码的函数和私有方法 | [源码补丁](SourcePatches.md) | 重新构建定制版 |

使用 JSON 定义内容，用原生 DLL 编写逻辑。引擎不执行资源包中的 Lua 脚本。

## 模拟与交互接口

当前接口等级为 14，入口为 `sh_mod_bind_v1`。多配方动力设备需要 `native.min_api = 3`，地图生成回调需要 4，[现场遭遇](Encounters.md#现场遭遇)、作物解锁和[伸缩水管](Water.md#伸缩水管与水闸)需要 5。[栽培容器](Planters.md)的选种指令和人工照料事件需要 6。[设施操作、称号与声望](Activities.md)需要 7。[可玩种族](Kingdoms.md#自定义种族)与种族相关的数值回调需要 8。[跨地图队伍](Gameplay.md#跨地图队伍)与[三维视口](UI.md#三维视口)需要 9。[后台地图结算](Gameplay.md#后台地图结算)需要 10。[批量地图图层](Gameplay.md#批量地图图层)需要 11。[嵌入式 UI 与面板事件](Interface.md)需要 12。[装备、战宠、弹道、内嵌栏位、世界字幕与分层地形](API13.md)使用接口 13。纯数据包无需 DLL。存档格式为 15，联机协议为 47。备份存档时需要一并复制同名的 `.regions` 目录。请使用相同版本的客户端、服务端和模组新建地图。具体迁移范围见 [ACE 迁移清单](ACE-Roadmap.md)。

已有职业也可以兼做工匠。给职业定义补上 `crafter.recipe_list`、`stonehearth:task_groups:crafting` 和每个可制作等级的 `xp_rewards.craft_level_N`，工坊、排单和补货就会使用合并后的配方表。王国专属职业可分别提供配方表。

| 领域 | 定义和操作 |
| --- | --- |
| 生产 | [工位燃料与批次](Fuel.md) · [机械网络、共享仓储与自动加工](Mechanical.md) |
| 居民与小队 | [需求与饮品](Needs.md) · [装备偏好及巡逻](Patrol.md) · [地图选点](UI.md#地图选点) |
| 生态 | [王国与战兽](Kingdoms.md) · [注册群系](Biomes.md) · [地图选项与生成回调](MapGeneration.md) · [动物与养殖](Animals.md) · [灌溉、水泵与闸门](Water.md) |
| 城镇 | [商人、摊位与剧情委托](Encounters.md) · [安装条件、模型与特效](Fixtures.md) |

**山谷铸造坊示例**随 SDK 放在 [examples/foundry](examples/foundry/manifest.json)，默认不参与加载。将整个目录复制到 `mods/foundry`，启用后新建世界，即可选青岩山谷。铁匠用石料制作坩埚，在锻炉用木材烧制木炭，4 级后在坩埚用铁锭和木炭炼钢。另备煤块供搬运工补充燃料。示例复用本体模型和词条，未附带 ACE 的资源或代码。

**穗灯谷鼠族示例**位于 [examples/reedfolk](examples/reedfolk/README.md)。启用后可在开局选择穗灯谷，体验种族外观、职业、耕作、冶铜与战斗技能。该包附有自制体素模型和中英文词典。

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

在 [模组清单](gunner/manifest.json) 的 `native` 中指定 `library`、`defs` 和 `min_api`。前两项分别指向 DLL 和绑定表，路径相对于模组目录。将 `min_api` 设为编写模组时所用接口的最低等级。宿主在加载 DLL 前检查这个值。

- **Rust** 使用 [sh_mod_api](sh_mod_api/src/lib.rs) 的 `handlers!` 宏。接口等级见 `API_LEVEL`。
- **C、C++ 和其他语言** 按 [C 头文件](include/sh_mod.h) 导出 `sh_mod_bind_v1`，按调用帧大小和 UTF-8 方法名返回处理器。接口等级见 `SH_API_LEVEL`。
- **安装** 使用目录包，将依赖库放在主 DLL 旁。编译和替换流程见[枪手示例](gunner/README.md#重新编译)。

### 调用约定

- `Call` 的 `id` 是 Def ID，`subject` 是目标名称、合并后的 JSON 或提交的文本。`owner`、`actor`、`pos`、`tick`、`level` 和 `args` 按入口提供，未提供时为零。`params` 取自 Def。
- 字符串按 UTF-8 字节长度读取。不得保留帧、上下文、字符串和回调的指针，不得跨线程使用。不得让 panic 或外部语言异常跨过 C 边界。数值回调没有世界写入接口，可能由不同线程调用。
- 回调返回 `ERROR` 时，宿主放弃该次尚未提交的世界命令。原生崩溃、外部写文件和插件自己的全局状态无法回滚。不要在 DLL 全局变量里保存跨存档进度。

### 数值目标

| target | subject | 约定 |
| --- | --- | --- |
| `job_allowed` | 目标职业完整别名 | 允许为 1，拒绝为 0。返回正值表示允许，`args[0]` 为当前目录的种族序号。构装体和被来访职业清单排除的职业不调用 |
| `citizen_attribute` | 种族标识 | 开局或移民的初始属性，含种族加值。`args[0]` 为 0 心智、1 身体、2 精神。结果取整到 1 至 6 |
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

- `definition` 用 `subject` 指定要修改的定义。回调接收已合并的 JSON，可调用一次 `send(PATCH_DEF, 补丁对象文本, "", 0)`。后续补丁能读取前序结果。用 `read_string("命名空间:别名")` 读取其他已合并的定义，用 `read_string(":aliases")` 获取排序后的别名。
- [战斗接口](Combat.md) 提供 `combat_planner`、`combat_hit`、`skill_cast` 和 `status_changed`。工作定义可以指定 [`work_step` 处理器](WorkSteps.md) 控制下一步。
- 世界事件有 `world_init`、`day_start`、`day_phase`、`slow_tick`、`harvest_complete`、`item_delivered`、`crop_planted`、`crop_grown`、`crop_harvested`、`farm_water_changed`、`building_placed`、`building_completed`、`furniture_built`、`season_changed`、`citizen_promoted`、`craft_completed`、`craft_batch_completed`、`need_changed`、`component_changed` 和 `work_planner`。恢复世界时 `world_init` 带 `LOADED`，避免重复发放开局奖励。低频回调每两秒模拟时间触发一次。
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
| `LOG` | 正文 | | 级别，0 为信息 |

查询名支持 `citizens`、`farms`、`buildings`、`completed`、`day`、`hour`、`season`、`gold`、`tier`、`worth`、`morale`、`inventory`、`resources`、`crops`、`recipes`。计数器和持久文本会随存档和联机世界同步，切勿保存私密信息。

## 自定义职业

参考 [职业索引](gunner/data/jobs.json)、[职业定义](gunner/jobs/gunner.json) 和 [配方表](gunner/data/recipes.json)。在 `stonehearth:jobs:index` 的 `jobs` 中加入 `本包:jobs:短名`，用 `description` 指向清单别名。可继承已有职业的动画、装备、工具和任务组。自定义配方使用完整职业别名加配方键，避免两个作者使用相同短名时串单。

基础职业可由不同王国分别覆盖，跨王国应保持同一职业的工匠与战斗类型一致。职业数由实际目录决定。职业槽、队列和等级表会随目录分配。增加职业会增加每个居民的进度存储。已有任务组可以复用。在 `work` 中声明职业、工位、原料、产物、工时和结算入口。引擎会寻找货源，逐件取料、送达并执行工作。更换底层寻路算法或自行编排任意 AI 步骤仍需源码扩展。

## 工坊动作

职业的 `crafter.work_effect` 指定默认动作，配方的 `work_effect` 可单独覆盖。支持人形效果短名、清单别名和带包名的路径。例如，在配方中写 `"work_effect": "my_pack:effects:stir"`，在清单 `aliases` 下将 `"effects:stir"` 指向 `"file(data/rigs/entities/humans/effects/stir.json)"`。效果文件可写成以下形式。

```json
{
  "tracks": {
    "animation": {"type": "animation_effect", "animation": "stir.json", "loop": true, "speed": 1.2},
    "spoon": {"type": "attach_item_effect", "item_in_slot": "mainhand", "bone": "mainHand"},
    "bowl": {"type": "attach_item_effect", "item": "my_pack:tools:bowl", "bone": "offHand"},
    "sound": {"type": "sound_effect", "track": "my_pack:sounds:stir", "start_time": 250},
    "steam": {"type": "cubemitter", "bone": "carry", "cubemitter": "/my_pack/data/horde/particles/steam.cubemitter.json", "loop": true}
  }
}
```

人形动画文件放在与 `effects` 同级的 `animations/male` 和 `animations/female` 目录。裸文件名先在该骨架下查找，再使用本体人形目录及其模组覆盖。也可以在 `animation` 填完整路径或别名，让两种体型共用剪辑。非人形骨架沿用其职业动作。动作速度只控制画面和同步声轨，配方工时由制作规则结算。

道具可以用 `item` 指定带有默认模型的实体，或用 `item_in_slot` 选取 `mainhand`、`offhand`。道具的 `start_time` 和 `end_time` 为单次循环内的毫秒数，结束时间为零时显示到本轮结束。声效的 `track` 可引用单个音频别名，也支持带 `items` 的 `one_of`。粒子按 `bone` 跟随工作动作。中断或换单时会解除旧道具和粒子。

## 让工位自行加工

晾晒、发酵和熟成可以直接使用普通工坊配方。在原有配方内指定固定设备 `workshop`，并添加 `unattended_times`。下面的片段演示一张需要两段晾晒的配方。

```json
{
  "workshop": "my_pack:drying_rack",
  "unattended_times": ["1d+6h", "3d+4h"],
  "effort": 30
}
```

每段用游戏时长表示，单位为 `d`、`h`、`m` 或 `s`。例如 `32h` 固定等待 32 小时，`1d+6h` 等待一天再加上独立抽取的 0 到 6 小时。数组须非空，各段依次累计。上例工位自行加工 96 至 106 小时，工匠另需按 `effort` 完成收尾。无需等待的配方省略该字段。

工匠放齐原料后即可离开。每批独占原工位，保留已预约的燃料，其他空工位仍可并行接单。等待过程随游戏时钟推进，读档沿用本批已确定的到期时刻。工坊暂停时设备仍按时加工，恢复派工后由符合等级要求的同职业工匠收尾。

每段在开始时抽取一次时长，结束后自动进入下一段。可将某段的字符串换成对象。例如 `{"evolve_time":"2d+6h","seasons":{"winter":{"evolve_time_multiplier":1.5}},"cold":{"evolve_time_multiplier":1.2}}`。还可在 `biomes` 中以群系 URI 为键指定相同格式的倍率。季节、群系和寒冷天气的时长倍率相乘，未声明的倍率为 1。天气使用游戏已有的寒冷判定，适用于降雪、晴雪和暴风雪。环境变化只折算剩余工作量。

食材从投料完成到实际收尾期间封存。中途取消或撤走设备会解除工位占用，按原到期日退还食材。工匠优先接手已到期的批次，按普通工单结算原料、燃料、产出、经验和 `craft_batch_completed`。分段等待和换人接手均不会额外触发完工事件。

每行 `produces` 可用 `count` 和 `max_count` 指定含上下限的产量范围。例如 `{"item":"my_pack:tea","count":5,"max_count":7}` 每批交付 5 至 7 份。排产按保底数量计算，收尾时抽取一次实际数量，再应用产量补丁。

## 日志与诊断

在定义、数值补丁、事件、工作和 UI 回调中，Rust 可以调用 `unsafe { f.log(LOG_WARN, "缺少工坊材料") }`。可用级别为 `LOG_INFO`、`LOG_WARN`、`LOG_ERROR` 和 `LOG_DEBUG`。C 接口把 `SH_LOG_INFO` 等级别作为 `SH_LOG` 的整数参数。

宿主会记录完整的绑定标识。按 F11 打开日志窗口，可按 DLL 和标识筛选。系统设置中可以打开 `logs/Player.log`。独立服务端写入 `logs/Server.log`。上次运行的日志以 `.prev.log` 结尾。避免在逐帧回调中反复写日志。

## 存档与联机

扩展职业的标识和类型会与存档目录校对。联机时请使用匹配的客户端和服务端，并确保各端的模组顺序、定义、原生 DLL 和源码补丁一致。
