# 职业 AI 与自动派工 · API 5

自定义职业可以在空闲时主动接工作。作者在工作 Def 中指定候选条件、优先级、设备和产出。Rust 调度器负责挑选工作、预约工位、寻路、交付、打断和退料。需要按城镇情况动态调整任务时，DLL 可以在 `work_planner`、玩家操作、剧情或其他事件中写入居民组件。

自动派工最低需要 `native.min_api` 5，入口沿用 ABI 1。[分步任务](WorkSteps.md) 需要 API 6。

## 为工作添加自动规则

在已有的 `target: "work"` 绑定中使用完整的职业别名作为 `subject`。扩展职业与本体职业使用同一机制。下面是一条可独立使用的固定优先级规则，放入该工作已有的 `work` 对象中即可。它不依赖计划器。

```json
{
  "auto": {
    "stage": "profession",
    "priority": 30,
    "hours": [8, 18],
    "max_active": 2,
    "cooldown_ticks": 400
  }
}
```

省略 `auto` 时，工作仍可由 DLL 调用 `START_WORK` 直接安排。自动和直接安排使用相同的工作定义与完工处理器。直接安排也要经过归属、职业、等级、空闲状态、职业开关、警报、工位、通路和原料检查。时段、优先级、自动冷却、开工人数和库存目标仅用于自动筛选。需要限制玩家直接操作时，在 `action` 回调中再核对相应条件。

| `work.auto` 字段 | 用法 |
| --- | --- |
| `stage` | 必填。`profession` 在工坊订单和畜牧等专业任务之后、一般采集和搬运之前尝试。`idle` 在常规工作未分配成功时尝试。撤离、救援、警戒、队伍指令等仍然优先 |
| `priority` | 必填。可填正整数，或指定居民数值字段。动态值小于或等于 0、所需手动组件未挂载时停用 |
| `hours` | 可省略。`[开始小时, 结束小时]` 包含开始、不含结束。起点为 0 至 23，终点为 0 至 24，两者不能相同。`[20, 6]` 可安排跨夜工作 |
| `cooldown_ticks` | 同一居民与同一工作的冷却步数，默认 0。自动工作完成、取消或被中断后开始计时。暂停时不流逝，存档和联机会保留截止时间 |
| `max_active` | 本城该工作允许自动开工的并行人数。已在执行的手动工作也计入。省略时不限制人数 |
| `can_level` | 为 true 时只给当前职业仍能升级的居民派工 |
| `station_from` | 指向居民数值字段，要求已有 `work.station`。0 表示自动选择，正数锁定指定工位编号。指定工位失效时跳过该任务 |
| `when` | 数值条件数组，所有条件须同时满足。每项指定 `value` 和包含边界的 `min`、`max` 中至少一个 |
| `maintain` | 物品和正整数数量。物品必须在 `work.outputs` 中有固定产出。达到目标时跳过自动开工 |

同一阶段按居民实际优先级从高到低尝试。优先级相同则沿用 `work` 的绑定顺序，受各模组的 `before`、`after`、绑定 `priority` 和加载顺序影响。工作被占用、缺料或不满足条件时继续尝试其他候选。规则在接单时判断。变更权重或结束工作时段不会自动取消在途工作，立即中断可用 `CANCEL_WORK`。

## 用组件控制居民的选择

假设木匠的组件保存了工位与练习优先级，可以将锯切工作配置为按库存补货。

```json
{
  "stage": "idle",
  "priority": {"component": "training", "field": "saw_priority"},
  "hours": [8, 18], "cooldown_ticks": 400, "can_level": true,
  "station_from": {"component": "training", "field": "station"},
  "when": [{"value": {"component": "training", "field": "enrolled"}, "min": 1}],
  "maintain": {"item": "stonehearth:furniture:simple_wooden_chair", "count": 2}
}
```

数值字段必须属于匹配该职业的居民组件。局部名使用本包命名空间，完整名称可以引用其他包的字段。组件只有所属包可以写入。未知职业、未声明的数值字段、无效时段和错误的库存目标会在加载时指出工作标识。字段类型与默认值参见 [实体组件](Components.md)。

### 城镇计划器

```json
{
  "id": "my_pack:plan", "target": "work_planner", "method": "plan",
  "subject": "stonehearth:jobs:carpenter", "params": [6, 20, 10, 0]
}
```

计划器由单机、房主或独立服务端调用。每个绑定每两秒模拟时间对每个有匹配居民的城镇调用一次。`owner` 是城镇编号，`actor` 为 0，`input` 为匹配人数。`subject` 为职业别名，留空时统计全城居民。`input` 不代表可立即派工的人数。

用 `QUERY town_citizens` 和 `SELECT_NTH citizen` 遍历本城，按职业或 `COMP_HAS` 筛选。示例只在有报名者时查询一次木材，只为分数变化的居民调用 `COMP_SET`。不同计划器按绑定顺序结算，后续处理器能读取此前已提交的变化。组件写入在下一轮派工时生效。

### 材料与补库存

同一轮自动派工按城镇记录在制任务。已接单但尚未预约的材料从可分配量中扣除，已预约、已拿到或已送达的材料不会再扣一次。实际取货仍按件预约。其他玩法消耗物资或道路发生变化时，工作可能中断并退料。

库存目标依据可领取的实物、在途模组工作的未领需求与预计固定产出计算。预计产量按 `outputs` 统计，普通工坊未来产量、DLL 临时追加产出和产量补丁未计入预测。目标控制是否开始下一批，最后一批可以超过目标。

## 通过 UI 和 DLL 查询

三项查询都使用 `f.send(操作, "saw", "", 居民编号)`。工作名为本包局部名，居民须属于本城。C 头文件使用 `SH_` 前缀。

| 操作 | 结果 |
| --- | --- |
| `AUTO_PRIORITY` | 当前配置的分数，未考虑时段、工位或库存 |
| `AUTO_WAIT` | 自动冷却剩余的模拟步数。用 `QUERY ticks_per_second` 换算为模拟秒 |
| `AUTO_STATUS` | 此项工作的可行性。沿用 [手动工作的状态码](Gameplay.md)，另有下列自动条件。预览不锁定人或设备，其他工作仍可能优先 |

`WORK_MANUAL` 表示没有自动规则，`WORK_DISABLED` 表示优先级已关闭，`WORK_OFF_SHIFT` 表示时段不符，`WORK_COOLDOWN` 表示冷却中，`WORK_LIMIT` 表示并行人数已满，`WORK_SATISFIED` 表示库存目标已满足，`WORK_CONDITION` 表示成长或组件条件不满足。

选中工作后，可用 `FIELD automatic`、`cooldown_ticks`、`max_active` 和 `:auto_stage` 查询规则。`max_active` 为 0 表示未设上限。设有目标库存时，`FIELD maintain` 读数量，`:maintain` 读物品 URI。选中居民后，`FIELD work_automatic` 为 1 表示当前正在执行自动工作。完工回调的 `args[2]` 同样提供该标记。
