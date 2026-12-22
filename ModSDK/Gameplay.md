# 玩法查询、工作与事件

DLL 的声明、绑定和调用约定见[原生入口](README.md#原生入口)。本页说明各类回调可以读取的数据和可以提交的操作。

## 从枪手开始

先按 [使用说明](gunner/README.md) 生成示例。[清单](gunner/manifest.json) 指定 DLL、战技、组件和最低 API 等级。[原生定义](gunner/data/native.json) 将人物窗口、玩家指令、命中事件和伤害补丁绑定到 [Rust 源码](gunner/src/lib.rs) 中的四个函数。

## 调用阶段

| 回调 | 可用操作 |
| --- | --- |
| `definition` | `subject` 是合并后的目标 JSON。`read_string(":aliases")` 返回排序后的 JSON 别名数组。传入其他定义的完整别名可读合并结果。`PATCH_DEF` 只写当前目标，每次最多提交一次 |
| `ui` | `GET`、`QUERY`、选取对象、字段、`CAN_WORK`、[界面控件](UI.md) 与 `UI_ACTION`。在客户端读取上次同步的数据 |
| `action`、`work`、`timer`、`story` 和世界事件 | 房主或独立服务端查询并提交玩法命令。`owner` 表示执行城镇 |
| 数值前后置 | 只通过 `Call` 中提供的数值和标识运算，不能调用世界服务 |

`send(op, a, b, n)` 接收两个 UTF-8 字符串和一个整数。省略的文本用 `""`，省略的整数用 0。无效请求返回 `INVALID`。数值字段可以合法地等于零。读取文本时缺失字段返回空字符串。C 接口使用 [sh_mod.h](include/sh_mod.h) 中同名的 `SH_` 常量。

## 查询和选择对象

`QUERY` 的 `a` 填查询名。`api_level` 返回宿主提供的接口等级，`ticks_per_second` 返回每个模拟秒的步数。`town_citizens`、`gold`、`tier`、`alert` 属于执行城镇。`stock` 的 `b` 填物品短键或 URI，返回本城可领取的实物数量，排除已预约货物。`can_learn` 的 `b` 填配方 ID，返回本城是否能学习。检查可用材料时使用 `stock`。

`SELECT` 按标识选取，`SELECT_NTH` 按从 0 开始的序号选取。成功返回 1，找不到时返回 0 并清空选择。选择只在本次回调中有效。保存居民编号和稳定标识，避免用目录序号跨存档引用。

| `a` | `SELECT` 的 `b` 和 `n` | `SELECT_NTH` 的 `b` 和 `n` | 枚举长度 |
| --- | --- | --- | --- |
| `citizen` | 空，居民编号 | 空，本城序号 | `QUERY town_citizens` |
| `hostile` | 空，敌人编号 | 空，本城可见敌人序号 | `QUERY hostiles` |
| `skill` | 技能名，0 | 空，技能序号 | `QUERY skills` |
| `status` | 状态名，0 | 空，状态序号 | `QUERY statuses` |
| `building` | 空，建筑编号 | 空，本城序号 | `QUERY town_buildings` |
| `furniture` | 空，家具编号 | 空，本城已安装家具序号 | `QUERY furniture` |
| `object` | 空，实物编号 | 空，本城可查询实物序号 | `QUERY objects`，范围见 [实体组件](Components.md) |
| `item` | 短键或 URI，0 | 空，物品序号 | `QUERY resources` |
| `crop` | 短键或 URI，0 | 空，作物序号 | `QUERY crops` |
| `job` | 完整职业别名，0 | 空，职业序号 | `QUERY jobs` |
| `recipe` | 配方 ID，职业序号 | 完整职业别名，配方序号 | 选中职业后读 `FIELD recipes`，只含本城已开放的配方 |
| `work` | 本包工作局部名，0 | 空，全局工作序号 | `QUERY work_count` |
| `station` | 本包工作局部名，工位实体编号 | 本包工作局部名，工位序号 | 选中工作后读 `FIELD stations`，包括已占用和暂不可达的本城等效设备 |

Rust 提供 `select_entity`、`select_citizen`、`select_def`、`select_nth`、`field` 辅助方法。以下代码放在宿主回调中，`f` 为借用的 `&Call`。

```rust
unsafe {
    if f.select_citizen(f.actor) && f.field("can_level") == Some(1) {
        let name = f.read_string(":name").unwrap_or_default();
        let wood = f.send(QUERY, "stock", "wood", 0);
        f.send(UI_LABEL, "", &format!("{name} · 可用木材 {wood}"), 0);
    }
}
```

用 `send(FIELD, "字段名", "", 0)` 取整数，用 `read_string(":字段名")` 取文本。布尔值为 0 或 1。人物坐标向下取整，当前经验舍去小数，生命和需求取整。

| 对象 | 整数字段 | 文本字段 |
| --- | --- | --- |
| 居民 | `id owner job level xp xp_next can_level highest_level mind body spirit diligence diligence_bonus hp max_hp energy sleepiness happiness incapacitated x y z work_remaining work_ticks work_station work_delivered work_required` | `name job status work work_phase` |
| 物品 | `index worth stock` | `name uri key icon` |
| 作物 | `index min_level stages` | `name uri key icon description product` |
| 职业 | `index combat crafter max_level staff highest_level recipes orders` | `uri name icon` |
| 配方 | `job min_level worth inputs outputs input_amount output_amount work_ms` | `id job name description icon workshop category` |
| 工作 | `ticks min_level param stations units inputs outputs input_amount output_amount` | `id job name description station` |
| 工位 | `id owner x y z` | `uri name icon` |

- 居民的 `highest_level` 用 `b` 指定完整职业别名。`xp_next` 为当前等级升级所需的完整经验。`:work` 为当前模组工作完整 ID，空闲时为空。
- 配方原料和产物从 0 编号。`input_amount` 和 `output_amount` 用 `n` 指定序号。`:ingredient/0` 是原料显示名，`:input/0` 是指定物品 URI，`:material/0` 是材料类别，`:output/0` 是产物 URI。类别原料可以没有固定的物品 URI。
- 工作的 `:station` 为要求的工位 URI。`stations` 为已安装且可列出的工位数量，选中工位后读 `FIELD id` 得到实体编号。`units` 为原料总件数。`inputs` 和 `outputs` 为配料与产物行数，每行用 `:input/0`、`:output/0` 等读取 URI，数量用 `input_amount`、`output_amount` 的 `n` 指定行号。
- 居民的 `work_station` 为实际占用的工位编号，无工位时为 0。`work_delivered` 和 `work_required` 为已交付和所需件数。`:work_phase` 依次可能为 `prepare`、`fetch`、`pickup`、`travel`、`deliver`、`work`、`settle`。取料与交付可以重复多趟。`work_remaining` 只在实际操作阶段减少。
- 工作的 `param` 用 `n` 指定 `params` 的 0 至 3 号值，查询时截为整数。结算回调可从 `Call.params` 读取原始浮点数。

选中居民后，`:mainhand` 返回已穿戴或职业配发的主手名称。`FIELD` 查询 `attack_power`、`attack_range`、`armor_pierce_pct` 分别得到四舍五入后的攻击、射程和穿甲百分比。`volley` 表示自定义主手每轮发射的弹丸数。

## 跨地图队伍

接口等级 9 的 `action` 回调可以临时把本城居民移到独立地图。每个操作标识、每个城镇分别托管一支队伍，客户端只能通过 `UI_ACTION` 请求行动。用 `FIELD can_leave` 核对出发资格，`FIELD defense` 可查询当前防御。

| 命令 | a | b | n |
| --- | --- | --- | --- |
| `MAP_DEPART` | 居民编号 JSON 数组，例如 `[6,9]` | 非空的地图状态文本 | 0 |
| `MAP_RETURN` | 编号、剩余生命的 JSON 数组，例如 `[[6,80],[9,13]]` | 空 | 每人获得的职业经验 |

出发时须已落营、名单无重复且仍有居民留守。宿主清理工作、预约和手持货物，装备随原居民保留。模组通过同次回调的 `TAKE` 支付费用。两项命令都只在返回 1 且回调成功时结算，每次回调限一次迁移，不能混用交货、放弃委托或机器取料。

若入口为 `my_pack:visit`，地图状态自动保存在本包 `visit/{owner}`。用 `read_string` 查询，用 `PUT_TEXT` 在后续操作中更新。状态随存档、快照和联机增量同步。不要在出发和返城回调中另行写这个键。服务端从持久状态计算结果，禁止直接采用客户端传入的生命或战利品。

返城名单必须恰好包含全部原居民，生命为正整数，上限取实际生命上限。宿主归还居民后清空地图状态。禁用提供操作入口的模组之前须先返城。

## 后台地图结算

需要定时推进外派地图的原生模组应声明 `native.min_api = 10`。在本包已有 `my_pack:visit` 操作入口的情况下，可以这样绑定后台回调。

```json
{
  "id": "my_pack:progress",
  "target": "map_tick",
  "method": "progress",
  "subject": "my_pack:visit"
}
```

`subject` 必须指向同一命名空间的 `action` 完整标识。队伍驻留期间，房主或独立服务端按每张地图约一秒一次的模拟频率调用处理器。暂停和所属玩家离线期间不累计时间。返回城镇视图后，外派队伍仍然继续结算。

`owner` 是城镇所属玩家，`actor` 是队内一名居民的持久编号，`args[0]` 是人数，`input` 是这次合并的模拟秒数。用 `read_string` 读取本包的 `visit/{owner}`，根据这段时间更新进度并通过 `PUT_TEXT` 提交。出发与返城仍由 `action` 处理。按回合推进的模组可以省略这个绑定。

## 批量地图图层

`native.min_api = 11` 的扩展可以注册 `map_columns`，可选的 `subject` 限制为某个群系的完整标识。只有启用提供者的城镇才会挂载外部地形图层。原地图的采集、建造、挖矿和寻路范围不变。

```json
{ "id": "frontier:uplands", "target": "map_columns", "method": "uplands" }
```

`input` 为世界种子。`args` 依次传入区域原点 X、Z、水位和最高允许的地形高度。调用 `map_columns()` 或服务号 `SH_MAP_COLUMNS` 得到 4096 个 `MapColumn`。索引由局部 Z 乘以 64 再加局部 X 得到。每列的 `distance` 是与城镇边界的水平格距，`edge` 是最近边缘的地面高度。跳过距离为零的列，其他列填写 `height`、`surface`、`soil`、`rock`、`depth`。三种材质必须是有效的实心地形编号。

回调会在后台生成线程和镜头查询期间执行，必须可并发、结果确定，返回 `CONTINUE`。不得跨调用保留缓冲区。图层仅供观察和漫步，不接受持久编辑。不要重用城镇命令回调修改模拟状态。

原生包可以保留清单中的逻辑文件名 `bin/example.dll`。Windows、Linux 和 macOS 分别部署同名的 `.dll`、`.so` 和 `.dylib`。Linux 和 macOS 上将 Cargo 产物名的 `lib` 前缀去掉。每个平台需要单独编译，玩家仍须明确授予信任。

## 工作与结算

```json
{
  "id": "my_pack:saw",
  "target": "work",
  "method": "finished",
  "subject": "stonehearth:jobs:carpenter",
  "label": "练习锯切",
  "params": [65, 0, 0, 0],
  "work": {
    "station": "stonehearth:carpenter:workbench",
    "inputs": [{"item": "wood", "count": 3}],
    "outputs": [{"item": "stonehearth:furniture:simple_wooden_chair", "count": 1}],
    "ticks": 400, "min_level": 1, "animation": "saw"
  }
}
```

`ticks` 必须为正整数，`animation` 可选 `fiddle`、`work`、`saw`。省略 `subject` 时允许各职业参加。`params` 的含义由作者指定，示例用第一项表示基础经验。只有本包可以发起和取消自己的工作。

### 工位、寻路与原料

1. `station` 填可放置的家具 URI。自动模式按距离、实体编号选择可达的空闲设备，遵循等效工作台规则。指定工位时只尝试该编号。普通工单和模组工作共享工位占用。省略 `station` 时居民返回出发格交付，若也未指定 `inputs` 则直接原地开工。
2. `inputs` 使用具体物品 URI 或短键，`count` 为正整数。相同物品的多行会合并。开工检查本城库存与通路，逐趟预约和领取实物。出发前尚未预约的原料仍可被其他居民领取。货源来自地面或箱柜，居民到达后会复核距离、归属和剩余货物。
3. 行走时封路会触发重新规划。警报、关闭本职、取消、工位消失或取不到材料会中断，释放预约并将手中及工作点上的剩余物品退还场景。过期食材按已有腐坏规则处理。
4. 正常完成时仅调用一次工作绑定。成功提交后，宿主统一消耗已送达的物品，并处理 `outputs` 和回调追加的产物。失败时退回材料。**请勿对 `inputs` 中的材料再次调用 `TAKE`。**
5. `outputs` 声明固定实物。额外掉落可在工作回调中调用 `WORK_PRODUCT`。每行数量为 1 至 65535，经过 `craft_yield` 计算。可变品质、匠人署名、保质期与工坊制作共用规则，成品放在工作点附近并触发 `craft_completed`。职业经验由模组按需调用 `AWARD_XP` 发放。

炮台装填用 `work.load_gizmo` 指定成品，必须提供空底座 `station` 和实物 `inputs`。这类工作按底座原物品精确匹配，完成后直接切换已放置的实体。详见[空底座和装填](Combat.md#空底座和装填)。

工作可在 `work.auto` 中声明自动派工条件。`START_WORK` 是直接指令，仍检查居民、职业、工位和材料，不受自动安排的时段、优先级和库存目标限制。居民字段 `work_automatic` 表示当前工作是否由自动派工启动。

`WORK_STATUS` 帮助窗口解释无法开始的原因。返回值为 `WORK_READY`、`WORK_UNAVAILABLE`、`WORK_ROLE`、`WORK_NO_STATION`、`WORK_BUSY`、`WORK_BLOCKED`、`WORK_MISSING_INPUT`、`WORK_MISSING_FUEL`，依次表示可开始、居民不可用、职业或等级不符、没有匹配设备、工位忙、通路受阻、材料不足、[燃料不足](Fuel.md)。界面预览按连通区判断，不会锁定设备或执行完整寻路。服务端提交时重新核对，由 Rust 调度器按寻路预算推进。

| 操作 | `a` | `b` | `n` |
| --- | --- | --- | --- |
| `CAN_WORK`、`WORK_STATUS` | 本包工作局部名 | 可选工位编号的十进制字符串 | 居民编号，前者返回 0 或 1，后者返回具体状态 |
| `START_WORK` | 本包工作局部名 | 可选工位编号的十进制字符串 | 本城居民编号，同一回调每人最多一条工作指令 |
| `CANCEL_WORK` | 本包工作局部名 | | 居民编号，须与正在执行的工作匹配 |
| `WORK_PRODUCT` | 物品键或 URI | | 追加的基础产量，仅工作完成回调可用 |
| `TAKE` | 物品键或 URI | | 正整数数量，扣除可领取的实物 |
| `CHANGE_GOLD` | | | 正数增加，负数扣除，余额须在 `u32` 范围内 |
| `AWARD_XP` | | | 给已选居民的正整数基础经验，经过倍率、数值补丁和正常升级流程 |
| `UNLOCK_RECIPE` | 配方 ID | | 只允许学习本王国尚未学会的手动解锁配方 |
| `ENQUEUE_CRAFT` | 生产职业完整别名 | 已解锁配方 ID | 定量制作批数，遵守本城队列容量和既有批量上限 |
| `TOWN_BULLETIN` | 标题 | 正文 | 仅当前城镇可见 |
| `AFTER` | 本包定时器局部名 | 可选回调文本 | 延迟模拟步数，最少 1 步 |
| `CANCEL_TIMER` | 本包定时器局部名 | 可选匹配文本，留空匹配全部 | 0 |

工作要求居民空闲或正在火边休息，开启职业工作，没有外派、转职、警报、对话或待交付的货物。`CAN_WORK` 只判断引擎条件。请在服务端另行检查自定义费用、冷却时间、玩家参数和职业成长条件。`remote: true` 才允许客机调用对应 `action`。`CITIZEN`、`CAMP`、`GONG` 和 `SEASON` 仅限 `owner = 0`。

- 写操作返回 1 表示已排队，业务条件不满足返回 0，参数错误返回 `INVALID`。`TAKE`、`CHANGE_GOLD`、`AWARD_XP`、`WORK_PRODUCT`、开始或取消工作、排单和解锁中任一项未获批准，宿主会丢弃这次回调的整组命令。可预期的条件分支请先查余额、资格或解锁情况，再提交写操作。
- `stock` 和 `gold` 会扣除同一回调暂存的费用。其他玩法变化在回调成功提交后可见。请在下次回调为刚学会的配方下单。`DROP` 的物资落地后才计入库存。
- 返回 `ERROR` 会放弃这次尚未提交的命令。不会撤销前一次回调、已过去的工时或 DLL 自己写入的文件。开始工作时自行扣除的材料不会在打断后自动退还。示例用 `inputs` 交给引擎处理原料交接与退料。
- 定时器保存完整 ID、`owner`、`actor` 和文本。到期时 `subject` 为预约文本，留空时使用定时器 Def 的 `subject`。撤销只作用于同一包、同一城镇、同一触发对象的待执行预约。已经取出的同一批到期回调仍会执行。

按步骤安排动作、移动与结算见 [分步任务](WorkSteps.md)。施放技能、查询状态和处理战斗通知见 [战斗接口](Combat.md)。

## 药品品质

物品的 `entity_data.stonehearth:consumable` 可以用 `consumable_qualities` 为普通、精良、优秀、大师品质依次指定恢复量。数组最多四项。省略数组时，各品质沿用顶层值。缺档或 `null` 沿用最近的较低有效档位。选定档位后，未填写的字段继承顶层值，明确填写的 `0` 保持为零。

```json
{
  "script": "stonehearth:consumables:scripts:heal_target",
  "health_healed": 20,
  "guts_healed": 1,
  "consumable_qualities": [null, {"health_healed": 35}, {"health_healed": 60, "guts_healed": 0}]
}
```

示例中精良药恢复 35 点生命或 1 点意志，优秀和大师药只恢复 60 点生命。生命和意志按患者是否倒地择一结算。未写顶层数值时生命默认为 0，`heal_target` 的意志默认为 1，其他脚本为 0。库存选药、预估疗效和结算使用实物品质。

## 事件参数

标识可用于 `subject` 筛选。带有具体城镇的事件会填写 `owner`。只有订阅的事件才会投递给 DLL。

| `target` | 字段 |
| --- | --- |
| `work` | `subject` 为职业别名，`actor` 为居民编号，`level` 为职业等级，`input` 为主工作声明的工时步数，`args[0]` 为工位编号或 0，`args[1]` 为实际交付的原料总件数，`args[2]` 为 1 表示自动派工，`args[3]` 为最后步骤序号 |
| `work_step` | `subject` 为步骤 ID，`actor` 为居民编号，`input` 为本步工时，`args` 同上，序号为当前步骤 |
| `work_planner` | 每两秒模拟时间按城镇执行，`subject` 为配置的职业别名或空，`input` 为本城匹配人数，`actor` 为 0 |
| `citizen_level_up`、`citizen_promoted`、`craft_completed` | `subject` 为职业别名，`actor` 为当事人编号，`level` 为事件发生时的职业等级 |
| `crop_harvested` | `subject` 为作物 URI，`owner` 为农田所属城镇，`actor` 为采收者编号，外派时采收者可属于另一城镇 |
| `craft_completed` 的成品 | `args[2]` 等于 1 表示有实物。`args[0]` 为可选择的实物编号，0 表示没有可用编号。`args[1]` 为当前目录的物品序号。每件成品各派发一次 |
| `building_placed`、`building_completed`、`furniture_built` | `owner` 为所属城镇，`actor` 为建筑或家具编号。转为树苗等其他实体时，家具选择可能失败 |
| `component_changed` | `subject` 为完整组件名，`actor` 为实体编号，`args[0]` 为实体种类，`input` 为变更类型 |
| `gear_equipped` | `subject` 为穿戴物品 URI，`actor` 为居民编号 |
| `cleric_healed` | `actor` 为接受治疗者编号，`input` 为实际恢复量，`args[0]` 为是否来自光环 |
| `town_tier_up`、`town_alert_toggled` | 前者在 `level` 提供新阶级，后者在 `input` 提供警报开关 |
| `shop_traded` | `subject` 为 `buy` 或 `sell`，`input` 为本次操作是否成功。`actor` 为来访编号，`args` 含件数、总金额和物品序号，见[商人与委托](Encounters.md) |
| `quest_accepted`、`quest_completed`、`quest_failed` | `actor` 为任务编号，完成时 `input` 为是否史诗任务。没有对应任务的剧情提示可能提供编号 0 |
| `weather_changed` | `subject` 为天气翻译键，`input` 为天气序号 |

更换工作标识、顺序、职业要求、最低等级、工时、工位或投入产出会改变工作目录。读档和世界热重载会核对目录，防止进行中的工作指向别的处理器。联机各端需使用相同的定义、模组顺序与 DLL。
