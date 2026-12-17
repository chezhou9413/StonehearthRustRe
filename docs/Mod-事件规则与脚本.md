# 模组事件规则与原生扩展

本体玩法放在 [sh_core](../assets/core/manifest.json)，玩家模组放在 `mods/<命名空间>/manifest.json`。原版资源包 `stonehearth` 和核心玩法包 `sh_core` 固定排在最前面。要扩展本体，在自己的清单里声明 `"dependencies": ["sh_core"]`，保留原包文件。

[玩法 API 6](../ModSDK/Gameplay.md) 说明如何查询本城数据、编写工作结算和监听升级、任务、城镇等事件。[枪手](../ModSDK/gunner/README.md) 演示自定义职业、铁匠配方、远程攻击、状态与战斗面板。[实体组件](../ModSDK/Components.md) 说明如何给居民、建筑、家具和实物保存独立状态，接收变更事件并在界面展示。[自动派工](../ModSDK/Automation.md) 说明如何设置职业工作优先级、按库存选择任务以及编写城镇计划器。[分步任务](../ModSDK/WorkSteps.md) 介绍如何编写移动、分支和中断逻辑。[战斗接口](../ModSDK/Combat.md) 介绍自定义技能、状态、伤害补丁和集火指令。

## 从示例包开始

在主菜单的模组管理中点击「生成枪手示例」，检查来源、信任原生代码并保存顺序。由铁匠制作铜雀手铳，让二级步兵转职。详见 [SDK 手册](../ModSDK/README.md)、[UI API](../ModSDK/UI.md) 和 [源码补丁](../ModSDK/SourcePatches.md)。

纯数据扩展使用 `aliases`、`mixintos`、`overrides` 和 `event_rules`。自定义处理器在清单的 `native` 中提供 DLL 路径及 JSON 绑定表。模拟操作由房主或独立服务端确认，UI 在客户端绘制。

## 核心定义

| 标识 | 允许调整的内容 |
| --- | --- |
| [`sh_core:resources`](../assets/core/data/defs/resources.json) | 物品短键、实体 URI 和排序。实体的模型、属性及分类沿用对应实体定义。保留 `wood`、`stone`、`berry`、`fiber` 四个基础键 |
| [`sh_core:hauling`](../assets/core/data/defs/hauling.json) | 顺路取货半径、后续取货步数、四项评分权重和两类目标的优先级区间。权重非负且合计大于零，加载时归一化。区间满足 `0 ≤ 下限 ≤ 上限 ≤ 1` |
| [`sh_core:workshop`](../assets/core/data/defs/workshop.json) | 地术师就职解锁的协作配方、制作等级加成、工会加成品质表、等候仓位的游戏分钟数和输出箱距离系数 |
| [`sh_core:building`](../assets/core/data/defs/building.json) | 三国默认建材、墙面、屋顶、常用门窗、墙高和配件分类。每个王国的 `door` 和 `window` 需分别指向门和窗目录中的可放置实体。`door` 同时用于自动开正门。四个墙高选项在 2 至 10 格内，默认值需在选项中。配件按实体目录中的分类建索引 |
| [`sh_core:construction`](../assets/core/data/defs/construction.json) | 每名工人负责的施工体积和开始独占工位的门槛。两个字段都必须为正整数 |
| [`sh_core:treasure`](../assets/core/data/defs/treasure.json) | 货币物品、彩虹金罐、战利品散落半径和各营地的遭遇文件 |
| [`sh_core:building_monitor`](../assets/core/data/defs/building_monitor.json) | 工地持续受阻的等待秒数、缺料效果和断路效果。图标及声音由客户端显示或播放 |
| [`sh_core:building_completion`](../assets/core/data/defs/building_completion.json) | 集合范围、庆祝条件、动作池、走动范围和临时支架的撤除节奏。房主与客机校验这些定义 |
| [`sh_core:settlement_events`](../assets/core/data/settlement_events.json) | 通过 `nodes` 追加或替换事件。编号在所有包中唯一。可按日期、城镇人口、净值、等级、先决事件或选择触发 `bulletin`、`trader`、`encounter` |

## 建筑画刷与模板

通过 `mixintos` 修改 `stonehearth:build:brushes`。每种构件先按原料标签分组，例如 `wood resource`。组内的 `colors` 使用十六进制色值作为键，`patterns` 使用指向体素模型的画刷标识作为键。界面先排纯色，再排图案。多个颜色可以使用同一个 `ordinal`，排列以文件声明顺序为准。补丁覆盖同名条目保留原位置，新增条目按补丁顺序追加，原生定义补丁单独创建的键随后按键名排列。

| 构件 | 色板合并顺序 |
| --- | --- |
| 墙体 | `wall`、`always_available` |
| 立柱 | `column`、`always_available` |
| 方块和楼梯 | `voxel`、`always_available` |
| 楼板和道路 | `voxel`、`always_available`、`pattern` 中的图案 |
| 屋面 | `roof`，平顶画刷的 `type` 为 `flat` |

楼板、立柱、方块和楼梯使用王国默认建材对应色板的第一格。墙面与屋顶使用 `sh_core:building` 中的指定画刷。请为图案提供可解析的模型和预览图标。联机时校验画刷顺序、原料归属和屋面类型，允许客户端使用不同的语言和界面图标。

`stonehearth/data/constants.json` 中的 `constants.building.templates.RECENTLY_USED` 控制模板最近使用记录数，默认 5，设为 0 可关闭记录。

## 施工派工

`sh_core:construction` 中的 `voxels_per_worker` 默认为 8。每个施工块的当前分段剩余格数除以这个值，向上取整得到工人名额。领料中的居民也占用名额。`reserve_stand_at` 默认为 16。达到这个格数时，同一块的工人分别预约站位。

在 `stonehearth/data/constants.json` 的 `constants` 下，`building.build_rate` 决定每轮最多砌几格，`building.build_height` 决定每段施工高度。两个表都用 `TIER_1`、`TIER_2`、`TIER_3` 对应城镇等级。`construction.MAX_DEFAULT_MULTI_BLOCK_DISTANCE` 指定同层连续铺设半径。挥锤时长按人物 `work` 效果的动画和速度计算。房主和客机会校验这些施工参数。

### 施工音效与扬尘

在 `stonehearth/data/rigs/entities/humans/effects/work.json` 的 `tracks` 中，`sound_effect` 音轨和带 `cubemitter` 的粒子轨道按各自的 `start_time` 触发。单位是毫秒，省略时从动作开始触发。给出的时间必须是非负数。超过单次挥锤时长的轨道不会触发。

原包的 `sound` 和 `dust` 都从第 150 毫秒开始。若只把 `dust.start_time` 调到 180，锤声仍在第 150 毫秒响起，扬尘会晚 30 毫秒出现。粒子的 `end_time` 以动作开头为基准，调整起点时要一并考虑发射时长。模拟暂停或等待工位时，尚未到达的时点也会等待。

加载时会合并同一时点的通知，联机双方校验合并后的时间表。热重载会重新加载施工音轨和粒子定义，清除已在播放的粒子。联机中若时间表改变，需要先退出联机再应用。

### 工地警示

工地仍需某种建材且本城地面和箱柜里都没有该类材料时，显示 `material_effect`。工人已经预约和手持的建材从该工地的需求中扣除。原包的缺料警示没有声音。

工位持续不可达且工程没有进展时，客户端等待 `blocked_seconds` 个现实秒后显示 `blocked_effect`。默认值为 30，必须是正整数。停工期间同一处断路只提示一次。建造进度变化或通路恢复后重新计时。存档不记录客户端的计时。

两个效果都从 `unit_status_effect` 读取 `backgroundMap` 和 `albedoMap`。贴图要与活动标记图集尺寸一致，原包为 67 × 67 像素。底图使用城镇颜色，前景保留自身颜色。可选的 `sound_effect` 沿用场景音轨设置，仅在本城工地进入警示状态时触发。热重载同时刷新贴图与音轨。

### 竣工与撤架

可用 `mixintos` 或加载期 DLL 的 `PATCH_DEF` 修改 `sh_core:building_completion`。启动或重载时，Rust 读取并校验定义，计算动作时长，随后由模拟端安排居民集合和撤场。

| 字段 | 默认值与行为 |
| --- | --- |
| `min_plan_nodes`、`min_game_hours` | 工序数超过 10 且开工以来超过 6 个游戏小时才庆祝。每份施工计划都包含工坊检查 |
| `nearby_margin`、`gather_radius` | 建筑范围向外扩 2 格邀请本城闲置居民。在与居民连通的室外地面选集合点，分配距集合点 4 至 15 格的位置 |
| `gather_timeout_seconds`、`celebration_seconds` | 全员抵达即揭幕，最多等待 30 个现实秒。揭幕后最多庆祝 7 个现实秒 |
| `rounds`、`walk_radius` | 每人最多 3 轮，动作播放后尝试走到距集合点 4 至 20 格的室外。慢走倍率取自 `stonehearth:buffs:celebrating` 的 `modifiers.speed.multiply` |
| `emotes` | 从核心定义列出的七种动作中抽取。可以删选或重复条目来调整概率，至少保留一项。动画文件和速度取自人物效果定义 |
| `support_interval_ms`、`supports_per_batch` | 竣工和拆房每隔 100 毫秒最多撤 10 架临时梯及 10 组脚手架。竣工时等待仍依赖它们的居民撤离 |

两组半径均为含端点的水平距离，内圈和外圈非负且内圈不大于外圈。计时、轮数和拆除批量必须为正。工期和工序门槛可以设为 0。

## 家具操作

给家具根实体的 `components` 下的 `stonehearth:entity_forms` 打补丁。普通模式按下表决定可用的操作。省略字段等同于 `false`，落点、归属、占用和库存限制照常生效。

| 字段 | 设为 `true` 后的效果 |
| --- | --- |
| `hide_placement_ui` | 关闭独立放置、搬迁和收起。建筑模板内的配件仍按设计和施工流程处理 |
| `hide_move_ui` | 禁用搬迁 |
| `hide_undeploy_ui` | 禁用收起入库 |

这些字段在定义合并后读入 Rust。界面和房主使用相同的操作限制。收起和搬迁沿用居民派工、寻路、预约和搬运流程。

## 建材与工坊

四类建材共用挂载路径 `stonehearth/data/resource_constants.json`。模板、报价、送料和拆除返还使用同一套 `stacks`。已有蓝图采用各类建材的格数，界面根据启用的定义换算成件。

| 字段 | 含义 |
| --- | --- |
| `default_resource` | 必须能在物品目录中找到。作为拆除返还、自动下单和建材识别的默认物品，符合材料标签的替代物也可用于施工 |
| `name` | 建筑造价明细和等待建材提示使用的名称，支持本地化词条 |
| `stacks` | 每件材料可建的格数，建筑材料允许 1 至 65536，最多剩余 65535 格 |
| `auto_queue_crafter_job` | 可选。引用当前引擎支持的职业别名。只有该职业的已解锁配方以 `default_resource` 为第一项产物时，开工才会自动订做这种建材 |
| `icon`、`builder_icon`、`builder_icon_hover` | 分别供造价、选材和选材悬停使用 |
| `builder_sound_uri` | 在草图上绘制墙面、地板或楼梯时使用的音效 |

把下面的 JSON 作为对 `stonehearth/data/resource_constants.json` 的 `mixintos` 补丁，一组陶砖可建 90 格。

```json
{"resources":{"clay_brick resource":{"stacks":90}}}
```

每次落锤时，Rust 取本轮建造上限、可施工格数和工人手里的可用格数三者中的最小值。举例来说，工人手里有 2 格余料，本轮动作最多能砌 6 格，即使旁边还有其他工人带着陶砖，本次也最多砌 2 格。余料换工位或入库时保留原物品、品质、制作者和剩余格数。

自动下单按单张图纸的总需求追加定量工单。建材格数除以 `stacks` 向上取整得到批数。按上例，181 格陶砖对应 3 批，即使仓库有货、已经在配送或已有工单，仍会追加 3 批。如果配方每批产出 2 件，最终会做出 6 件。玩家可以在游戏设置中关闭开工自动下单，已有工单继续执行。调整 `stacks` 只影响后续整件换算，已经记录的余料按实际格数计算。

建筑配件使用配方第一项产物匹配可订做物品。图纸按物品和品质分别下单，每件对应一批，工单不指定产出品质。安装时普通品质和未指定品质可使用任意品质的成品，优先给指定精良、优秀或大师品质的在建工地留货。高品质配件即使完成了工单，也可能还需等待对应品质的成品。

### 工坊参数

工匠接单、寻路、制作和交货由 Rust 结算。常量使用挂载路径 `stonehearth/data/constants.json`，扩展可以用静态补丁或 DLL 定义回调调整。

| 定义位置 | 使用方式 |
| --- | --- |
| `constants.crafting.DEFAULT_MAX_CRAFT_ORDERS` | 每个城镇、每个职业独立计算手动订单上限，默认为 200。开工申请仍可排单 |
| `constants.crafting.SEARCH_FOR_INGREDIENTS_TIMEOUT` 和 `RECONSIDER_ORDERS_COOLDOWN` | 寻找原料的期限和整队受阻后的复查间隔。原版为 `45m+5m` 和 `30m+5m`，加号后表示随机浮动的上限 |
| `constants.crafting.GAME_TIME_PER_EFFORT` 和 `secs_per_work_unit` | 配方有 `effort` 时按工作量和居民状态计算。只有 `work_units` 时按动作时长计算，优先取配方的 `work_effect`，其次取职业的 `crafter.work_effect` |
| `constants.crafting.ITEM_QUALITY_CHANCES` 和 `sh_core:workshop` 的 `guild_quality_chances` | 普通城镇和有工会加成的城镇各用一张表。每行对应一级，每项为品质编号和概率。每行从普通品质 1 开始，编号递增，最高 4，概率和等于 1。替换整张表要用 `mixintypes` 指定 `override` |
| `sh_core:workshop` 的 `level_quality_bonus` 和 `constants.attribute_effects.INSPIRATION_QUALITY_CHANCE_MODIFIER` | 先按工匠等级高于配方的级数乘算，再为普通以上各档加入灵感加成 |
| `sh_core:workshop` 的 `delivery_wait_minutes` 和 `output_box_distance_factor` | 找不到可达仓位时等待的游戏分钟数，以及输出箱参与选址时使用的距离倍率。默认等待 2 分钟，输出箱按一半距离参与比较 |
| `sh_core:workshop` 的 `geomancer_unlocks` | 地术师就职时给本城解锁的配方编号，格式为职业短键加配方短键，例如 `mason:golem_parts`。已解锁的配方不会因改动表格被撤销 |

魔像在 `sh_core:resources` 显式登记，即使实体位于怪物目录，也可作为配方产物、库存和交易报酬。标记 `"golem": true` 的条目必须有可放置模型、正整数生命值和支持的初始职业。实体的 `stonehearth:job.initial_job` 使用 `stonehearth:jobs:npc:harvester`、`stonehearth:jobs:npc:miner` 或 `stonehearth:jobs:npc:restocker`，分别执行采集与农田收获、挖矿、搬运。任务分派与实物交接由 Rust 执行。

实体的 `stonehearth:item_placement_limit.tag` 为 `golem` 时占用名额。地术师从当前王国的 `level_data` 读取已获得的最后一个 `increase_max_golems` 天赋，其 `max_num_golems` 是该地术师能提供的名额总数。同一人的各档数值不累加。奖励版石虫没有这项限制。

召唤石在实体数据中声明 `stonehearth:placement.tag` 为 `summon_stone`，并在 `stonehearth:entity_forms` 中声明地面放置和背包模型。地标可把 `stonehearth:landmark.landmark` 放在预览实体上。规则地块读取 `size` 与 `tag` 或 `is_mimic`。模型地标读取 `brush`、可选的 `brush_mask`、统一缩放系数 `scale`、三轴偏移 `translation` 和整九十度旋转 `rotation`。颜色表沿用 `stonehearth:landmark_blocks`。未在颜色表登记的 RGB 保留为外观，优先使用遮罩指定的底材，无底材时使用泥土。

实体色的 `loot_bag` 可以指向单个实体，也可像 `stonehearth:loot_bag:temperate:tree_random` 一样使用单组、单次抽取的树种表。每个位置按 `weight` 选一个候选，再判断 `placement_chance`。数值 `facing` 跟随画刷方向偏转，`random` 从四个直角朝向中抽取。`force_iconic` 指定掉落实物。`fill_voxel_with_water` 和 `fill_voxel_with_low_water` 决定该格的初始水位。现阶段支持可采集植株、已登记摆件和资源，敌对单位、特殊剧情实体和多组复杂地标掉落表尚未完整支持。

地标植物读取 `stonehearth:resource_node` 或 `stonehearth:renewable_resource_node`。固定产物与 `resource_loot_table.entries` 的额外掉落分别结算。每组读取 `num_rolls.min` 和 `num_rolls.max`，每次按权重抽一项。空 URI 代表没有额外产物。物种目录由实体颜色和候选 URI 的稳定顺序确定，改变目录会影响存档和联机校验。

客户端和服务端在加载阶段将画刷编译成按材质分组的局部格，选址、转向和施法使用相同坐标。联机定义摘要包含地术参数、生成格和水石引用。持续铺设由 `stonehearth:terrain_patch` 的 `terrain_tag` 或 `mimic_tag`、`max_blocks`、`interval` 决定。`max_blocks` 统计检查过的位置，绕开障碍也会消耗一个位置。

要让工匠多等一分钟，可对 `sh_core:workshop` 合并 `{"delivery_wait_minutes":3}`。要把手动订单上限设为 100，可对 `stonehearth/data/constants.json` 合并 `{"constants":{"crafting":{"DEFAULT_MAX_CRAFT_ORDERS":100}}}`。

## 宝箱与金罐

在物品目录登记场景模型与碰撞区域。实体的命令列表须含 `stonehearth:commands:open_loot`，并有 `stonehearth:loot_drops.entries`。这类实体由地标、天气或营地放置，不能作为普通家具建造或搬迁。`sh_core:treasure` 的 `currency` 指定直接入账的物品，`lucky_pot` 指定彩虹金罐，`scatter` 给出散落半径的下限与上限。

每个奖励组独立执行。`roll_type` 默认为 `some_of`，每次按 `weight` 有放回地抽一项。`each_of` 每次给出组内所有物品。组和条目的 `num_rolls` 分别指定抽取次数与单项数量，可填整数或包含 `min`、`max` 的区间，省略时取 1。空 URI 代表空奖。把条目的 `type` 设为 `bag` 可以嵌套奖励包。加载时检查物品引用和循环引用。

`camps` 中的键对应已有的五种营地事件。建营事件从 `create_camp_info.pieces.loot_chest` 读取偏移、角度和部件文件。设有 `on_clear` 的战后事件从 `script_info.data` 读取位置和奖励。普通部件使用物品自己的掉落表，`loot_chests` 中的专属表按生成时城镇净值选取已达到的最高 `net_worth_threshold`。营地键、门槛和宝箱 URI 会存入目录校验信息，调整已有档位的掉落内容不改变该档位的标识。

## 开局物资和站位

修改 [sh_core:embark](../assets/core/data/defs/embark.json) 可调整落旗后的站位和投放范围。坐标为相对旗帜的水平偏移，半径为包含两端的格数区间。

| 字段 | 用法 |
| --- | --- |
| `citizen_offsets` | 按名册顺序填写 `[x, z]`。额外队员或原位置受阻的居民在周围另找空位 |
| `citizen_radius` | 备用站位优先范围，默认 3 至 7 格。原定位置不得超过最大半径 |
| `starting_resource_count` | 王国基础原料件数，先按名册顺序每人携带一件，多出的放在地面 |
| `pack_radius` | 开局物资和远征货物落地范围，默认 0 至 5 格 |
| `gift_radius` | 建城和炉火贺礼发放范围，默认 1 至 3 格 |

信物和原料继续从王国人口定义的 `starting_talisman`、`starting_resource` 解析。开局包从对应的 `data/loadouts/loadouts.json` 读取，物品和金币都用 `content` 中的 `amount`，按 `ordinal` 排列。物资包和贺礼表会参与联机校验。

## 城镇选择与试炼

可以用静态补丁修改对应王国的 `data/gm/campaigns/town_progression/arcs/trigger/town_progression/encounters/` 下已挂入战役的节点。加载时按战役的王国条件匹配，三国各有三条炉火和三条纪念碑路线。

- `town_founding`、`hearth_choice`、`shrine_choice` 的 `town_upgrade_choice_info.choices` 控制选项图文和 `sort_order`。保留原有选项键，调整显示顺序不会改变其奖励编号。
- `town_founding_food_donation` 的 `donation_dialog_info` 支持 `loot_table`、`donation_gold`、`expiration_timeout` 和领取或拒绝选项。只有 `accept` 会发货。炉火预告从 `hearth_foreshadow_gift` 的 `donation_info.loot_table` 直接抽取物资。
- `delay_before_hearth_choice` 的 `wait_for_requirements_met_info` 控制最低天数、最低净值和 `recheck_delay`。复查周期支持单个时长或基础时长加随机范围，如 `9h + 3h`。
- 炉火和纪念碑选项的 `out_edge` 指向任务。修改 `delivery_quest_info.requirements` 可调整幸福值、金币持有或交易额、职业等级、净值、品质、物品和已放置设施。每条路线最多一项品质要求，范围为 1 到 4。试炼的 `give_material` 目前支持 `prepared_food`，`give_item` 要引用可出售的物品，两者均要求 `keep_items` 为真。
- 升级节点的 `town_upgrade_info` 提供诏书及设施替换关系。三级任务的 `placed_item.uri` 必须与 `old_facility_uri` 一致。升级条件、邀请周期和设施引用参与联机校验。接取时会记录要求的数量，调整试炼定义前请先完成或放弃进行中的试炼。

## 加载期修改定义

在原生 Def 绑定表中声明 `definition` 目标，处理器从 `subject` 读取合并后的目标 JSON，再用 `PATCH_DEF` 提交单个对象。

## 只用 JSON 实现收获奖励

在 `mods/garden_bonus/manifest.json` 中声明规则文件。这个例子只依赖项目已有的作物和物品。

```json
{
  "info": { "name": "田园奖励", "namespace": "garden_bonus", "version": 1 },
  "event_rules": "file(data/event_rules.json)"
}
```

在同一模组的 `data/event_rules.json` 放入数组。每收获五格胡萝卜，在第五格附近放置一篮浆果。

```json
[
  {
    "id": "carrot_bonus",
    "event": "crop_harvested",
    "crop": "carrot",
    "every": 5,
    "resource": "berry",
    "count": 1
  }
]
```

| 字段 | 约定 |
| --- | --- |
| `id` | 同一模组内唯一，非空，不含冒号。存档以命名空间和此编号保存进度，改名会开始一条新进度 |
| `event` | `harvest_complete` 野外采集、`crop_grown` 作物成熟、`crop_harvested` 农田收获、`building_completed` 建筑完工、`furniture_built` 家具建成、`item_crafted` 制作完成，或下表中的结算事件 |
| `crop` | 可选。只用于两个作物事件。省略时合并累计所有作物 |
| `every` | 大于零的整数。填 1 表示每次触发 |
| `resource` | 已注册的物品短键或完整 URI |
| `count` | 每次放置 1 到 24 件 |

同一规则在整个世界内累计，所有城镇共享进度。触发位置来自事件，按模组加载顺序和文件顺序结算。附近没有可用空地时会记录实际放置数量。事件规则目前只支持额外掉落。

| 结算事件 | 何时计数 | 掉落位置 |
| --- | --- | --- |
| `enemy_defeated` | 每个被击败的敌人计一次 | 敌人倒下处 |
| `town_tier_up` | 玩家成功举行一次城镇晋升仪式 | 晋升城镇的营火附近 |

资源名和条件会在加载阶段检查。一条规则无法解析时，同文件的其他条目也不挂载。可在模组管理器的「规则与补丁」中查看已生效数量，在诊断页查看错误。

## 运行期计数和进度

DLL 事件回调使用 `GET`、`SET`、`PUT_TEXT` 和 `AFTER`。计数与文本随存档和联机快照同步，定时器由权威端恢复。跨包同名键会自动隔离。回调成功后应用排队的世界变更。Windows 原生 DLL 与游戏使用相同的系统权限，请只加载可信内容。

## 启用和更新模组

首次启动没有 `mods_config.json` 时，程序固定启用两个核心包，并启用发现的官方基础包。社区示例需要手动启用。请只在项目的 `mods/` 目录放置可信内容。保存过加载顺序后，新发现的包会列在未启用一侧。读取配置出错时，错误消息会给出文件路径和原因。

点击「重新扫描」只刷新磁盘清单和草稿。生成示例模组也只把它放进草稿。请在管理器内查看依赖诊断、调整启用顺序，再点「保存并热重载」。应用失败时保留上一份配置。

## 按存档恢复模组顺序

1. 在主菜单打开读档窗口，选中一个存档，点击「模组清单」或「查看模组差异」。
2. 对照存档和本机版本，查看哪些模组未安装、未启用、顺序变化或额外启用。缺失的包需要先安装到本机，再点「重新扫描」。
3. 点击「载入模组草稿」，核对管理器中的清单。草稿按存档顺序排列，本机额外启用的模组会移到未启用一侧。版本不同的包采用本机版本。请按需调整后保存并热重载。
4. 关闭管理器回到存档列表，选中原存档读取。局内可以查看差异，重排物品或作物编号需要先返回主菜单。

清单只记录实际挂载的模组命名空间、声明版本和顺序，不包含本机路径、DLL 或资源。没有清单的存档不显示此按钮。清单相同也可能存在未更改版本号的文件差异。

## 存档与联机

[SDK 手册](../ModSDK/README.md)列出了存档格式和联机协议。扩展职业的标识和类型会与存档目录校对。联机双方的模组顺序、版本、定义、原生 DLL 和源码补丁需要一致。
