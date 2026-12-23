# 工位燃料和批次完成

在清单顶层声明 `"fuel_defs": "file(fuels.json)"`。下面是[山谷铸造坊](examples/foundry/manifest.json)中的[燃料表](examples/foundry/fuels.json)。

```json
[
  {
    "station": "foundry:blacksmith:crucible",
    "capacity": 3,
    "per_use": 2,
    "fuels": [{ "item": "stonehearth:resources:coal:lump_of_coal", "units": 3 }]
  }
]
```

`station` 指向可部署的家具。普通仓库、摊位和宝箱不能兼用。每个设备只声明一次。可以把 `item` 换成 `material` 材料表达式。多行不能匹配同一物品，不能使用食物或设备自身。件数、消耗和燃值取 1 到 65535 的整数，任一单种燃料装满时都要够开工一次。

## 选择燃料

若工位的 `stonehearth:storage` 声明了 `filter_list`，选中已放置的工位即可按该表多选燃料。分类使用仓储表的 `stockpile` 和 `categories` 结构，每台工位最多显示 63 类。只有同时符合分类标签和 `fuel_defs` 的物品才能送入。新工位按 `default_filter` 数组中的分类表达式勾选，省略时默认全选。未声明筛选表的工位仍自动接收燃料表中的物品。

切换筛选会重新核对在途补给。工位保留已开封的余量和当前批次的预约，将不再接收的其他整件燃料退到旁边。

## 结算

搬运工给设备补充实物，投入后从公共货源中移出。配方的 `ingredients`、模组工作的 `inputs` 另行领取。上例的钢锭用铁锭和木炭合成，设备另烧煤块。每块煤提供 3 单位，每批消耗 2 单位。烧完第一批剩下的 1 单位留在设备中，不再占用实物格。

普通工单、自动派工和手动模组工作共享工位。独占工位时同步预约一批用量。普通工单在产出成功时扣除，分步工作在最终成功时扣除。中断后若批次仍在台面，预约随批次保留。取消、退料或失败释放占用。收取成品不再点火。拆除时未开封的燃料可以退回，已折算的余量不能变回实物。

## 查询与事件

用 [SELECT](Gameplay.md) 选择本城的 `station` 或 `furniture` 再读 `FIELD`。未声明燃料的设备返回 `fuel_ready = 1`、`fuel_reserved = 0`，其余专用字段返回 `INVALID`。

| 字段 | 含义 |
| --- | --- |
| `fuel_capacity`、`fuel_slots` | 实物格上限与已用格数 |
| `fuel_units`、`fuel_reserved`、`fuel_available` | 总燃值（含余量）、预约量与未预约量 |
| `fuel_per_use`、`fuel_ready` | 每批用量与总燃值是否足够。工位占用和可达性另查 `WORK_STATUS` |
| `fuel_value` | 在 `n` 传物品目录编号，返回每件燃值，不能燃烧时为 0 |

订阅 `craft_batch_completed` 可以按普通配方每次成功生产计一次熟练度。用 `subject` 筛选完整配方 ID。回调的 `owner` 是城镇，`actor` 是工匠，`pos` 是工作位置，`input` 是本批产出的实物件数。`args[0..4]` 依次是工位编号（无则 0）、实际消耗的燃料单位、工单编号和获得本批经验前的职业等级。维持库存的同一工单可产生多批。逐件处理仍使用 `craft_completed`，模组自定义工作使用自身的完工回调。回调内无需再次扣燃料。
