# 商人、摊位与交付委托

在清单顶层声明 `"encounter_defs": "file(data/encounters.json)"`。下面的示例使用 `fair` 命名空间。商人货单和委托按物品 URI 或短键解析，文本支持词典引用。定义标识必须是本包命名空间加一个局部名，局部名不超过 128 个 UTF-8 字节。

```json
{
  "merchants": [
    {
      "id": "fair:smith", "name": "铁器商", "title": "铁器商来访",
      "gold": 250, "min_tier": 1,
      "offers": [{ "item": "stonehearth:refined:iron_ingot", "count": [2, 6], "price_percent": 110 }],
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

- 商人货品的 `count` 可以是正整数或闭区间。区间允许下限为 0，上限必须为正。每次生成来访库存时由房主抽取，抽到 0 时这件商品本次不出售。

- `offers` 和 `exclusive_offers` 合计至少一项，同类商品只列一次。`offers` 中的商品必须允许在商店购买。`price_percent` 默认为 100，应用于原有买价计算。库存、品质、资金和收购价格沿用城镇加成。省略 `buys` 时沿用普通收购规则，空数组表示不收购，填写物品列表时只收购列表中的可出售物品。
- 特许货单 `exclusive_offers` 必须绑定本包摊位。每组如 `{"items":["fair:silk","fair:spices"],"count":[2,4],"max_unique":1,"price_percent":120,"fine_percent":20}`。每次来访不重复地抽取指定种数，再逐种抽取件数。支持品质的商品按组内百分比追加一件精良品，省略概率时沿用商店规则。本包有正数定价的商品可在本包特许摊位独家销售。其他包的商品仍须允许公开购买并有正数定价。普通商店和旅行赠礼的选货范围保持不变。
- 添加 `"stall": "fair:trade_stall"` 可绑定已注册的家具类型。来访必须有本城已建成、未占用、冷却结束且不处于拆除、搬迁或收起状态的匹配摊位。自动选择编号最小的合格摊位。同城同一商人只能保留一个会话。绑定摊位失效后结束来访，已经付款的货物沿用原有离场交付流程。
- `min_tier` 是本城最低等级。泰坦风暴期间不能邀请。商人来访后使用现有交易界面，权威端按实际剩余货量、可出售库存和双方资金结算。

## 日间集市和住宿

`markets` 数组在所有已启用的包中最多登记一个集市。城镇按 `hours` 的起始整点排定当日来客，达到结束整点后分批离场。`visit_gap`、`depart_gap` 分别是进场、离场的游戏分钟间隔闭区间。`bad_weather` 接受天气枚举名。`stalls` 将普通摊位家具 URI 映射到 1 至 3 级。其余由商人指定的专属摊位仅接待绑定商人。

客流先按净值和交易总额分别乘以 `worth_per_mille`、`trade_per_mille` 两项千分比，求和后取立方根，再加上 `adjust_per_mille` 的千分值。按 `mode_percent` 中和平、普通、困难对应的百分比调整后，以 `daily_limit` 封顶。整数部分直接入选，小数部分用于额外一人的抽签。`focus_percent` 控制摊位商人转向附近居民的概率。每个玩家分别保存来客、库存、资金以及已排定的入场顺序。

`merchants` 用已登记的商人标识作键，例如 `{"fair:smith":{"category":"artisan","weight":3,"cooldown":2,"kingdoms":7,"tier":1,"forbidden_weather":[],"forbidden_biomes":[]}}`。王国掩码 `kingdoms` 的 1、2、4 位分别代表优势王国、瑞亚之子、北方联盟。权重 `weight` 为正整数，到访后跳过 `cooldown` 次开市。拥有狡黠加成的城镇再按 `cunning_cooldown_percent` 乘以冷却天数，向上取整。集市交替分配专属摊位和普通摊位，普通摊位从高等级起分配，不低于商人的 `tier`。主动邀约单独使用摊位的呼叫冷却。

`categories` 列出普通商队的 `id`、`label`、`description`、`icon` 和 `min_tier`。没有类别的商队使用专属摊位。各城按 `preference_limits` 的三个等级分别限制暂停与鼓励数量，鼓励时将入选权重乘以 `encouraged_weight`。`event_stops` 将剧情指定的商店边名映射到商人完整标识。两类商人都能使用 `apparel` 中按性别和身体层次登记的服饰组，商人条目的 `equipment` 为服饰标识数组，`female` 可限定性别。具名角色的 `alternates` 应列出已登记的候选模型。

`history` 控制跨城商贸的记录时点、城镇与工匠门槛、最高品质作品数、练习品数量、折扣与产地概率。每个商人的 `history_job` 引用对应职业。玩家与房主均明确允许后才参与。只由本地房主或独立服在 `service_market_history` 中读写档案，模拟验证可直接调用 `load_trade_towns` 提供虚构城镇。

商人可用 `template` 引用已有商店遭遇 JSON，按 `shop_info.inventory` 中的类别、材料、售价、数量区间和 `max_unique` 展开可售货物。`rarity_weights` 用于稀有度抽样，`common_weight` 可为单家商店覆盖普通品权重。`fine_percent` 逐件判定精良，`sale_percent` 和 `round_at` 决定售卖倍率与进位到五金币的门槛。

`exhibits` 按摊位等级列出货架模型和商品挂点，例如 `{"1":{"parts":[{"key":"fair/shelf.qb#Shop","offset":[0,0,0],"scale":1000}],"slots":[{"offset":[0,1600,0],"turn":0,"size":850,"quality":1,"rarity":1}]}}`。部件缩放按万分之一格计。挂点和偏移按千分之一格计，`turn` 按毫弧度计，`size` 为物品比例的千分数，`rarity` 为 `rarities` 中的最低等级下标。`effects` 按收摊、一级至三级开摊排列四项效果路径。`stall_delays` 按等级依次给出布置与撤摊的毫秒延迟。

给商人登记 `wanted` 数组，如 `[{"material":"ingot hard_metal","price_percent":150,"quantity":8,"chance":75}]`。条件用 `item` 或 `material` 二选一。未写 `chance` 的条目在符合条件时必选，其他条目按百分比抽取，再按 `max_wanted` 限制数量。未写 `quantity` 表示不限量。每种商品逐档按最高剩余报价结算，不同品质共享配额。集市的 `unwanted_percent` 规定商人仍有库存的同品种商品按何种折扣回收。

旅客帽饰用 `traveler_hats` 数组登记。例如 `[{"weight":1},{"weight":1,"models":["fair/hat.qb","fair/hat_female.qb"]}]` 表示一半概率戴帽。省略 `models` 表示不戴帽，两个模型分别用于男性和女性，帽饰随住宿旅程保存。

## 守卫任务

一次性委托可用 `defence` 在完成时设立守卫地点。`title` 为标题，`marker` 填地图模型路径，`ranges` 按地点顺序指定选址距离区间。午夜开启活动，`waves` 为通关波数，`peaceful_points` 为和平模式每次交货推进的波数，`interval_hours` 为生成间隔区间，`cooldown_hours` 为清敌后的附加休整时间。`parties` 每项以 `cleared` 指定适用的已完成波次闭区间，`members` 将已登记的遭遇实体 URI 映射到生成数量区间。

后续任务把 `arrival.after` 设为入口委托 ID。`arrival.defended` 设为 `false` 时只在守卫期间到访，设为 `true` 时只在守卫结束后到访。`defence.recipes` 为通关前须学会的配方 ID 数组，只检查本王国可以学习的配方。若击退最后一波仍有配方未学，访客会继续到访。`defence.invasion_hours` 和 `defence.guest_hours` 分别限制下一波和来客到访的整点时段，首尾均包含，可跨午夜。可在 `briefings` 中用击退波数作键、公告文本作值。

带 `guests` 的委托可定义 `guest_gifts` 数组。每组以 `rolls` 指定抽取次数区间，从非空 `items` 物品 URI 数组中等概率有放回抽取。`include_guest` 设为 `true` 时本次来客的 `reward` 也参与该组抽取。省略回礼组时固定送一份 `reward`。公告生成时抽取并保存奖励，交付时发放。

每位客人可以声明 `trick`，包括想法标题 `label`、心情变化 `mood`、持续小时 `hours`、作物枯萎概率 `wither_percent` 和地面及容器内肉类腐败概率 `spoil_meat_percent`，两种百分比默认均为零。放弃和超时只结算一次。若只使用短效状态，可将 `mood` 填为零。

`trick.effect` 填写说明 `label`、状态图标路径 `icon`、持续分钟区间 `minutes` 和具体的 `effect` 对象。按 `effect.kind` 选择参数。

| 类型 | 参数 |
| --- | --- |
| `fright` | `courage_percent` 和 `menace_percent` 分别指定保留的勇气和威慑百分比 |
| `fatigue` | `willpower_percent` 指定保留的意志力百分比 |
| `fog` | `speed_cap` 限制移动属性 |
| `dance` | 空闲时跳舞，`radius` 为活动半径，取 1 至 16 格 |
| `hair_dye` | `colors` 列出候选发色材质 JSON 路径，对人类居民生效 |
| `shower` | `models` 填候选 QB 路径，`interval` 填间隔分钟区间。`height`、`radius` 和 `scale_percent` 分别为落下高度、落点范围和模型缩放百分比。每场最多 128 个模型 |

## 回访商队

在 `encounter_defs` 顶层加入 `return_routes`，可以为该王国单独安排回访报价。普通商店仍按原时钟来访。首次答应报价时不收货，约定日由商人暂收完整的一批商品，确认交易后换取报酬。拒绝或超时会退回原物。

```json
{
  "return_routes": [{
    "kingdom": "stonehearth:kingdoms:ascendancy",
    "interval_hours": [96, 192], "skip_weight": 1,
    "trades": [{
      "template": "returning_trader_encounter",
      "weight": 2, "return_days": [1, 6], "deadline_hours": 18,
      "wants": { "stonehearth:food:wheat:wheat_bale": [3, 8] },
      "rewards": { "stonehearth:refined:iron_ingot": [1, 3] }
    }]
  }]
}
```

每个王国只允许一条回访路线。`interval_hours` 是两次抽选的游戏小时间隔，`skip_weight` 是本轮不来访的权重。每次从符合条件的报价中按 `weight` 选择一项。`return_days` 指约定回访天数的闭区间，`deadline_hours` 分别控制首次报价和回访时的答复期限。已抽取的报价随城镇保存。

`template` 取自对应王国的回访剧情，沿用原信件、王国、农夫等级与净值条件。`wants` 和 `rewards` 按物品 URI 合并，数值为正整数闭区间。`remove_wants` 和 `remove_rewards` 可指定要移除的模板货品 URI 数组。`replace_goods` 设为 true 时完全使用本条货单。普通商人会寻找城里已有但数量未达上限的货品，收藏家可通过 `stock_limit` 填写 `["fair:helper", 5]`，仅在持有对应物品少于五件时来访。

## 委托规则

- `arrival.kingdom` 指定接收来访的王国完整标识。扩展王国使用自身标识，每座城镇单独判定。
- `recruit` 为 true 时，成功交付可接纳一名本城族裔的居民。人口已满时无法提交，营地不可达时保留任务和货物。不能与 `dispatch` 同时使用。

- `requires` 按物品指定数量，`one_of` 填写可选择的物品 URI 数组，交付其中任意一件。`prepared_food` 指定交付的熟食篮数。三类需求至少声明一类，按指定物品、可选品种、熟食的顺序扣除，单件物品不会重复抵扣。`keep_items` 设为 true 时只核对持有数量。
- `rewards` 可按与 `requires` 相同的格式声明奖励物品，`gold` 为奖励金币。省略 `deadline_hours` 表示不限时。交付后同城默认不可重新发起，`repeatable` 设为 true 时允许再次发起。过期或放弃不会计作完成。
- `on_complete` 和 `on_failure` 可填本包已注册的 `story` 处理器完整 ID。交货成功、放弃或超时后在模拟步结束时派发相应分支，接收者通过 `owner` 区分城镇。
- 活跃委托、已完成记录、商人会话和暂存物品均随世界保存。载入时核对定义和引用，不把目录序号当作跨存档标识。
- `welcome` 按奖励物品格式填写，只在本城首次接到该委托时发放。放弃、超时和重接都不会重发。`upgrade` 接受一对家具 URI，依次为待安装的原件和完成后的新件。交付时核对本城已建成、未收起、未搬迁的原件，然后在原位升级。目标须为相同占地的装饰家具。仅升级家具时可省略其他交货项。
- 可在 `guests` 填写多组 `speaker`、`portrait`、`model` 和 `reward`，分别是访客姓名、头像路径、QB 模型路径和回礼物品 URI。每次发出委托时选择一位，回礼在交货后结算。头像用于恢复已选来客，同一委托下不得重复。

## 合作商队与声望

在 `encounter_defs` 顶层添加 `trade_campaigns`。每条记录用 `after` 指定本包的一次性入口委托，用 `title` 指定商队名称。`routes` 沿用回访商队格式，按王国各提供一张表。合作路线独立于常规回访，入口委托完成后才开通。一次只有一份进行中的协议。

| 字段 | 说明 |
| --- | --- |
| `delay_hours` | 首份报价的等待区间 |
| `cooldown_hours` | 成交、拒绝或逾期后的额外等待，与路线的 `interval_hours` 相加 |
| `milestones` | 声望门槛到本包 `story` 处理器的映射，如 `{"4":"fair:reward","10":"fair:reward"}`。跨过门槛只触发一次，达到最高门槛后停止报价 |
| `routes[].trades[].min_reputation` | 此项交易参与抽选所需的最低声望，至少要有一项为 0 |
| `routes[].trades[].points` | 最终确认交货后获得的正整数声望，暂存、退还和拒绝都不计分 |

通过 `QUERY("trade_reputation", "fair:shipment")` 查询本城对应入口委托的累计声望。通过 `QUERY("crop_known", "wheat")` 查询作物掌握情况。剧情处理器可调用 `UNLOCK_CROP`（361）传授作物，参数 `a` 为作物短键。重复传授和无效键会导致该次回调的命令不提交，使用前请先查询。

## 行走、接待和临时营地

在 `encounter_defs` 的 `visitors` 数组中登记走动的角色。商人用 `model` 指向下例的模型路径，委托用 `actors` 或候选来客的 `guests[].model` 引用同一路径。公告仍可直接交互，也可选中角色打开对应的商店或任务。城镇归属由邀请或触发事件的玩家决定。

```json
{
  "model": "fair/entities/npc/teacher.qb",
  "rig": "stonehearth/data/rigs/entities/humans/skeletons/male.json",
  "population": "human_npcs", "gesture": "emote_reservation",
  "speed": 70, "scale_millis": 100,
  "spawn_range": [25, 50], "depart_minutes": 120
}
```

`rig` 的动作目录应包含 `idle_breathe.json` 和 `run.json`。问候动作 `gesture` 可省略。速度沿用角色属性单位，渲染比例按千分数填写。天气规则以 `population` 识别受影响的族群。入场距离为 1 至 64 格内的闭区间，离场路径受阻时使用 `depart_minutes` 指定的游戏分钟上限。候选访客可设置 `refusal_minutes`，如 `[180, 210]`，在委托被拒或到期后随机逗留相应时长。

在含 `arrival.after` 和固定 `actors` 的后续委托上设置 `camp`。前置委托完成后，来客前往同一片可达地面驻营。每名队员按数组顺序使用一个 `anchors` 站位。临时陈设与站位的水平偏移不可重复，`turns` 取 0 至 3，表示四分之一圈的倍数。陈设随委托结束收回，不能用作生产材料。

```json
{
  "camp": {
    "spawn_range": [120, 180],
    "anchors": [[-2, 0]],
    "pieces": [
      { "model": "stonehearth/entities/decoration/firepit/firepit.qb", "offset": [0, 0], "turns": 0 }
    ]
  }
}
```

## 访客与外派

为委托添加以下字段可在城镇满足条件后自动安排访客。角色模型和头像使用虚拟文件系统中的完整路径。

```json
{
  "arrival": {
    "min_day": 8, "hours": [5, 10], "season": 2,
    "job": { "job": "stonehearth:jobs:mason", "job_level": 2 },
    "after": "fair:shipment",
    "delay_hours": [12, 24], "retry_hours": [48, 72]
  },
  "actors": ["fair/entities/npc/teacher.qb"],
  "portrait": "fair/images/teacher.png",
  "dispatch": {
    "seat": { "job": "stonehearth:jobs:mason", "job_level": 2 },
    "hours": [36, 60], "xp": 100
  }
}
```

- `arrival` 要求填写等待区间 `delay_hours` 和失败重访区间 `retry_hours`，单位为游戏小时。其余条件可选。`min_day` 从该城扎营当天的 0 开始。`min_worth` 限定本城最低净值。`season` 按春夏秋冬填 0 到 3。`hours` 限定首次出发的小时范围。`after` 要求同城已完成对应委托。`job` 指定本城所需的职业和最低等级。
- 仅用 `requires` 指定交付清单时，可填 `"require_stock": true`，出发与抵达时都要有足够物品。恶劣天气会推迟来访。等待时刻随城镇存档，限时从抵达后起算。带有 `arrival` 的委托由游戏时钟发起，不接受面板或剧情节点直接发起。
- 声明 `dispatch` 后，交货会转入选人界面。房主核对职业等级和当前状态，确认后居民离城，保留人口名额。返乡时发放职业经验，再标记委托完成并触发 `on_complete`。派遣委托的其他奖励请在回调中发放，不能同时填写 `gold` 和 `rewards`。

## 通过剧情节点触发

可在 `data/settlement_events.json` 直接触发商人或委托。委托的 `wood` 指定木材数量，`placed` 指定必须已摆放的家具标识，该家具不会随交付扣除。委托的 `on_complete` 可调用本包处理器。

```json
[
  { "id": "fair:arrival", "min_day": 2, "action": { "type": "merchant", "merchant": "fair:smith" } },
  { "id": "fair:request", "after": ["fair:arrival"], "action": { "type": "delivery", "quest": "fair:shipment" } }
]
```

### 接口等级 6 的战役节点

设置 `campaign.kingdom` 指向本包登记了 `progression` 的王国。节点按城镇执行一次。外层的 `after` 要求所有前序节点完成，`campaign.any_after` 至少满足一项。带选项的公告须作答，战斗须击败指定首领或清空遭遇队。交付节点在发出委托时完成，若需等交付结束，后继节点须同时写 `after` 和 `campaign.delivery`，后者是由委托标识和成功与否组成的数组。

- `campaign.peaceful` 区分和平与战斗分支。`jobs` 按职业标识写最低等级，任一职业达标即可。`placed`、`unless_placed`、`active_delivery`、`shrine` 分别检查已摆放、未摆放、仍在进行的委托和神龛路线。
- `campaign.delay` 是最短和最长游戏分钟数，满足条件时抽取并保存一次。可用 `hour` 限制投递时段。
- `bulletin` 可指定 `portrait`。用 `town_choice` 的 `tier` 邀请晋升，用 `grant` 的 `items` 和 `recipes` 赠送实物、解锁配方。配方必须启用 `manual_unlock`。`reembark` 投递再出发邀请。
- `battle` 的同名对象指定 `title`、`description`、`distance`、`guards` 和 `attackers`。第一名守军为首领，可用 `leader_model` 指定已登记的访客模型。`camp` 选择战锣营地，`attack_delay` 和 `interval` 按游戏分钟计算。周期袭击可用 `campaign.first_raid` 检查战斗节点和首波是否被击退。
- `settler` 的同名对象指定 `name`、`race`、`female`、`job` 和 `level`，可附带 `allowed_jobs`、`equipment`、`traits`、`attributes` 和宠物标识 `companion`。

## 现场遭遇

使用 `mixintos` 补入 `sh_core:creature_combat`。下面的实体和调校需要在模组内登记。相同形态可以共用调校，战利品优先采用调校里的 `loot_drops`，没有时使用实体的 `components.stonehearth:loot_drops`。

```json
{
  "spawns": {
    "quarry:clay_golem": {
      "role": "little_stone_golem",
      "tuning": "quarry:weak_golem",
      "entity_model": true
    }
  }
}
```

`role` 可用 `wolf`、`entling`、`alligator`、`stone_golem`、`little_stone_golem`、`zilla`、`skeleton` 或 `zombie`。`entity_model` 开启时从实体读取默认 QB、骨架、待机和跑步动作。第一组模型支持 `one_of`，从实体编号稳定选择外观。全局 `spawn_chance` 可指定和平、普通、困难三档倍率，和平模式始终关闭敌对生成。

开启实体模型后，`idle_clip` 和 `run_clip` 可分别指定待机和奔跑动画的完整资源路径。附加装束以 `outfit` 指定物品 URI，以 `outfit_variant` 指定模型变体，默认读取 `default`。服装与身体共用骨架。战斗模板的 `equipment` 决定武器与防御动作，`loot_drops` 可引用嵌套掉落袋。遭遇模板使用 `military_strength_effect` 可按受袭城镇军力调整属性，字段与 `net_worth_effect` 一样使用 `per` 和 `increase_by`，同一模板只允许一种计分来源。

在采集或开采的掉落组中放入以下条目。抽中后按难度倍率判定，`depth_bias` 开启时再除以 `1 + (海拔 / 40)³`。`override_spawn_chance_multiplier` 可指定本项倍率。房主选择现场附近的空格，只通知采集者所属城镇。产量倍率不重复生成敌人。来信没有现场坐标，只发物品和货币。

```json
{
  "type": "spawn",
  "uri": "quarry:clay_golem",
  "weight": 1,
  "options": {
    "hostile": true,
    "depth_bias": true,
    "bulletin": { "title": "采石场出现了魔像" }
  }
}
```

原生回调可用 `QUERY("encounter_registered", uri)` 查询登记情况。`SPAWN_ENCOUNTER`（360）的两个文本参数为实体标识和可选提示标题，整数参数为本城居民编号，填 0 使用回调的居民。一次回调允许一场遭遇。和平模式、没有站位或归属不符时返回 0，本轮提交作废。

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
