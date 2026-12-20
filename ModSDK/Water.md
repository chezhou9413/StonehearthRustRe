# 农田与水利

在清单顶层指定 `"water_defs": "file(data/water.json)"`，数据包可独立定义灌溉。控制水泵、闸门或自定义生长条件的 DLL 使用 `native.min_api = 2`。下例中的物品和作物名须替换为已注册的家具与作物。

```json
{
  "devices": {
    "canals:pump": { "type": "pump", "intake": [0,-1,-1], "outlet": [0,2,1], "flow": 3 },
    "canals:sluice": { "type": "gate", "cell": [0,-1,0] }
  },
  "crops": {
    "canals:rice": { "radius": 3, "minimum": 48, "dry": 600, "irrigated": 1200, "flooded": 850 }
  }
}
```

## 伸缩水管与水闸

`water_defs` 的 `pipes` 表以本包登记的水泵为键。以下片段与上面的 `devices` 同级。水量单位为 1/16 格，泵的 `flow` 控制吸入速度，`discharge` 控制排放速度。排水受阻时只取储水槽能容纳的量。拆泵会将储水释放到附近可容纳水的格子。

```json
{
  "pipes": {
    "canals:pump": {
      "max_length": 6, "capacity": 160, "discharge": 12,
      "vertical": "/canals/models/vertical.qb",
      "horizontal": "/canals/models/horizontal.qb"
    }
  }
}
```

`max_length` 为 1 至 32，`capacity` 为 1 至 1024，`discharge` 为 1 至 16。管节模型原点位于底面中心。选择设施后可用 `FIELD` 读取 `pipe_limit`、`pipe_length`、`pipe_direction`、`water_stored` 和 `water_capacity`。出水口在最后一节外一格。收回全部管节后使用设备默认出水口。

水闸可增加 `"size": [4, 4]`。从 `cell` 开始沿局部 X 和 Y 轴正向展开，各为 1 至 16 格。未指定尺寸时按单格处理。

## 留株再生

在作物实体的 `components.stonehearth:crop` 中给出 `sh_core:renewal` 后，农夫摘取成熟产物，植株留在原格。未设置时继续按普通作物收获和补种。附产物复用实体的 `stonehearth:loot_drops`。

```json
{
  "components": {
    "stonehearth:crop": {
      "sh_core:renewal": {
        "renewal_time": "4d+18h",
        "seasons": {
          "summer": { "renewal_time_multiplier": 2 },
          "winter": { "disable_renewal": true, "destroy_resource": true }
        }
      }
    }
  }
}
```

上例每轮再生由房主为每株抽取 4 天加 0 至 18 小时，夏季需要两倍时长。计时结果随世界保存。连续结果季切换时按未完成的比例调整，灌溉同样只影响剩余时间。`disable_renewal` 令植株在该季休眠，下个结果季开始新的周期。`destroy_resource` 控制换季时未采果实是否脱落。改种或休耕时清除未结果的多年生植株，成熟的最后一茬仍可采收。

## 地表种植布局

合并 `stonehearth:farmer:all_crops` 的 `field_types` 可定义多种田型。下例保留普通农田，并将橡树移到独立的林场。

```json
{
  "field_types": {
    "farm": {
      "name": "农田",
      "size": { "min": 1, "max": 11, "valid_x": [1, 3, 5, 7, 9, 11] },
      "pattern": [[2], [1]],
      "allow_disable_harvest": true
    },
    "grove": {
      "name": "林场",
      "size": { "min": 5, "max": 11, "valid_x": [5, 8, 11], "valid_y": [5, 8, 11] },
      "border": 1,
      "pattern": [[1, 1, 1], [1, 2, 1], [1, 1, 1]]
    }
  },
  "crops": { "oak_tree": { "field_types": { "grove": true } } }
}
```

布局以稳定键排序，`farm` 排在最前。未声明用途的作物归入 `farm`。作物的 `field_types` 可列出多个允许的田型。边长取值为 1 至 255，`valid_x`、`valid_y` 省略时允许整个区间，指定时须递增并包含两端。画框会向下吸附到可用边长。旋转后两轴限制随图案互换。

`border` 指四边的留空格数。内侧重复铺设 `pattern[x][z]`，0 留空，1 仅翻土，2 翻土并播种。最小尺寸须容纳至少一个种植点。留空区仍属于农田并随存档恢复。`allow_disable_harvest` 允许玩家切换自动采收，地表和地下均可用。`default_disable_harvest` 为真时地表布局默认保留成熟作物，换种或休耕后会采完上一茬。

选中 `farm` 后，用 `read_string(":layout")` 读取定义键，普通农田为 `farm`，地下农田为 `underfarm`。数值字段 `harvest_enabled` 和 `can_toggle_harvest` 分别表示是否自动采收和玩家能否切换。

## 地下农田

模组合并 `stonehearth:farmer:all_crops` 即可开放矿洞中的农田。地表与地下共享划田工具，预览、点选、播种、库存占位和服务端校验使用实际楼层。下例允许在地下泥土和岩层上种芜菁，最大 8×8 格。

```json
{
  "field_types": {
    "underfarm": {
      "terrain": { "dirt": true, "rock": true },
      "size": { "max": 8 }
    }
  },
  "crops": {
    "turnip": { "field_types": { "underfarm": true } }
  }
}
```

地下农田需要平整、可通行且未被占用的同一层，不能跨越地表和洞穴边界。地下每格都可种植。种子和农夫等级限制与地表相同。未提供 `underfarm` 时只能在地表划田。

## 灌溉和环境

每个设备或作物只允许一份定义。农田从作物所在层和下方土层累计区域内的水量，整格为 16。半径 0 表示田内，半径 1 到 8 表示沿四边及角落向外扩展的格数。田内作物层有水时优先使用 `flooded`，否则达到 `minimum` 使用 `irrigated`，不足时使用 `dry`。倍率为 1 到 10000 的千分比，1000 为正常速度。换种不影响旧株采用的作物规则。调整只改变当前阶段剩余时间和后续生长阶段，成熟后腐坏时间不受影响。

用 `QUERY town_farms` 获得本城农田数，再按 `SELECT_NTH "farm"` 枚举或按 `SELECT "farm"` 和区域编号选择。读取 `FIELD` 的 `id`、`owner`、`x`、`y`、`z`、`width`、`depth`、`flooded`（淹水格数）、`modifier`（本包倍率）、`growth`（选种对应的灌溉与模组综合倍率）。`read_string(":name")` 和 `read_string(":crop")` 分别读取田名与选种 URI。

## 施肥

在 `stonehearth:farmer:all_crops` 顶层用 `sh_core:fertilizers` 将物品 URI 对应到该物品的 `entity_data` 字段名。农田布局可设 `allow_fertilizing: false` 禁止施肥。只有获得 `farmer_fertilizer` 专长的农夫才会取用整袋实物，每株成长中的作物消耗一剂，经验读取 `base_exp_per_fertilize`。

| 字段 | 含义 |
| --- | --- |
| `components.stonehearth:stacks.max_stacks` | 每袋可用剂数，正整数 |
| `ilevel` | 选择高效肥或普通肥时比较的肥力 |
| `quality_chances` | 由成品品级与概率组成的数对数组，品级为 2 到 4。先按物品品质修正，再从高到低累计 |
| `megacrop_multiplier` | 巨型作物概率倍率，默认 1。仍须满足原作物的等级要求，同一株沿用播种时的随机值 |
| `dirt_model.models` | 可按布局键指定施肥后的土壤覆盖模型。空路径表示不绘制 |

施肥偏好由农田所有者设置。农夫先用相符的已开封肥料，再从地面或容器取整袋。实际施用才开封，余量随农夫保存，途中取消会释放地块和货源预约。选中 `farm` 时，`fertilized` 返回该田仍有施肥效果的植株数。

## 授粉和成熟外观

在 `stonehearth:farmer:all_crops` 顶层用 `sh_core:pollinators` 登记设备。以可安装的物品 URI 为键。配方主产物与设备 `stonehearth:renewable_resource_node.resource` 一致时，成品继承设备品质，另抽取节点的 `resource_loot_table`。

```json
{
  "sh_core:pollinators": {
    "orchard:hive": {
      "period": "6h+90m", "range": 36, "targets": 4,
      "gain": 1, "loss": 15, "thresholds": [80, 210, 460], "max_score": 600,
      "chances": [0.04, 0.08, 0.14, 0.21], "active": [true, true, true, false],
      "plant_buff": "orchard:buffs:pollinated", "planter_max_gain": 4
    }
  }
}
```

`active` 依春夏秋冬排列。每轮在三个坐标轴的范围内选取 1 至 `targets` 个目标。本城作物每株接受一次授粉，得到 `gain` 分，按设备品质对应的 `chances` 提升作物品质时再加一分。遮挡或没有目标扣除 `loss` 分。选中 `furniture` 可查询 `pollination_range`、`pollination_active`、`pollination_score` 和上轮露天授粉前的可选目标数 `pollination_targets`。配方某个等待阶段的 `seasons.winter.disable_renewal` 设为 true 时，冬季暂停，次年按剩余进度继续。

`plant_buff` 可引用有正时长 `duration` 的状态。启用后，类别为 `plants` 且没有 `no_pollination` 材料标签的野生或本城地面植株可参加授粉，状态结束后允许再次授粉。植株品质随收获和移栽保留。`planter_max_gain` 大于零时，已栽种且不在照料冷却中的本城草药盆共用同一轮名额。照料量采用授粉设备品质。一次产量为 1 时按 `gain` 计分，否则按产量的一半向上取整，最多 `planter_max_gain` 分。

`crops` 的单个作物条目可设 `pollinatable: false` 禁止授粉，用 `mature_models` 数组补充等概率的成熟模型路径。用 `"sh_core:giant": {"level":6,"chance":0.001,"scale":2,"count":0,"products":{"orchard:giant_apple":1}}` 设定播种者等级、巨型概率、缩放、普通产量和特殊产物。`count` 是额外满篮数量，`harvest_basket: true` 会另外按普通作物的 `stacks_per_harvest` 计算手中收获量并应用农夫的增产专长。相同作物合篮时保留最高品质。巨型作物必须至少有一份产物。选中 `crop` 后可读 `pollinatable`、`mature_variants`、`giant_level` 和以百万分之一计的 `giant_chance_ppm`。

声明灌溉作物或订阅 `farm_water_changed` 后，宿主在水文步结束时更新农田水量。用 `send(FIELD, "water", "", 半径)` 读取。任一半径水量或淹水格数变化时，每田每水文步至多通知一次，`owner` 为城镇，`actor` 为区域编号，`pos` 为起点，`input` 为半径 8 的总水量，`args[0]` 为淹水格数。首轮干田无变化时不通知。可结合已有季节、天气事件提交修正。

## 设备与调用

偏移相对于家具锚点，随朝向旋转，各轴为 -16 到 16。泵两口必须不同，流量为每次处理 1 到 16。设备默认停机或开闸。关闭闸门阻断所在格的水流，水量保存在原格。开闸或拆除后恢复流动。设备状态随安装家具同步和保存。

| 调用 | a | b | n | 结果 |
| --- | --- | --- | --- | --- |
| `WATER_VOLUME` | 中心坐标文本，如 `20,8,40` | 空 | 0 到 8 | 同一高度方形范围的即时物理水量，包含闸内存水。UI 也可查询 |
| `WATER_DEVICE` | 家具编号的十进制文本 | 空 | 0 停泵或开闸，1 正向或关闸，-1 反向泵送 | 仅设备声明包能操作本城已安装且未在拆迁的设备 |
| `WATER_PIPE`（362） | 家具编号的十进制文本 | 方向文本 0、1、2、3、4 依次为上、前、左、后、右 | 管节数 | 仅本包水泵，管路和出口不能超界或被阻挡。收回时方向和长度都填 0 |
| `FARM_MODIFIER` | 农田编号的十进制文本 | 空 | 1 到 10000 | 设置本包对本城该田的千分比倍率，1000 移除。各包按命名空间排序逐项相乘，每步限制在 0.001 至 10 倍 |

写入仅限模拟回调，返回 1 表示已接受，0 表示条件不满足，参数错误返回 `INVALID`。用 `UI_ACTION` 请求服务端操作。选择 `furniture` 后读取 `water_device`（0 普通、1 泵、2 闸）、`water_mode`、`water_moved`（上次泵送的有向实际水量）。开启后从下一水文步按设备编号轮流处理，每步最多处理 128 台泵。取水不足、出口饱和或阻挡会限制流量，无法转移时不扣水。

```rust
//在声明设备的模组 action 回调中，subject 是家具编号。
let Some(id) = (unsafe { call.subject.read() }) else { return ERROR };
let accepted = unsafe { call.send(WATER_DEVICE, id, "", 1) };
```
