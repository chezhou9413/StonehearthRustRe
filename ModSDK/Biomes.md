# 注册群系

在清单顶层声明 `"biome_defs": "file(biomes/index.json)"`。一个包可以追加多个群系。[山谷示例](examples/foundry/biomes/index.json)继承本体温带的[生态表](examples/foundry/biomes/valley.json)和[地形表](examples/foundry/biomes/terrain.json)，调整夏季起始日和平原比例。

```json
[
  {
    "id": "foundry:biome:valley",
    "climate": "temperate",
    "ecology": "file(valley.json)",
    "generation": "file(terrain.json)",
    "card": "/stonehearth/data/biome/images/temperate_400x300.png"
  }
]
```

- `id` 使用本包命名空间且全局唯一。内置三项编号固定，后续按加载顺序排列，含内置最多 256 项。跨包引用和持久状态使用完整标识。
- `climate` 取 `temperate`、`desert` 或 `arctic`，决定共用的基础美术与气候规则。`card` 是选择页图片，需在已挂载资源中存在。
- `ecology` 提供名称、描述、开局季、天气、生长和腐坏倍率、采矿表与季节颜色。一年 84 天，四季的 `start_day` 按春夏秋冬从 0 严格递增到至多 83。尽量用 `mixins` 继承已有表，再覆盖需要调整的项。
- `generation` 配置地形和植被。各季色板可用 `water_shallow` 和 `water_deep` 指定浅水与深水的十六进制 RGB 颜色，例如 `"#827343"`。未指定时使用气候默认水色。作物可为完整群系标识指定偏好季节。野生动物和牧场见[动物规则](Animals.md)。

新建地图时在群系卡片间翻页。独立服务端可用 `--biome foundry:biome:valley`。DLL 通过 `read_string(":biome")` 读取当前完整标识，`send(QUERY, "is_biome", "foundry:biome:valley", 0)` 判断是否匹配，`send(QUERY, "biome", "", 0)` 返回本局目录编号。存档和联机会检查目录身份，改变加载顺序后不能沿用之前缓存的编号。
