# 栽培容器与人工照料

在 `stonehearth:farmer:all_crops` 上用 `mixintos` 合入 `sh_core:planters`。只有使用选种指令或照料回调的原生扩展才需要声明 `native.min_api = 6`。容器按家具完整标识查找，植株按本目录的稳定键查找。多个包扩展同一目录时应分别使用带有包名前缀的键，避免覆盖已有品种。

## 定义

| 范围 | 字段 | 含义 |
| --- | --- | --- |
| 目录 | `job`、`cooldown`、`decay_interval`、`decay` | 可制作物品的职业标识、固定照料间隔、品质衰减间隔及每次非正的改变量。时间用游戏时长字符串 |
| `crops` 下的植株 | `name`、`category`、`level`、`item`、`plant`、`seed` | 显示名、分类、最低等级、常规收获物、可选整株和种子。指定种子后工人必须实际领到一件 |
| 生长 | `growth`、`regrow`、`bonus`、`extra`、`bonus_loot` | 每阶段时长、采收后回到的阶段、可选的成熟后积存间隔、采收附加掉落和积存掉落。阶段从 1 开始，再生阶段必须早于成熟 |
| 照料 | `pollination`、`tend`、`quality_scale` | 是否可授粉、照料倍率、可选的分类熟练度。倍率定义复用工坊的 `component`、`field`、`maximum`、`bonus_percent`，字段须在自动居民组件内声明 |
| 植株外观 | `scale`、`stages` | 至少两个阶段。每阶段的 `random` 决定从 `parts` 选一款或同时显示。每个部件指定 `model` 的 QB 虚拟路径、三维 `offset`、`scale` 和 `glow`，可设 `rotation` |
| `pots` 下的家具 | `choices`、`initial`、`clear`、`harvest`、`tending` | 可选品种、可选初始植株、是否允许清空、自动采收和照料的初始开关 |
| 产量与位置 | `yield_count`、`capacity`、`scale`、`slots` | 主产物数量、积存上限、容器倍率及每个种植点的三维 `offset` 和 `rotation` |

## 操作与查询

在有写权限的回调中提交 `f.send(PLANTER_SELECT, "brightbell", "", i64::from(furniture_id))`。空字符串表示清盆。C 接口使用 `SH_PLANTER_SELECT`。返回 1 表示已排队，实际换种还要等待工人抵达。宿主只接受本城已建成、属于调用包命名空间、允许选择该品种的容器。同一批指令只能给一件家具提交一次选种。

通过 `f.select_entity(ENTITY_FURNITURE, furniture_id)` 选中本城家具，再使用 `FIELD` 查询。选种时的目标与实际盆中植株可能不同。

| 查询名 | 返回值 |
| --- | --- |
| `planter` | 家具支持盆栽时为 1 |
| `planter_selected` | 第二个字符串参数传品种键，与目标匹配时为 1 |
| `planter_stage` | 空盆为 0，其他值从 1 起计 |
| `planter_quality` | 当前植株照料值乘以 1000 |
| `planter_stored` | 盆中已积存物品的件数 |

`planter_tended` 在居民完成一次照料后发出。主体为植株键，`actor` 为居民编号，`owner` 为所属玩家，位置为容器坐标。`input` 为照料后的品质值，`args` 依次为家具编号、植株等级、职业照料量和居民职业等级。选种、蜂箱授粉和查看面板均不会触发。本次收获所用的品质权重在通知发出前计算，回调结算的熟练度在下一次照料时生效。
