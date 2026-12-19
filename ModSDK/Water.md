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

上例基础周期为 4 天加 0 至 18 小时的均值，即 105 小时。夏季需要两倍时长。连续结果季切换时按未完成的比例调整，灌溉同样只影响剩余时间。`disable_renewal` 令植株在该季休眠，下个结果季开始新的周期。`destroy_resource` 控制换季时未采果实是否脱落。改种或休耕时清除未结果的多年生植株，成熟的最后一茬仍可采收。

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

声明灌溉作物或订阅 `farm_water_changed` 后，宿主在水文步结束时更新农田水量。用 `send(FIELD, "water", "", 半径)` 读取。任一半径水量或淹水格数变化时，每田每水文步至多通知一次，`owner` 为城镇，`actor` 为区域编号，`pos` 为起点，`input` 为半径 8 的总水量，`args[0]` 为淹水格数。首轮干田无变化时不通知。可结合已有季节、天气事件提交修正。

## 设备与调用

偏移相对于家具锚点，随朝向旋转，各轴为 -16 到 16。泵两口必须不同，流量为每次处理 1 到 16。设备默认停机或开闸。关闭闸门阻断所在格的水流，水量保存在原格。开闸或拆除后恢复流动。设备状态随安装家具同步和保存。

| 调用 | a | b | n | 结果 |
| --- | --- | --- | --- | --- |
| `WATER_VOLUME` | 中心坐标文本，如 `20,8,40` | 空 | 0 到 8 | 同一高度方形范围的即时物理水量，包含闸内存水。UI 也可查询 |
| `WATER_DEVICE` | 家具编号的十进制文本 | 空 | 0 停泵或开闸，1 正向或关闸，-1 反向泵送 | 仅设备声明包能操作本城已安装且未在拆迁的设备 |
| `FARM_MODIFIER` | 农田编号的十进制文本 | 空 | 1 到 10000 | 设置本包对本城该田的千分比倍率，1000 移除。各包按命名空间排序逐项相乘，每步限制在 0.001 至 10 倍 |

写入仅限模拟回调，返回 1 表示已接受，0 表示条件不满足，参数错误返回 `INVALID`。用 `UI_ACTION` 请求服务端操作。选择 `furniture` 后读取 `water_device`（0 普通、1 泵、2 闸）、`water_mode`、`water_moved`（上次泵送的有向实际水量）。开启后从下一水文步按设备编号轮流处理，每步最多处理 128 台泵。取水不足、出口饱和或阻挡会限制流量，无法转移时不扣水。

```rust
//在声明设备的模组 action 回调中，subject 是家具编号。
let Some(id) = (unsafe { call.subject.read() }) else { return ERROR };
let accepted = unsafe { call.send(WATER_DEVICE, id, "", 1) };
```
