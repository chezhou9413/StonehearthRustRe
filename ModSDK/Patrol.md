# 装备偏好和小队巡逻

API 2 在 [战斗接口](Combat.md)之外开放自动换装优先级和小队值勤路线。设置只在权威端玩法回调中提交。客户端可通过 [UI 操作](UI.md)发起请求，所有查询只显示执行者所属城镇的数据。

## 居民装备偏好

先选中本城居民，使用 `f.send(GEAR_PRIORITY, 物品标识, "", 优先级)` 设置偏好。C 常量为 `SH_GEAR_PRIORITY`。优先级为 −32768 到 32767 的整数，默认 0。再次设置为 0 即清除该项。多个物品可使用相同优先级，例如把所有弩都设为 10。多个模组改写同一项时，以最后提交的值为准。

- 只有已登记的装备可设置。是否可以领取仍受职业、等级、职业初始装备、锁定槽位和双手武器限制。魔像不接受设置。
- 同槽候选按优先级、装备等级、品质和距离选择。提高偏好可以换下装等更高的普通装备。相同偏好和装等时不会为了品质反复换装。负值降低排序，空槽仍可能选中。
- 设置变化时撤销在途换装预约并重新择物。偏好不会直接生成装备，也不会影响其他居民。

选中居民后，`FIELD` 的字段名填 `gear_priority` 或 `gear_upgrade`，第二个文本参数填物品短键或完整 URI。前者返回当前设置，后者返回该物品此刻是否满足替换条件，不检查库存和通路。`FIELD party` 返回小队下标，未编队返回 −1。

## 季节换装与温度

职业可以在 `equipment_preferences` 中配置装备偏好。居民在装备页选择，房主核对归属和角色编号后重新安排领取。转职时恢复新职业默认偏好。下面的字段放在职业描述中。

```json
{
  "equipment_preferences": {
    "default_role": "bow",
    "roles": {
      "bow": {"display_name": "弓手", "types": ["bow", "quiver_arrows"], "multiplier": 10},
      "crossbow": {"display_name": "弩手", "types": ["crossbow", "quiver_bolts"], "multiplier": 10}
    }
  }
}
```

每个职业最多 256 个角色。可用 `command` 引用带 `display_name` 的命令定义。物品的 `stonehearth:equipment_piece.equipment_types` 命中任一类型时，季节调整后的评分乘以正数 `multiplier`，不会按命中数重复叠乘。单件装备的显式优先级高于角色评分。`FIELD equipment_role` 返回从零开始的编号，默认角色为零，其余按标识排序。`FIELD gear_value` 的第二个文本参数为装备标识，返回本职业候选表中当前评分的四舍五入值。

选中本城居民后用 `FIELD equipment_role_count` 取得角色数量。用 `read_string(":equipment_role/0")` 和 `read_string(":equipment_role_label/0")` 分别读取第一个角色的标识和本地化名称。传入其他编号即可遍历全部角色。在可写回调中调用 `f.send(SET_EQUIPMENT_ROLE, 角色标识, "", 0)`，C 常量为 `SH_SET_EQUIPMENT_ROLE`（364）。房主按当前职业核对角色，操作与装备页同步，保留其他模组通过 `GEAR_PRIORITY` 设置的单件优先级。

牧师等级专长可以使用 `add_equipment_role_buffs`。其 `equipment_role_buffs` 对象以角色标识为键，值为增益 URI 数组。每个角色在同一等级可指定一个 `stonehearth:buff_scripts:aura` 光环，随等级提升替换，切换分工后按新角色的首次脉冲规则生效。治疗光环和主动施法独立计时。

友方效果读取 `modifiers.muscle.add`，`rank` 和 `unique_in_category` 控制高低级光环互斥。光环的 `script_info.target_enemies` 为真时改为作用于敌军。受击效果须提供 `icon`、`rank`、`duration`、`max_stacks` 和 `remove_stacks_on_expire`。每层按 `modifiers.multiplicative_dmg_modifier.multiply` 连乘攻击力，按 `modifiers.speed.add` 累加速度变化。等级、范围、层数和时长均由模拟端结算。

近战主手可以在 `entity_data.stonehearth:buffs.inflictable_debuffs.rebuked` 下指定效果 `uri` 和命中概率 `chance`（0 至 1）。效果定义提供 `rank`、`duration`、`icon` 以及 `modifiers` 中的 `courage.multiply` 和 `multiplicative_heal_received_modifier.multiply`。同阶续期，高阶替换，低阶不延长高阶效果。目标排除条件 `cant_affect` 按物种标识匹配，`cant_affect_siege` 排除攻城对象。

在 `stonehearth:equipment_piece` 中，`slot: "cape"` 使用独立披风槽，饰品槽可以继续装箭袋。连帽上衣可在 `additional_equipment` 中引用装等为负的头部占位件。居民会退还冲突的帽饰，在脱下上衣后重新选帽。

`conditional_values.season` 接受 `spring`、`summer`、`autumn`、`winter` 四个数值，未填的季节按零计算。装等加上当季数值后用于排序，低于零时换季退还原件。攻击、防御和军力仍按基础装备计算。

在 `injected_buffs` 中引用 `category` 为 `weather_cold_resistance`、`weather_hot_resistance` 的状态可提供防寒、防暑。等级 `rank` 为 1 到 127 的整数，各类取最高级。选中居民后，`FIELD cold_resist`、`FIELD heat_resist` 返回两种防护等级。`FIELD exposure` 返回当前受影响的等级，负数表示寒冷，正数表示炎热，零表示未受影响。

天气定义可通过 `sh_core:exposure` 启用温度结算。以下示例中，每 20 个游戏分钟检查一次，露天夜间使用更强状态。

```json
{
  "sh_core:exposure": {
    "interval": "20m",
    "town": "example:buffs:chilly",
    "outdoors": "example:buffs:cold",
    "outdoors_night": "example:buffs:freezing"
  }
}
```

天气至少声明一个作用范围，允许仅配置水中状态。夜间露天缺省时采用露天状态，露天缺省时采用全城状态。引用的状态需指定 `weather_cold`、`weather_hot` 或 `weather_soaked` 类别、等级 `rank` 和持续时间 `duration`。同级刷新时长，低等级不能覆盖同类高等级。防护达到状态等级可以免疫寒冷或炎热，淋湿独立于抗温等级。

`npc` 和 `npc_night` 分别声明露天 NPC 的常规和夜间状态，配套的 `npc_populations` 是允许受影响的派系名数组。怪物调校按 `sh_core:population` 或调校目录首段识别派系，直接出场实体用 `sh_core:population`，商旅使用访客定义中的派系。状态支持持续时间、叠层、移动速度及攻击倍率 `multiplicative_dmg_modifier`。有顶棚时停止叠加，已有状态自然消退。选中可见 `hostile` 后可读取 `FIELD attack`、`FIELD exposure` 和 `FIELD soaked`，选中居民时也可读取 `FIELD soaked`。

还可声明 `in_water`，居民在深水游泳时使用此状态，离水后解除，无需填写持续时间。床铺的 `stonehearth:mount.applied_buffs` 可引用类别为 `sleeping_cover` 的状态，居民实际卧床时才使用其防寒等级。`FIELD water_exposure` 和 `FIELD heatstroke` 分别返回居民是否正受浸水或中暑影响。

在 `combat_defs.statuses` 中用 `foods` 列出食物标识，吃完一份时施加对应状态。`excludes` 列出会阻止该状态生效的其他状态标识。状态的 `resident` 支持 `cold_resist`、`heat_resist` 等级和 `heatstroke_resist` 布尔值。饮食与衣物防护取较高档，热餐在 `buff_modifiers` 中以 `warm_meal` 类别声明的减伤可与衣物叠加。

连续暴露可叠加到 `max_stacks`，缺省为一层。每次到期移除 `remove_stacks_on_expire` 层，缺省时一次清空。每层的乘数相乘，加值累加。`additive_guts_subtraction_modifier.add` 调整居民倒地当次损失的意志。

高温状态可用 `evolve_chance` 和 `buff_evolve` 指向更高等级的 `weather_heatstroke` 状态。达到层数后每次天气结算按概率触发，概率取 0 到 1。中暑状态支持将 `cannot_kill` 设为假，伤害按通常的倒地和救援规则处理。帽饰等道具可注入 `weather_heatstroke_resistance` 状态。`FIELD exposure_stacks` 返回当前累积层数，`FIELD heatstroke_resist` 返回能否预防中暑。

低温的 `buff_evolve` 可引用 `wound_cold` 伤口，`effective_max_health_percent.add` 决定每层扣减的生命上限百分比，叠加到上限后仍需保留正生命值。草药师优先选取 `stonehearth:consumable.cures_conditions.wound_cold` 大于或等于伤口等级的药物。`FIELD cold_wound` 返回冻伤层数。

`livestock` 与 `livestock_night` 用于露天牧畜，支持 `weather_cold`、`weather_hot` 与 `weather_soaked`。移动速度用 `speed`，繁育和羊毛再生时长分别用 `reproduction_rate_multiplier`、`renewable_resource_rate_multiplier`。周期伤害支持固定值与生命百分比。

工坊定义 `sh_core:workshop.equipment_quality_value` 可设置装备每档品质的评分。普通品质为第一档，品质分加在职业偏好倍率之后。未配置时，品质只参与同分候选排序。

`modifiers` 支持 `speed`、`diligence`、`willpower`、`calorie_burn_multiplier` 和 `drink_satiety_loss_multiplier` 的 `multiply` 系数。饮水需求定义需声明 `"drink_satiety": true`。周期损伤沿用 `stonehearth:buff_scripts:periodic_health_modification` 的非致死百分比模式。设置 `is_percentage`、`cannot_kill` 为真，并填写 `pulse`、负数 `health_change` 和 `min_health`。可选 `pulse_immediately` 指定首次是否立即结算。`buff_modifiers` 支持按对应抗性状态调整损伤和生命下限。

## 设置巡逻路线

`f.send(PATROL_ROUTE, 路线文本, "", 小队下标)` 提交整条路线。C 常量为 `SH_PATROL_ROUTE`。小队下标从 0 到 3，文本是最多 4096 个 UTF-8 字节的 JSON 数组。下例包含两个地面路点和一面旗帜，坐标与实体编号需取自当前地图。

```json
[
  { "cell": [15, 7, 30] },
  { "furniture": 42 },
  { "cell": [20, 7, 21] }
]
```

空数组 `[]` 恢复默认巡逻。自定义路线须有 2 至 64 个路点，相邻点不可完全相同。

- `cell` 填可站立格的整数坐标，依次为 X、Y、Z。Y 是居民双脚所在的空格高度。
- `furniture` 填本城已建成、未收起、未搬迁和未拆除的家具编号。允许用自定义旗帜。领队选择可达的相邻格作为目标。移除或搬走旗帜会撤销整条路线。
- 自定义路线在空闲值勤时生效，警戒与明确队令优先。领队按数组顺序循环带队，开始每一轮时核验所有路点连通性。断路时进入冷却，保留配置。
- 命令返回 1 表示收到有效请求。越界坐标、失效旗帜、格式错误等会拒绝整次回调里的玩法命令。面板编辑时只在确认后提交。

## 读取路线

调用 `f.send(SELECT, "party", "", 小队下标)` 选中本城小队。用 `read_string(":name")` 读取队名，用 `FIELD` 查询以下字段。

| 字段 | 说明 |
| --- | --- |
| `index`、`leader` | 小队下标、当前巡逻领队居民编号。暂无领队时编号为 0 |
| `patrol_points` | 自定义路点个数。默认巡逻返回 0 |
| `patrol_x`、`patrol_y`、`patrol_z` | 用整数参数传从 0 开始的路点序号，返回地面点或旗帜实体坐标 |
| `patrol_flag` | 用整数参数传路点序号，返回旗帜编号，地面点返回 0 |

例如 `f.send(FIELD, "patrol_x", "", 1)` 读取第二个路点的 X。序号越界返回 `INVALID`。路线和偏好随城镇存档及联机同步。
