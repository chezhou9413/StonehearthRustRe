# 自定义居民需求

API 2 支持由数据包声明居民需求。平时的衰减、挑选实物、预约、移动、使用和恢复由宿主完成。DLL 可按事件施加额外效果，也能在玩法回调内调整本包的需求。

## 配置示例

在模组清单顶层添加 `"need_defs": "file(data/needs.json)"`。示例假设包名为 `village`，已经注册单份果汁与净水物品。文件内容如下。

```json
[
  {
    "id": "village:thirst",
    "label": "水分",
    "maximum": 100,
    "initial": 80,
    "decay_per_hour": 5,
    "threshold": 35,
    "critical": 10,
    "consume_ticks": 40,
    "supplies": [
      { "item": "village:juice", "restore": 60 },
      { "item": "village:water", "restore": 40 }
    ]
  }
]
```

每项使用本包完整标识和非空名称，名称可用 `i18n(...)`。整数范围满足 `0 ≤ critical < threshold < maximum` 及 `0 ≤ initial ≤ maximum`。衰减可以为零，使用时长与恢复量均为正数。单个需求内每种物品只能列一次。仅由 DLL 控制恢复时可留空数组。

- 每个模拟整点按 `decay_per_hour` 结算一次，暂停时不衰减。魔像没有这些需求。把光标悬停在居民档案的生命图标上可查看当前值。
- 达到或低于 `threshold` 时与进食同级，达到或低于 `critical` 时与疲劳休息同级。居民先确认货源可达，再判断能否切换工作。警戒和明确的军事指令优先，救援能打断使用过程。
- 只选本城地面及可用箱柜里的完整实物。相同紧迫度按需求和物品声明顺序选择，其次比较保质期与距离。没有合适货源时继续其他工作，待冷却后重新检查。
- 居民在货源旁使用一件完整物品。最后一步才消耗并恢复数值，任务中断只释放预约。没有分杯或退还空容器的隐含效果。请将饮料定义成单份物品。

## 查询与事件

先选中本城居民。向 `FIELD` 的第二个文本参数传完整需求标识，可读 `need_level`、`need_max`、`need_threshold` 和 `need_critical`。例如 `f.send(FIELD, "need_level", "village:thirst", 0)`。构造体或找不到需求时返回 `INVALID`。

权威端回调使用 `f.send(NEED_ADD, "thirst", "", 10)` 调整本包需求，C 对应 `SH_NEED_ADD`。正负增量按命令顺序在回调成功后提交，最终值限制在零至上限。面板通过 [UI 操作](UI.md)发送玩家意图。

订阅 `need_changed` 可用完整标识筛选。跨档或成功使用物品时发出一条通知。居民从满值直接降至紧急只通知一次。同档衰减不产生回调。

| 字段 | 含义 |
| --- | --- |
| `subject`、`owner`、`actor` | 完整需求标识、城镇与居民编号 |
| `input`、`args[0]` | 新值与旧值 |
| `args[1]`、`args[2]` | 旧档与新档。0 正常、1 偏低、2 紧急 |
| `args[3]` | 本次使用的物品目录序号，其他变化为 −1。可通过 `SELECT_NTH` 查询物品，勿用序号持久引用 |

状态随世界保存，客机只读同步结果。改动需求目录、消耗品或规则后需新建世界。切勿在回调里对本次已消耗的物品重复执行 `TAKE`。

## 居民属性

需求条目可选填 `threshold_effect` 和 `critical_effect`。达到偏低或紧急阈值时，分别取该档的全部修正。例如 `"threshold_effect":{"diligence":-5,"work_rate_pct":-5}`。两档互斥，恢复到正常值后都不生效。限时效果用 [状态定义](Combat.md) 的 `resident` 声明，字段相同。

- `diligence`、`curiosity`、`inspiration`、`speed`、`courage`、`willpower`、`compassion`、`stamina` 和 `muscle` 按点数加到基础属性。查询 `FIELD diligence` 返回结算后的勤勉，`FIELD diligence_bonus` 只返回需求与状态提供的修正。两者均按最近整数返回。
- `happiness` 修正居民的心情基准，当前心情按已有压力规则向目标靠近。
- `work_rate_pct`、`experience_pct`、`calorie_burn_pct` 单位为百分点，各项按层相加。工作速率影响施工、采矿、采集及按工作量开出的新生产批次，最低为原速的 1%。固定时长动作使用原时长。经验和热量消耗最低为零。
- 以上字段使用有符号 16 位整数，未填按零处理。属性由宿主读取已编译的状态和当前需求等级，客机预览与服务端结算共用同一规则。
