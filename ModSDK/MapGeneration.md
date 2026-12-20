# 地图选项与生成回调

在清单顶层用 `"map_options": "file(data/options.json)"` 注册选址页控件。生成算法通过目录模组的原生 DLL 接入，清单中声明 `native.min_api = 4`。同一份定义供单机、房主和独立服务端使用。

## 选项定义

```json
[
  {
    "id": "valley:lakes",
    "group": "水系",
    "label": "生成湖泊",
    "default": 1,
    "max": 1,
    "biomes": { "stonehearth:biome:desert": 0 }
  }
]
```

- `id` 必须带本包命名空间且不能重复。控件按模组和定义顺序排列，连续相同的 `group` 共用小标题。标题、标签以及选项文字可写成 `@valley.词条`，由本包词典翻译。
- 取值是从 0 到 `max` 的整数。提供 `choices` 字符串数组时，长度必须为 `max + 1`，按下标选取。省略时，最大值为 1 显示复选框，其余显示滑块。
- `biomes` 使用完整群系标识覆盖 `default`，可引用未启用的群系。独立服务端可重复传入 `--map-option valley:lakes=0` 这样的参数。
- 存档和联机快照保留本局指定的值。重建时检查选项定义、生成回调、DLL 和顺序。预览和建图会分别调用生成器，始终根据种子和传入数据计算，不可依赖全局可变状态、系统时间或无序遍历结果。

## 矿脉和地标矿石

把地层合并到 `stonehearth:terrain_blocks`，下例登记名为 `valley:slate` 的矿石。

```json
{
  "block_types": { "valley:slate": { "tag": 940, "kind": "valley:slate" } },
  "default_colors": { "valley:slate": "#586078" },
  "selectable_kinds": { "valley:slate": "valley:ui:slate_block" }
}
```

- `default_colors` 中的标签按 `block_types` 的数值编号排序，最多登记 32 个扩展色号。编号要互不重复。群系四季色板中的同名颜色优先。多个标签可以共用一个 `kind`。
- 在 `stonehearth:mining:base_loot_table` 的 `mineable_blocks` 中按 `kind` 定义采矿掉落，群系也能分别覆盖权重。`selectable_kinds` 可指定具有 `entity_data.stonehearth:catalog.display_name` 的实体作为矿种提示，省略时显示权重最高的物品名。
- 掉落表的实物项可用 `quality` 指定 1 至 4 的固定品质，或按高到低累计概率。例如 `"quality": [[4, 0.02], [3, 0.4], [2, 0.4]]` 表示每份抽中的实物有 2% 为四级、40% 为三级、40% 为二级，其余为普通品质。采集、畜产和宝藏使用相同的掉落规则。
- 地下矿脉通过 `stonehearth/scenarios/scenario_index.json` 的 `static.scenarios` 注册。场景继承 `/stonehearth/scenarios/static/terrain/ore_vein/ore_vein.json`，`kind` 取地层标签，`biomes` 限制生成群系。用 `weight`、`data.num_veins_min/max`、`data.vein_length_min/max`、`data.vein_radius` 和 `data.mother_lode_radius_min/max` 控制分支与主矿体。
- 地表矿石由 QB 地标生成，在 `stonehearth:landmark_blocks` 中把刷子颜色映射为地层标签，例如 `"#586078": { "terrain_tag": "valley:slate" }`。矿脉和地标使用同一采矿表，地卜师的召唤地层也能使用该标签。

## 原生回调

```json
[
  { "id": "valley:terrain", "target": "map_profile", "method": "terrain" },
  { "id": "valley:water", "target": "map_features", "method": "water" }
]
```

两个目标都使用事件阶段，分别按通用排序规则执行。可用绑定的 `subject` 限定群系。帧内 `subject` 为实际群系标识，`input` 为世界种子，`send(GET, "valley:lakes", "", 0)` 返回当前选项，未注册返回 `INVALID`。失败时用 `log` 写明原因并返回 `ERROR`，本次生成随即停止。

### 地形参数

在 `map_profile` 中用 `unsafe { frame.map_profile() }` 借用本局的 `MapProfile`。C 接口通过 `SH_MAP_PROFILE` 取得 `ShMapProfile*`。

| 字段 | 范围和含义 |
| --- | --- |
| `tiles` | 实际地图边长，以 256 格为一块，允许 1 至 9，默认 5 |
| `lakes`、`valleys` | 0 跳过，1 生成群系湖泊或平原洼地 |
| `plains_percent` | 1 至 100，平原高度分位数 |
| `octaves`、`persistence`、`bandlimit`、`aspect_ratio` | 地形噪声层数为 1 至 8，其余为正数 |
| `relief`、`rock_shift` | 正的起伏倍率和地下岩面偏移格数，偏移绝对值不超过群系最高地形 |
| `land_density`、`water_density` | 即时地表地标和水景的密度与数量上限倍率，0 至 100，默认 1 |

### 地貌特征

`map_features` 在湖泊之后、植被之前执行。用 `unsafe { frame.map_cells() }` 借用按行排列的地貌格数组，C 接口通过 `SH_MAP_CELLS` 取得 `ShMapCell*`。帧的 `args` 依次为格网宽度、高度、单格边长、瓦片边长。访问坐标用 `z * width + x`。所有指针仅在本次回调内有效。不得跨线程使用、重复可变借用或修改帧的尺寸数据。

每格的 `elevation` 和 `terrain` 为只读高程与地形带。地形带 0、1、2 依次表示平原、丘陵、山地。可写 `water` 为 0、1、2，依次表示无水、浅水、深水。可写 `thickness` 为地层厚度，65535 表示填至基岩，0 表示虚空，虚空格的水体必须为 0。生成器负责在水面与虚空之间留出岸线。
