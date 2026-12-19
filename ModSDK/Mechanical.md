# 机械动力与自动生产

清单顶层添加 `"mechanical_defs": "file(data/mechanical.json)"`。纯数据包即可运行。原生处理器需声明支持机械接口的 `native.min_api`，可用 [Rust 常量](sh_mod_api/src/lib.rs) 和 [C 头文件](include/sh_mod.h)。

## 一条水轮加工线

以下示例的四种家具和两种物品需要在本包另行注册。按示例方向沿 X 轴放置水轮、输入箱、磨坊、输出箱，相邻锚点各相距一格。实际模型较大时把相邻两侧的端口偏移同步改为真实锚点距离。

```json
[
  {
    "item": "milling:wheel",
    "ports": [[1, 0, 0]],
    "output": 8,
    "water": { "cell": [0, -1, 1], "minimum": 8, "downstream": [0, -1, 2] }
  },
  {
    "item": "milling:grain_bin",
    "ports": [[-1, 0, 0], [1, 0, 0]],
    "storage": "input"
  },
  {
    "item": "milling:mill",
    "ports": [[-1, 0, 0], [1, 0, 0]],
    "process": {
      "power": 5, "priority": 10, "ticks": 120,
      "inputs": [{ "item": "milling:grain", "count": 2 }],
      "product": { "item": "milling:flour", "count": 1 },
      "maintain": 20
    }
  },
  {
    "item": "milling:flour_bin",
    "ports": [[-1, 0, 0]],
    "storage": "output"
  }
]
```

- `item` 可用物品 URI 或短键。每种家具只能注册一次，不能与燃料仓、宝箱或摊位共用。仅填 `item` 和 `ports` 可定义传动轴。
- 端口和取水点以家具锚点为原点，按摆放方向旋转。仅同城、已安装、开启且端口互指的设备连通。关停中转设备会断开线路。每轮检查移动和拆除，只在布局变化的城镇重建连接。
- `output` 为额定动力值。未指定 `water` 时恒定输出。水轮进水格水量须达到 `minimum`（1～16）。指定下游格时还要求下游水量更低，采样出界时停机。该模型按水位差判定，不测瞬时流速。
- `storage` 可选 `input`、`output` 或 `shared`。箱柜必须有公开的 `stonehearth:storage`。使用 `input_crate` 和 `output_crate` 让搬运工补料和运走成品，输入箱应设置匹配筛选。共享箱既可取料也可收货，同一份实物仍位于原箱。各箱均按当前筛选收货。
- 每种配方支持多种原料和一类成品。`ticks` 为满功率时的正整数模拟步数，每 5 步分配一次，完工时间向上取整到整轮。`priority` 默认 0，值大者优先，同值按设备编号升序。`maintain` 可省略，填写时按全城可领取实物与本轮已安排的同类产出判断，允许末批超过目标。

## 配方切换与可变功率

API 3 的设备可以把单个 `process` 换成非空的 `processes` 数组。两者不能同时提供。默认使用第一项，序号从 0 开始。切换时清除本批尚未完成的工时，保留累计批数、开关和已经完成的实物。重复选择当前配方保留进度。

```json
{
  "item": "milling:mill",
  "ports": [[-1, 0, 0], [1, 0, 0]],
  "processes": [
    {
      "power": 8, "min_power": 2, "ticks": 120,
      "inputs": [{ "item": "stonehearth:food:wheat:wheat_bale", "count": 5 }],
      "product": { "item": "stonehearth:food:flour", "count": 2 }
    },
    {
      "power": 8, "min_power": 2, "ticks": 150,
      "inputs": [{ "item": "stonehearth:food:corn:corn_basket", "count": 5 }],
      "product": { "item": "stonehearth:food:corn_meal", "count": 3 }
    }
  ]
}
```

`min_power` 允许设备在动力不足时减速运行，范围为 1 到 `power`，默认等于 `power`。每轮按分配功率除以额定功率折算工时。上例拿到 4 点动力时速度为一半，不足 2 点时停机。未满一步的工时随设备存档。

在模拟端选择本城的 `furniture` 后，调用 `send(MACHINE_RECIPE, "", "", 1)` 切换到第二种配方，受理返回 1。无效设备或超出范围的序号返回 `INVALID`。客户端使用 `UI_ACTION` 发送请求，权威端在处理器中复核设备归属和类型。

## 水量与落水驱动

API 3 支持将水轮的 `water` 整段替换成 `wheel`。下例中底部三格浸满水时提供额定动力的 40%。左右两侧各有一列落水采样点。

```json
{
  "item": "milling:wheel",
  "ports": [[1, 0, 0]],
  "output": 20,
  "wheel": {
    "bottom": [[-1, -1, 1], [0, -1, 1], [1, -1, 1]],
    "bottom_percent": 40,
    "left": [[-1, 1, 1]],
    "right": [[1, 1, 1]],
    "flow_at_full": 64
  }
}
```

- 三组采样点均不能为空，坐标随设备旋转。`bottom` 按各格实际水量占满格水量的比例求平均，再乘以 `bottom_percent`（0～100）。越界采样格计作无水。
- `left` 和 `right` 统计本轮穿过采样高度、向下跨越至少两格的实际水量。两组内外均不能重复同一列。采样高度包含源格，不含落点。左侧减右侧得到净落水量，绝对值达到 `flow_at_full` 时，仅落水就能提供额定动力。每满格水量为 16。
- 底部和侧面分别向下取整后相加，最大值不超过 `output`。设备只观测流体，水体由水文系统结算。

## 自动结算

房主或独立服务器在每轮扣除居民已预约的物品和在途货位，再按优先级预占本轮动力、原料与空间。设备只用同网箱柜，目标容量不足时不动原料。暂停、断电、缺货或满仓保留进度。下轮按当前预约重新计算，居民可以在两轮之间取走物品。只有本批完成时才统一扣料、生成普通品质实物并通知工坊与搬运系统。无人操作不会给居民发经验。

设备开关、进度、完成次数随家具存档和同步。恢复时要求使用一致的设备目录。线路编号取当前连通组中最小的家具编号，拆分后会改变，不能作为长期标识。

## 查询和操作

先选择本城已安装的 `furniture`，再以 `FIELD` 查询。面板显示最近一次模拟结算的结果。

| 字段 | 含义 |
| --- | --- |
| `mechanical`、`machine_enabled` | 是否为机械设备、是否已开启 |
| `power_network`、`power_generated` | 当前线路编号、本机发出的动力 |
| `power_supply`、`power_demand`、`power_used` | 同网总供给、额定需求、已分配的动力 |
| `power_rated`、`wheel_flow` | 额定输出与最近一轮净落水量，左侧为正 |
| `machine_recipes`、`machine_recipe` | 配方总数和当前配方序号。使用单个 `process` 时序号为 0 |
| `machine_recipe_product`、`machine_recipe_yield`、`machine_recipe_ticks`、`machine_recipe_power` | 按 `n` 指定的配方序号查看成品目录序号、产量、额定工时与额定消耗 |
| `machine_power`、`machine_min_power`、`power_received` | 当前配方的额定消耗、最低消耗与实际获得的动力 |
| `machine_ticks`、`machine_maintain` | 当前配方的额定工时与库存目标，未设置目标时返回 0 |
| `machine_progress`、`machine_completed` | 当前已工作步数、累计完成批数 |
| `machine_product`、`machine_yield` | 成品目录序号、每批产量 |
| `machine_inputs`、`machine_input`、`machine_input_amount` | 原料种类数、指定原料的物品序号和数量。后两项的 `n` 填从 0 开始的配方行号 |
| `network_stock`、`network_room`、`shared_stock` | `b` 填物品 URI，分别返回全网可用原料、匹配的可用出货位、其余共享箱可调入的物品数 |
| `machine_status` | 待机、关停、生产、缺动力、缺料、满仓、已达目标、工位忙分别对应 `MACHINE_IDLE`、`MACHINE_OFF`、`MACHINE_RUNNING`、`MACHINE_NO_POWER`、`MACHINE_NO_INPUT`、`MACHINE_NO_SPACE`、`MACHINE_SATISFIED`、`MACHINE_BUSY` |

在模拟端的操作回调中选中设备后调用 `send(MACHINE_ENABLE, "", "", 0)` 关停，最后一个参数传 1 恢复。无效设备或参数返回 `INVALID`。客户端通过 `UI_ACTION` 发送请求，处理器要复核本包允许操作的设备种类。

同网直接调拨时先选择目标输入箱或共享箱。用 `send(FIELD, "shared_stock", "milling:grain", 0)` 查看其余共享箱可用的谷物。模拟端调用 `send(MACHINE_PULL, "milling:grain", "", 2)` 将两件实物完整移入目标箱，保留品质和保鲜时间。目标无空间、断网、未完成首次分网或无法凑齐时返回 0，成功受理返回 1。每次回调只提交一笔调拨，不能与 `TAKE`、`CHANGE_GOLD` 或交货结算同批提交。预览只读最近一次网络状态，提交时重新核对连接和库存。
