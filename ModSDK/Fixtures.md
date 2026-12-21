# 配件的安装条件和外观状态

在模组清单顶层指定 `"fixture_defs": "file(data/fixtures.json)"`。安装条件可由纯数据包声明，切换状态使用 `native.min_api = 2`。下面的 `item` 需替换为已登记的可安装家具，资源路径从此定义文件所在目录解析。

```json
[
  {
    "item": "canals:pump",
    "requires": [
      { "type": "support", "offset": [1,-1,0] },
      { "type": "water", "offset": [0,-1,-1], "minimum": 8 },
      { "type": "air", "offset": [0,2,1] }
    ],
    "states": [
      { "name": "running", "model": "file(pump_on.qb)", "effect": "file(spray.json)" },
      { "name": "stalled", "model": "file(pump_stopped.qb)" }
    ]
  }
]
```

## 安装和施工

在可摆放物品的 `components.stonehearth:entity_forms` 中指定 `"build_on_site": true`，可在没有成品时从摆放菜单选址，由工人就地施工。施工无需材料，取消未完工的蓝图不会产生物品。有库存时仍可搬运成品。

同一物品只能注册一次。可以只写 `requires` 或 `states`。所有附加条件必须同时满足，还要通过家具原有的占地和支撑检查。`offset` 以家具锚点为原点，按九十度旋转，每轴允许 -16 到 16，同一格只允许一项条件。

| 条件 | 含义 |
| --- | --- |
| `support` | 已有的实心地形、永久建筑或同一蓝图里将砌筑的结构。配件会等相应结构施工完成，脚手架和临时梯不提供永久支撑 |
| `water` | 检查指定格的实际水量。`minimum` 从 1 到 16，16 为整格。计划中将挖除或填实的格子不满足要求 |
| `air` | 指定格应为空气，不能有已建成的阻挡物或将砌筑的结构。施工时复核实际情况 |

附加条件在放置预览、提交、搬迁、整栋蓝图的支撑检查以及安装工序生效。已安装后不再持续检查环境。需要动态开关设备可结合[水利接口](Water.md)。

## 调用

| 调用 | a | b | n | 结果 |
| --- | --- | --- | --- | --- |
| `FIXTURE_CAN_PLACE` | 锚点文本，如 `20,8,40` | 物品短键或 URI | 朝向角度 0、90、180、270 | 1 可放，0 位置不符。仅检查位置，不预定库存或工位，UI 可用 |
| `FIXTURE_STATE` | 本物品的状态名，空串恢复原状 | 空 | 已安装的家具编号 | 1 接受，0 表示物件、权限或状态无效。仅允许声明该物品状态的模组在本城模拟回调中提交 |

在选中 `furniture` 或 `station` 后用 `read_string(":visual_state")` 查询当前状态名，默认状态为空。状态与家具一起保存和同步。仅客户端载入并绘制 QB 与效果，服务器核对路径和定义目录。替换模型沿用原家具的轴心和比例，暂时覆盖原有动作模型，碰撞、寻路和生产预约保持不变。效果沿用已有粒子和灯光轨道，离开状态时移除对应发射器。

```rust
//在本包的模拟回调中切换到运转外观，actor 是已安装的家具编号。
let accepted = unsafe { call.send(FIXTURE_STATE, "running", "", call.actor.into()) };
```

## 分段设施与漂浮物

在 `fixture_defs` 的物品行声明 `extension`，也可以用 `floating_mm` 指定摆件相对水面的高度，单位为千分之一格。伸展长度、收回和迁址由房主结算，选择设施后从面板操作。水路的 `pipe` 仍通过泵的接管命令操作。

| 字段 | 约束及用途 |
| --- | --- |
| `kind` | `bridge` 可站立，`ladder` 可攀爬，`axle` 末端接入传动网，`fixture` 和 `decoration` 绘制伸缩段，`pipe` 使用水路 |
| `max_length` | 每个方向最多可接 1 至 64 段 |
| `axes` | 1 至 6 项，`direction` 是无重复的局部单位轴向。第 n 段占用 `direction × n` 加 `lo` 至 `hi` 的闭区间，第 1 段从锚点外开始 |
| `axes[].model` | 非空模型列表，使用 `命名空间/目录/模型.qb#矩阵名`。根层的 `random` 决定按段抽取或依次循环 |
| `axes[].origin`、`offset`、`turn`、`scale` | 首段位置及旋转后的枢轴偏移用千分之一格，转角为 90 度的整数倍，缩放为万分之一格 |
| `opened`、`end` | 可选，伸长时替换根部模型或附加端点模型。齿轮箱的端点在最后一段外额外占用一格 |

活动表中的 `refits` 可为感应门提供两条同物品指令。用 `door: true` 关闭畜门，`door: false` 打开，工种按各条的 `jobs` 列表限制。关闭后牧场动物无法自行穿越。
