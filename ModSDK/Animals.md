# 动物栖息地与牧场

在清单顶层声明 `"animal_defs": "file(data/animals.json)"`。每条规则指定完整物种 URI 和非空的群系 URI 数组，按实际群系匹配。复用温带气候的自定义群系需要单独列出。以下示例可直接调整两个本体物种。

```json
[
  {
    "species": "stonehearth:deer",
    "biomes": ["stonehearth:biome:temperate"],
    "spawn_per_mille": 1500
  },
  {
    "species": "stonehearth:sheep",
    "biomes": ["stonehearth:biome:desert"],
    "pasture": true,
    "breeding_per_mille": 750,
    "yield_per_mille": 500
  }
]
```

同一群系、同一物种只能配置一次。三个倍率均接受 0 至 10000 的整数，默认 1000。生成与收获按整份结算后，用余数决定是否多结算一份。例如 1500 保证一份，另有一半概率多得一份。

| 字段 | 结算范围 |
| --- | --- |
| `spawn_per_mille` | 初次发现巢穴时对选中的物种调整生成数量。需已有对应物种的巢穴场景。不会改变捕兽、商店宠物、剧情投放和牧羊人外出引种 |
| `pasture` | 是否允许选择此畜种。牧场界面和房主命令同时检查。绵羊、波约鸟、家兔默认允许，扩展畜种默认关闭 |
| `breeding_per_mille` | 新一轮繁育的速度，仍遵守物种的最短繁育间隔。0 暂停繁育 |
| `yield_per_mille` | 牧场屠宰、剪毛、产蛋和扩展畜种周期产物的份数。0 仍消耗本轮生产或屠宰机会 |
| `product` | 用已注册物品替换屠宰产物表。扩展畜种允许饲养时必填 |
| `renewable` | 可养殖的扩展畜种专用。成年后每隔 `hours` 个游戏小时自动产出 `item`，间隔为 1 到 65535 的整数。营养不良会中断生产，受到关怀会加速 |

纯野生物种只支持巢穴倍率。支持的本体别名均以 `stonehearth:` 开头，包括 `deer`、`deer_horned`、`red_fox_wolf`、`racoon`、`squirrel`、`bitsy_ant`、`beetle`、`doodles`、`monsters:avian:duckduck` 和 `monsters:avian:ostrich`。

## 注册畜种

1. 在模组合并定义中给 `stonehearth/jobs/shepherd/shepherd_pasture/shepherd_pasture.json` 的 `components/stonehearth:shepherd_pasture/pasture_data` 添加以成年实体 URI 为键的条目。参照已有畜种设置 `name`、`min_population`、`max_num_per_10_square_unit`、`base_reproduction_period`、`min_reproduction_period`、`feed_uri` 和可选的 `reproduction_uri`。饲料需同时定义物品和对应的 `:ground` 实体。
2. 注册成年实体的模型、属性、热量、社交与动作表，提供进食和卖萌动作。若有蛋或幼畜，通过 `stonehearth:evolve_data` 的 `current_stage`、`evolve_time`、`next_stage` 依次连接到成畜。扩展畜种沿用牧羊人引种、领回、喂养、繁育、走失和屠宰。巢穴里的扩展畜种以可驯养成畜出现，没有单独的狩猎掉落表。
3. 在 `animal_defs` 中加入规则。以下 URI 均需模组自行注册。

```json
[
  {
    "species": "ranch:goat",
    "biomes": ["ranch:highland"],
    "pasture": true,
    "product": "ranch:meat",
    "renewable": { "item": "ranch:milk", "hours": 24 }
  }
]
```

畜种总数最多 99，前三种为绵羊、波约鸟、家兔，其余按 URI 排序。存档校验畜种顺序和栖息地规则，联机校验使用合并后的定义。

## DLL 接口

- `QUERY "species"` 取畜种数。用 `SELECT_NTH "species"` 从 0 枚举，或 `send(SELECT, "species", "ranch:goat", 0)` 按 URI 选择。数值字段有 `index`、`pasture`、`spawn`、`breeding`、`yield`、`minimum`、`renewal_hours`。用 `read_string(":uri")` 等读取 `uri`、`name`、`feed`、`product`、`renewable`。其中 `product` 只读显式指定的替换产物。
- `QUERY "town_pastures"` 取本城牧场数。用 `SELECT_NTH "pasture"` 枚举或 `SELECT "pasture"` 按区域编号选择。数值字段有 `id`、`owner`、`x`、`y`、`z`、`max`、`feed`（剩余份数）、`count`、`hungry`、`young`。文本字段有 `species`、`name`。
- `send(QUERY, "pasture_allowed", "ranch:goat", 0)` 检查群系准入和饲料。模拟回调中 `send(SET_PASTURE, "ranch:goat", "", zone_id)` 为本城未选种的牧场指定畜种。返回 1 表示接受，0 表示拒绝。同批回调中每个牧场最多指定一次，不能通过此命令放归已有畜群。
