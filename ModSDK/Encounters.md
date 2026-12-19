# 商人、摊位与交付委托

在清单顶层声明 `"encounter_defs": "file(data/encounters.json)"`。下面的示例使用 `fair` 命名空间。商人货单和委托按物品 URI 或短键解析，文本支持词典引用。定义标识必须是本包命名空间加一个局部名，局部名不超过 128 个 UTF-8 字节。

```json
{
  "merchants": [
    {
      "id": "fair:smith", "name": "铁器商", "title": "铁器商来访",
      "gold": 250, "min_tier": 1,
      "offers": [{ "item": "stonehearth:refined:iron_ingot", "count": 4, "price_percent": 110 }],
      "buys": ["stonehearth:resources:iron:ore"]
    }
  ],
  "quests": [
    {
      "id": "fair:shipment", "title": "供应铁锭", "description": "向商队交付两块铁锭。",
      "speaker": "铁器商", "deadline_hours": 48, "min_tier": 1,
      "requires": [{ "item": "stonehearth:refined:iron_ingot", "count": 2 }],
      "gold": 50, "repeatable": false
    }
  ]
}
```

## 商人规则

- `offers` 至少一项，同类商品只列一次。商品必须允许在商店购买。`price_percent` 默认为 100，应用于原有买价计算。库存、品质、资金和收购价格沿用城镇加成。省略 `buys` 时沿用普通收购规则，空数组表示不收购，填写物品列表时只收购列表中的可出售物品。
- 添加 `"stall": "fair:trade_stall"` 可绑定已注册的家具类型。来访必须有本城已建成、未占用、冷却结束且不处于拆除、搬迁或收起状态的匹配摊位。自动选择编号最小的合格摊位。同城同一商人只能保留一个会话。绑定摊位失效后结束来访，已经付款的货物沿用原有离场交付流程。
- `min_tier` 是本城最低等级。泰坦风暴期间不能邀请。商人来访后使用现有交易界面，权威端按实际剩余货量、可出售库存和双方资金结算。

## 委托规则

- `requires` 至少一项，交货时使用任务系统的实际库存和预约校验。`rewards` 可按相同格式声明奖励物品，`gold` 为奖励金币。省略 `deadline_hours` 表示不限时。交付后同城默认不可重新发起，`repeatable` 设为 true 时允许再次发起。过期或放弃不会计作完成。
- `on_complete` 和 `on_failure` 可填本包已注册的 `story` 处理器完整 ID。交货成功、放弃或超时后在模拟步结束时派发相应分支，接收者通过 `owner` 区分城镇。
- 活跃委托、已完成记录、商人会话和暂存物品均随世界保存。载入时核对定义和引用，不把目录序号当作跨存档标识。

## 通过剧情节点触发

无需 DLL 即可在 `data/settlement_events.json` 中使用两种动作。节点的 `after` 仍然表示前序事件已触发。若必须先完成委托，再由 `on_complete` 对应的处理器开启下一步。

```json
[
  { "id": "fair:arrival", "min_day": 2, "action": { "type": "merchant", "merchant": "fair:smith" } },
  { "id": "fair:request", "after": ["fair:arrival"], "action": { "type": "delivery", "quest": "fair:shipment" } }
]
```

## 原生接口

写命令放在模拟端回调中，`a` 填本包局部名，`b` 留空。受理返回 1，条件不满足返回 0，无效格式返回 `INVALID`。只有回调成功后才提交。

| 操作 | `a` | `n` |
| --- | --- | --- |
| `OPEN_MERCHANT` | `smith` | 0 自动选址，或指定绑定的摊位编号 |
| `START_DELIVERY` | `shipment` | 0 |
| `SUBMIT_DELIVERY` | `shipment` | 本次委托的实体编号 |
| `ABANDON_DELIVERY` | `shipment` | 本次委托的实体编号 |

同一回调最多提交一次交付或放弃，不能同时使用 `TAKE`、`CHANGE_GOLD` 或 `MACHINE_PULL`。发起和提交应分两次调用。交货前检查本包定义、当前实例编号、归属和实际进度，重复请求无法获得第二份奖励。

| 查询 | 使用方式 |
| --- | --- |
| `QUERY traders`、`QUERY quests` | 本城来访和活跃任务的数量，包含本体内容 |
| `QUERY can_invite`、`QUERY can_start_delivery`、`QUERY delivery_completed` | `b` 填完整定义 ID，分别检查自动邀请条件、接取条件和完成记录 |
| `QUERY story_day`、`QUERY story_choice` | `b` 填完整定居事件节点 ID，读取上次触发的扎营日、玩家选择的分支序号。尚无记录返回 -1 |
| `SELECT trader`、`SELECT quest` | `b` 填商人完整 ID 或任务标签，或者留空并在 `n` 填实体编号。也支持 `SELECT_NTH` 按本城序号遍历 |
| 商人 `FIELD` | `id`、`stall`、`gold`、`open`、`minutes`、`offers`。用 `n` 填从 0 开始的货单行号，读取 `offer_item`、`offer_stock`、`offer_quality`、`offer_price`。文本为 `:name`、`:merchant` |
| 任务 `FIELD` | `id`、`can_abandon`、`gold`、`ready`、`minutes`、`requirements`。按需求行号读取 `current`、`target` 和 `met`。无交付倒计时返回 -1。文本为 `:tag`、`:name`、`:description` 和 `:reward` |

`shop_traded` 的 `subject` 沿用 `buy` 或 `sell`，`input` 表示是否成功，`actor` 是来访编号。`args[0..3]` 的前三项依次是实际成交件数、总金额和物品目录序号。没有对应实物的账面商品返回 -1。任务事件复用 [Gameplay.md](Gameplay.md) 中的三个任务通知。
