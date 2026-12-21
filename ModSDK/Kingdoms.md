# 王国与战兽

接口等级 5。清单顶层的 `kingdom_defs` 指向一个数组，例如 `"file(data/kingdoms.json)"`。以下定义使用 valley 包内的标识。

```json
[
  {
    "id": "valley:kingdoms:brook",
    "base": "stonehearth:kingdoms:ascendancy",
    "name": "溪谷氏族",
    "description": "依溪而居的小部族，熟悉山地与林间小径。",
    "story": "的居民沿着溪水寻找新家。",
    "card": "/stonehearth/data/biome/images/temperate_400x300.png",
    "biome": "stonehearth:biome:temperate",
    "race": "goblin",
    "names": ["青叶", "涟漪", "小石"],
    "towns": ["青石渡", "苔溪"],
    "job_names": { "stonehearth:jobs:worker": "溪谷工" },
    "supplies": { "stonehearth:trapper:talisman": 1 }
  }
]
```

- `base` 取三个内置王国之一，决定生产、战役、默认物资包及基础职业。额外的 `supplies` 以实物发放。卡片资源、推荐群系、物资和职业必须已经登记。
- 可用 `"loadouts": "file(loadouts/valley.json)"` 指定本王国的物资包。文件顶层的 `loadouts` 按包标识列出选项，各包的 `content` 按条目标识填写物品（`uri` 和 `amount`）或金币（`"type": "gold"` 和 `amount`）。独立物资包要自行列出开局信物和原料，基础王国的赠品不会重复发放。
- `race` 支持 `human`、`goblin`、`orc`、`rabbit` 和已注册的扩展种族完整标识。可在 `residents` 数组里列出多种居民。开局和普通移民从中抽取，省略时使用 `race`。
- 可用 `exclusive_jobs` 数组列出只开放给指定王国的本包扩展职业。多个本包王国可共同列出同一职业。未列出的职业由原有职业表决定。`job_names` 只换显示名。
- 王国总数上限为 256，内置三项排在最前。单机、房主与客机按模组顺序展示，服务器支持 `--kingdom valley:kingdoms:brook`。可搭配 `--biome` 覆盖推荐群系。世界回调用 `read_string(":kingdom")` 读取本次回调所属城镇的完整标识。
- 用 [委托](Encounters.md) 的 `arrival.kingdom` 限定来访，`recruit` 使交货成功后有新居民加入。

## 自定义种族

在清单顶层写入 `"race_defs": "file(data/races.json)"`。文件是种族数组，见 [穗灯谷种族](examples/reedfolk/data/races.json) 与 [王国](examples/reedfolk/data/kingdoms.json)。

- `id` 用 `包名:races:短名`，`name` 支持翻译键。所有扩展包合计最多登记 251 个种族。跨包和再出发时使用完整标识。
- `bodies` 按发型序号排列，填 1 至 9 个 QB 路径。男性发型栏最多可选前 7 个。仅提供女性外观时可填 `female_only: true`。模型路径以命名空间开头，`scale` 为正数。
- `outfits` 按职业完整标识登记衣装。必须提供 `stonehearth:jobs:worker` 作为工人装束。未指定其他职业的衣装时，居民穿该职业的制服，已装备的胸甲优先显示。每项填写 `body`，可加 `female` 和 `helmet`。同名衣装矩阵替换身体对应部件。
- 身体沿用双足骨架。手掌、手指、脚掌、脚尖可分别绑定。可选的 `leftEar`、`rightEar` 随头部运动，`tail`、`tailTip` 随骨盆运动。尾巴两段沿 QB 的正 Z 延伸。
- `attributes` 按心智、身体、精神填写三项整数加值。首次创建时结算，结果限定在 1 至 6。
- `allowed_jobs` 为空时不额外限制，填写时需包含工人。`exclusive_jobs` 列出本包的种族专属职业，王国和种族的限制同时生效。

家具可在 `components.mob.model_yaw_degrees` 填写模型水平偏角。该值以度为单位，用于蓝图、放置预览和成品的朝向，碰撞格与存档角度保持不变。

壁挂配件默认要求背面有完整支撑。只有下沿固定在墙上的配件（如木制壁灯），可在 `components.stonehearth:entity_forms` 中设置 `"wall_mount_at_base": true`，让蓝图和施工只检查背面最下面一排。配件仍占用完整的碰撞空间。

## 接口等级 6 的王国外观

模型路径以命名空间开头，指向模组内的 QB 文件。客户端在生成外观模板时读取模型。只要资源已放在模组目录，玩家就无需安装对应的工坊包。

- `camp_models.banners` 依次提供初始营旗、活力、力量、巧思四个模型。未开放的路线可填 `null`。`camp_models.firepit` 指定初始火塘。
- `goblin_models` 适用于使用人形女性骨架的哥布林。`body` 指向身体模型，`hair` 和 `tattoos` 各提供至少一个模型。`outfits` 按完整职业标识指定 `body` 和可选的 `female`、`helmet`。没有专用服装时使用 `stonehearth:jobs:worker` 的条目。
- 以孵化或委托代替日报招募的王国可设置 `disable_daily_immigration` 为 `true`。剧情入籍与人口上限仍然生效。

## 城镇战役

`progression` 指向由三组路线组成的 JSON 数组，分别用于营旗、炉火、神龛。启用后由本包的 [剧情节点](Encounters.md) 投递晋升邀请。每条路线写明 `path`、`name`、`description` 和 `icon`。按菜单顺序展示，`path` 沿用基础王国对应的 0 至 2 号效果槽。

炉火与神龛使用 `requirements` 指定条件，支持 `happiness`、`give_item`、`stock_group`、`job_level`、`net_worth`。实物只计数，`give_item` 需写明 `keep_items` 为 `true`。`stock_group` 用 `material`、`count` 和 `label` 按材质统计一组物品。

炉火可用 `hearth` 指定升级实体。神龛的 `facility` 提供占地相同的普通、祝福两种实体，须用 `placed_item` 检查前者。`shrine.attributes` 按思维、身体、精神给出加值，`curiosity` 为好奇心倍率，`job_start_level` 为首次转职起始等级，上限为目标职业满级。

## 技能召唤

[战斗技能](Combat.md) 中面向敌方的技能可带以下 `summon` 字段。触发一次只召唤一群，数量 1 至 12，持续步数不超过技能冷却。每只战兽从物种列表独立抽取。

```json
{
  "summon": {
    "species": ["poyo", "fox"],
    "count": 3,
    "duration_ticks": 240,
    "interval_ticks": 24,
    "damage": 4,
    "speed": 3.5,
    "reach": 1.6
  }
}
```

物种支持 poyo、rabbit、squirrel、fox、raccoon、beetle、ant、doodles 和 whelp。可用 `model` 指定已挂载的 QB 路径，用 `scale` 指定正数缩放。攻击间隔按模拟步，速度按格每秒，攻击距离按格。战兽追击施法目标，击杀归施法者。切换职业、失去施法者或超时会解散，牧场和猎人不接管战兽。
