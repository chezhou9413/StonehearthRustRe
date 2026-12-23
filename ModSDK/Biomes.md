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

## 封闭洞穴

参见[星穹溶洞](examples/reedfolk/biomes/index.json)。设置 `cavern` 会生成由接顶山体和拱肩分隔的洞厅。所有王国均可选择洞穴，王国的家园设置仅决定默认推荐。洞顶和边界是基岩，俯视时隐藏顶层。地下河用格为单位，`river_spacing` 至少为 96，`river_width` 至少为 4，至多为间距的三分之一。

- `wildlife` 按 `habitat` 分配河岸 `bank`、菌林 `grove` 和岩脊 `ridge` 的动物。`base` 指定基础物种和骨架，`name`、`model`、`scale` 分别指定本地化名称、模型和缩放，`group` 为每群 1 至 8 只。
- `guardians` 的 `entity` 引用 [战斗定义](examples/reedfolk/biomes/guardians.json)中的 `spawns`，`leash` 为 1 至 64 格的守巢范围。和平模式不放置守卫。
- 洞内[发光植物](examples/reedfolk/flora/tide_large.json)在 `entity_data` 下用 `sh_core:glow` 指定 `color`、`height` 和 `radius`。采空后停止发光。[头灯](examples/reedfolk/entities/headlamp.json)使用头盔槽和 `stonehearth:lamp`，光源轨道跟随佩戴者转向。

## 群岛与飞行坐骑

[龙骑士](examples/windroost/biomes.json)在任意群系提供骑乘，并单独提供可选的「风栖群岛」地图。将 `ModSDK/examples/windroost` 复制到 `mods/windroost` 后，在模组管理中启用。

- `archipelago` 与 `cavern` 互斥。原版生成器按地图种子、尺寸和地形参数生成宏块，再沿低处分海。平原比例作用于剩余陆地。海峡宽度与两岸高差决定海拱和风道的位置，预览与落地共用同一份蓝图。
- `sea` 是最上层海水格上方的整数高度。`ocean_percent` 取 1 至 90，指定分海所用的高度百分位，岸线细化后实际水面面积会有变化。`lift_radius` 取 16 至 128 格，控制临海高崖前的上升气流半径。
- `mount.all_biomes` 为 true 时，其他未配置坐骑的群系也可使用这只坐骑。多个模组提供共享坐骑时取加载顺序中的最后一个。模型、骨架和音效只加载一次。
- `card` 指定选图预览。`mount.icon` 可单独指定坐骑头像，省略时沿用 `card`。`mount.name` 指定选中面板和骑乘提示中的名称，支持模组词条，如 `@windroost.species`。
- `mount.fire_drake` 定义第二只可喷火的坐骑，使用独立的 `name`、`icon` 和 `model`，与普通坐骑共用骨架。模型必须包含全部同名矩阵。`head` 和 `mouth` 分别是头部枢轴和嘴尖的模型体素坐标。骨架关节的 `fire` 指定喷火时的角度，头部设置 `aim: true` 后会跟随瞄准俯仰。
- `fire_drake.range` 为喷火长度，`radius` 为扇面末端半宽，单位为格。`power` 为每次命中的基础伤害，`interval_ticks` 为两次结算之间的模拟步数，每秒 20 步。
- `fire_drake.fireball` 必填。`range` 为射程，`speed` 为每秒飞行格数，`radius` 和 `crater` 分别为爆炸伤害和方块破坏半径，`power` 为基础伤害，`cooldown_ticks` 为发射间隔步数。两种攻击均由房主或独立服务端判定遮挡、灼烧和方块破坏。
- `mount` 指定多矩阵 QB 的 `model`、骨架表 `rig`、每体素格数 `scale`、以爪底为原点的骑手眼位 `seat`、巡航和俯冲速度 `cruise` 与 `dive`、拍翼周期秒数 `flap_seconds`。音频 `sounds` 依次是拍翼、回应和风声三个 Ogg 文件。
- [骨架表](examples/windroost/rig.json)按父级在前排列，每个 `name` 对应 QB 中唯一的同名矩阵，最多 64 个。枢轴 `pivot` 使用模型体素坐标，Y 向上，头朝负 Z。关节默认继承父级旋转。`absolute` 仅继承连接点，便于沿翼展分别指定角度。
- `rest`、`air` 在地面与展翼间插值。`beat`、`turn`、`brake`、`tuck`、`breath`、`sway`、`pet` 分别控制拍翼、侧头或转弯、制动、收翼、呼吸、摆尾和抚摸。角度单位为度，依次绕 X、Y、Z 旋转。`delay` 是拍翼与摆尾的相位差，单位为弧度。`compress` 是收翼时沿局部 Z 的缩短比例。`blink` 是闭眼时眼睑矩阵的平移量。`rider_only` 部件只在本地骑手的第一人称视角绘制，第三人称显示坐在鞍上的骑手。

## 选图和联机

新建地图时在群系卡片间翻页。独立服务端可用 `--biome foundry:biome:valley`。DLL 通过 `read_string(":biome")` 读取当前完整标识，`send(QUERY, "is_biome", "foundry:biome:valley", 0)` 判断是否匹配，`send(QUERY, "biome", "", 0)` 返回本局目录编号。存档和联机会检查目录身份，改变加载顺序后不能沿用之前缓存的编号。
