# Mod API 13 开发指南

这套 SDK 的入口仍是 `sh_mod_bind_v1`。使用这里的 DLL 接口时，在清单里填写 `"native": { "library": "bin/my_mod.dll", "defs": "data/native.json", "min_api": 13 }`。请把库名换成自己的编译产物。纯数据模组只需要清单与定义。开发者模式只影响调试命令，正常召唤、属性和界面不需要它。

## 第一个数据包

将以下两个文件放在游戏目录。模组管理里启用「小镇厨房」后，新鲜度与饱腹效果就会从品质表取值。核心定义 `sh_core:modifiers` 已在本体注册，未配置的属性沿用标准规则。

`mods/town_kitchen/manifest.json`

```json
{
  "info": {
    "namespace": "town_kitchen",
    "name": "小镇厨房",
    "version": "1.0.0",
    "dependencies": ["sh_core"]
  },
  "mixintos": {
    "sh_core:modifiers": "file(data/food.json)"
  }
}
```

`mods/town_kitchen/data/food.json`

```json
{
  "quality": {
    "mixintypes": { "food_shelf_life": "override", "food_satiety": "override" },
    "food_shelf_life": [1, 1.15, 1.3, 1.45],
    "food_satiety": [1, 1.1, 1.2, 1.3]
  }
}
```

品质依次为普通、优良、精良、大师。对象逐层合并，数组默认追加。替换四档曲线、配方原料或完整的单位列表时，请在数组所在的父对象声明 `mixintypes`。多个包共同注册 `mod_units`、`map_ecology` 时直接追加各自条目。使用 `dependencies` 声明必需内容，`load_after` 只要求双方同时启用时的顺序。

## 现成示例

将选中的示例目录复制到游戏 `mods` 下，保持 `mods/<命名空间>/manifest.json` 的层级。不要把整个 SDK 放入 `mods`。包含 DLL 的包需要玩家自行核对来源并信任。客户端和独立服务端使用相同的包、加载顺序和 DLL。涉及世界生成、单位目录或装备身份的示例建议从新局开始。

| 示例 | 读代码的入口 | 依赖和使用方式 |
| --- | --- | --- |
| 枪手 | [gunner](gunner/README.md) | 铁匠制作转职武器，射击使用预判直线弹道 |
| 检查器与创造栏 | [sh_inspector](sh_inspector/src/lib.rs) | 普通模式查看目录和人物，房主开启开发者模式后可创建、编辑和放置 |
| 属性探针 | [api13_probe](api13_probe/src/lib.rs) | 首次触发记录输入与结果，面板按目标显示调用次数。没有对应食物或机关时计数可能为零 |
| 成长与装备 | [sh_overhaul](sh_overhaul/data/modifiers.json) | 品质、词条、职业、偏好、袭击、近战和弓箭 |
| 储物扩容 | [sh_capacity](sh_capacity/manifest.json) | 按材质标签选择需要扩容的公共箱柜 |
| 火枪与强弩 | [sh_marksman](sh_marksman/manifest.json) | 需要 `sh_overhaul`、`gunner` 和 `stonehearth_ace` |
| 城里城外 | [sh_banter](sh_banter/src/lib.rs) | 在活动切换时发字幕，居民升级时发短公告 |
| 幼龙召唤 | [sh_dragon_call](sh_dragon_call/src/lib.rs) | 需要注册四系幼龙的适配版 ACE。居民面板选择幼龙，8 格内选点，消耗 3 份金片。每座城镇每种限 1 只 |
| 分层洞厅 | [sh_caves](sh_caves/src/lib.rs) | 新建地图时寻找满足高度差的崖壁，平地不会强行开洞 |
| 洞内生态 | [sh_cave_wildlife](sh_cave_wildlife/data/biome.json) | 需要 `sh_caves` 和适配版 ACE、沼泽哥布林、芦苇族、群岛 |
| 五景水族箱 | [sh_aquarium](sh_aquarium/data/aquarium.json) | 需要适配版群岛、ACE 和芦苇族。在渔夫工坊制作水族箱，摆放后按实例选景 |

SDK 根目录中的 `cargo build --workspace --release --locked` 可同时编译 Rust 示例。将目标 DLL 复制到各清单的 `native.library` 路径。游戏安装包中的示例已经带有 Windows x64 库。其他语言可参照 [C 头文件](include/sh_mod.h)，回调、切片、地图指针只在本次调用期间有效。

## 数值与品质

按 [接口手册](README.md) 注册 `phase = prefix` 或 `postfix`，可按 `subject` 过滤，并使用 `before`、`after`、`priority` 排序。下面的后置处理器将弓手射程提高两格，入口签名见 [Rust SDK](sh_mod_api/src/lib.rs)。

```json
[
  {
    "id": "my_mod:archer_range", "method": "range", "target": "attack_range",
    "phase": "postfix", "subject": "stonehearth:jobs:archer"
  }
]
```

```rust
use sh_mod_api::{Call, CONTINUE, handlers};

//结果只依赖当前输入，便于宿主缓存。
unsafe extern "C" fn range(ptr: *mut Call<'_>) -> i32 {
    let call = unsafe { &mut *ptr };
    if call.args[0] == 1.0 { call.result += 2.0; }
    CONTINUE
}
handlers!("range" => range);
```

| 绑定目标 | 输入、结果及单位 |
| --- | --- |
| `max_hp`、`move_speed` | 当前生命上限或移动速度属性。生命上限至少为 1，普通居民最终移动速度仍受心情和负重影响。`subject` 是职业别名，`actor / owner / level` 是居民、城镇和职业等级 |
| `attack_speed` | 基础速度倍率，1 为原速，限定在 0.05 到 100。主机再按武器节奏或装填时间锁定动作 |
| `attack_range` | 格。近战的目标半径在这一步之后计算 |
| `armor_pierce` | 忽略护甲比例，0 到 1。与穿透多少个目标分开计算 |
| `food_shelf_life`、`food_satiety`、`food_buff_duration` | 保鲜时长、饱腹值和食物状态时长的倍率 |
| `gizmo_ammo`、`gizmo_damage`、`gizmo_range` | 机关最大使用次数、伤害和射程的倍率 |

五个居民目标按照职业、等级、居民、城镇、输入和远程标记缓存。后三个战斗目标的 `args[0]` 在远程时为 1，近战为 0。六个品质目标在装载时按适用物品编译，`subject` 是物品 URI，`args[0]` 是 1 至 4 的品质。回调只能依赖这些输入，不可用计数、帧号或当前随机数驱动数值。探针的计数仅用于显示。

`craft_time` 的 `args[0..4]` 依次为工作台实例编号（无工位为 0）、工位耗时倍率、有效体魄、家具偏好工效增量。工位组件 `stonehearth:workshop.crafting_time_modifier` 填正数，0.8 表示基础耗时的八成。配方可填写 `required_kingdom` 限定王国完整标识。工坊、自动补料和下单均按所属城镇过滤。

## 装备与生活规则

[完整配置](sh_overhaul/data/modifiers.json) 中的键均位于 `sh_core:modifiers`。

- `quality` 提供六种同名品质曲线。`fixture_durability` 提供门窗等防御设施的四档正耐久倍率。
- `storage` 使用 `factor` 和 `include_tags`，可填 `exclude_tags`。公共箱柜以外的内部槽、供料箱、出货箱、宠物食盆不参与。容器组件 `stonehearth:storage.decay_rate` 取非负倍率，0 暂停腐败。食物按存放环境结算。
- `growth` 用职业别名分组。超过 `after` 后每级按 `damage / health / speed / range` 提供比例增长，0.05 表示每级 5%。职业定义由 `max_level` 控制上限，增加等级时仍要准备相应的经验和技能数据。
- `affinity` 配置半径 `radius`、游戏小时数 `hours`，`work` 和 `combat` 按喜欢、挚爱、厌恶填三项相对增量，`reveal_dislikes`、`variants` 控制发现与款式。`body_work_rate` 表示每点有效体魄的工效增量。
- `affixes` 的每个池按 `items` 或 `slots` 和 `material_any` 匹配，`counts` 是四组数量上下限。每个 `entries` 条目写 `kind / label / weight / ranges`，同一 `group` 互斥。四组取值范围使用整数，属性是点数或百分点。实物编号与池的 `seed` 决定结果，转移和穿脱不会换一套词条。
- 词条种类按读数编号从 1 开始，依次为 `mind`、`body`、`spirit`、`attack`、`defense`、`speed`、`lifesteal`、`crit_chance`、`crit_damage`、`thorns`、`shield_defense`、`max_hp`、`shield_bash`、`courage`、`willpower`。盾击减速时长和比例由 `shield_bash.seconds / fraction` 指定。反伤使用 `HIT_REFLECT`，不会再次触发反伤。
- `raids.peaceful / normal / hard` 控制袭击人数倍率 `count`、节奏 `pace`、落位范围 `radius / padding`。可用 `health / armor` 设置难度倍率。单独单位的 `difficulty` 按和平、普通、困难填写三组 `health / weapon / armor`。


## 单位、战宠与召唤

用 `mixintos` 指向 `sh_core:creature_combat`。下面的实体、动作、调校与费用是字段示意，请把测试命名空间替换为自己的定义。

```json
{
  "mod_units": [
    { "kind": "monster", "entity": "example:monsters:warden", "base": "stone_golem",
      "tuning": "example:data:warden", "weapon": "example:weapons:mace" },
    { "kind": "critter", "entity": "example:pets:wisp", "attack": true,
      "profile": "example:companion:wisp",
      "summon": { "action": "example:call", "item": "stonehearth:refined:gold_flakes",
                  "count": 3, "radius": 8, "limit": 1 } }
  ]
}
```

`entity` 全局唯一。模型、骨架和动作表取自实体，可用 `variant / idle / run / name` 指定外观与命名。怪物的 `base` 填已注册的战斗原型，武器必须能解析出近战或远程动作。`tuning` 提供属性、装备和掉落表。普通中立生物填 `kind = critter`，水生个体填 `aquatic = true`，水生个体不能使用陆地战宠追击。可为战宠设置 `attack_clip` 和 `effects.attack`，后者由 `source` 特效路径和可选的 `bone` 骨名组成。怪物的 `effects` 键使用已装载的近战动作名。

战宠属性另写入 `sh_core:modifiers.companions`，键为 `profile` 或生物 URI。可在多个生物上复用同一份配置。

```json
{
  "companions": {
    "example:companion:wisp": {
      "motion": "fire_breath", "duration": 2.53, "contact": 1.15, "cooldown": 2.53,
      "aggro": 22, "chase": 40, "reach": 1.8, "body_radius": 0.7,
      "radius": 4, "targets": 12, "pierce": 0,
      "effect": { "kind": "burn", "seconds": 15, "base": 1, "growth": 0.07, "cap": 1.63 },
      "xp_per_kill": 50, "levels": [300, 600, 900, 1500, 2100, 2700, 3600, 4500, 5400],
      "health_growth": 0.1, "power_growth": 0.1, "armor_growth": 0.15
    }
  }
}
```

动作可选 `melee / bite / claws / chromatic_breath / fire_breath / ice_breath / nature_breath`。效果可选 `burn / poison / slow / vulnerable`。伤害按每秒点数填写，减速和易伤按小数填写。`levels` 是每次升级的经验需求，九个门槛对应十级。范围攻击锁定落点，到达 `contact` 秒时对半径内至多 `targets` 个目标生效。

在绑定的 `action` 中发送 `SPAWN_UNIT`，`a` 为生物 URI，`b` 为 `x,y,z`，`n` 为己方居民 ID。房主校验动作、费用、站位、距离、视线及存活上限后结算。半径为 1 到 32 格，存活上限为 1 到 64。普通客机只能请求明确声明 `remote = true` 的动作。实例见 [幼龙召唤](sh_dragon_call/src/lib.rs)。

## 武器、陷阱与炮塔

`entity_data` 中的 `stonehearth:combat:weapon_data` 可以这样配置一把多目标直射武器。炮台在自身的 `stonehearth:equipment.items` 引用武器，`stonehearth:siege_weapon.max_uses` 决定满弹量。

```json
{
  "entity_data": {
    "stonehearth:combat:weapon_data": {
      "base_ranged_damage": 400,
      "range": 110,
      "projectile_speed": 80,
      "pierce_targets": 10,
      "ammo_per_round": 1,
      "trajectory": {
        "mode": "direct", "lead": true, "falloff": 0.95,
        "stick_seconds": 12, "embed": 0.25
      }
    }
  }
}
```

- `mode` 可选 `tracking / direct / low / high`。默认追踪。`low` 可由弹速计算重力，`high` 要求正重力。`angle_deg` 取 5 到 85 度，`lead` 开启提前量。碰撞由模拟端按路径顺序结算。
- `pierce_targets` 取 1 至 32，填在武器上的值优先。超过 1 时默认追踪转为直射。`falloff` 为穿透后伤害保留率。`stick_seconds` 取 0 到 120 秒，`embed` 取 0 到 3 格。
- 箭雨塔在武器数据中填 `"volley": {"count":30,"spread":5,"angle_deg":60,"gravity":25}`。每轮 1 至 64 支，`ammo_per_round` 是整轮的消耗。多弹与多目标机关默认每轮消耗 1。
- `trajectory.tempo` 和 `body_rate` 控制动作速度。正的 `reload_seconds` 指定基础装填周期。`damage_per_body`、`armor_per_body`、`armor_bonus`、`armor_threshold` 控制体魄和目标护甲的伤害修正，`pierce_override` 取 0 到 1。见 [强弩配置](sh_marksman/data/crossbows.json)。
- `sh_core:modifiers.melee_contact` 用近战动作小写下划线名称指定接触帧。出手与接触共享同一动作速度。

## 查询、嵌入 UI 与放置

`QUERY` 可取 `definition_stamp`、`mod_debug`、`monsters`、`creatures`、`fish`、`plants`、`camp_props`、`landmarks`。用 `SELECT_NTH` 按从零开始的序号、`SELECT` 按键或实例编号选择对象。选择成功返回 1。`FIELD` 缺少属性时返回 `INVALID`。文字通过 `read_string(":字段名")` 读取。以下示例的 `N` 从 0 开始，`_x10` 为十倍整数，`_pct` 为百分数。

| 选择方式 | 常用字段 |
| --- | --- |
| `SELECT, "item_preview", uri, quality` | 品质 1 到 4。`quality_worth / appeal_x10 / capacity / decay_rate_pct / time_modifier_pct / affix_min / affix_max` |
| `item / item_preview / object` | `atk_x10 / def_x10 / range_x10 / min_level / roles / recipes`，`:role/N`、`:producer/N`。配方按本城解锁进度过滤 |
| 食物、饮料、药剂 | `servings / satiety_x10 / shelf_min_hours / shelf_max_hours / food_buff_pct / drink_servings / drink_x10 / tonic_heal_x10` |
| `SELECT, "object", "", id` | `holder / quality / expires_minutes / affix_count / affix_kind_N / affix_value_N`，`:affix_N` 和 `:affixes`。只有有实物身份的物品能按编号查询 |
| `furniture` | `object / ammo / gizmo_ammo / gizmo_damage_x10 / gizmo_range_x10 / pierce_targets / volley / ammo_per_round` |
| `citizen` | `gear_object` 的 `n` 指定装备槽。`effective_mind / effective_body / effective_spirit / move_speed_x10` 读取当前三围和移速。`attack_speed_pct / attack_cooldown_ms / attack_range_x10 / armor_pierce_pct / work_bonus_pct / affinity_combat_pct / affinities` |
| `monster / creature / fish / plant / camp_prop / landmark` | 目录可读 `:name / :uri / :model` 等。生物可取 `:key`。怪物的 `drops` 给出行数，`drop_item / drop_min / drop_max / drop_chance_ppm` 的 `n` 指定行 |
| `wildlife / pet / livestock / visitor` | 用 `QUERY, "actor_count", 类型, 0` 取数量。按可见性和所属城镇过滤，读取 `id / moving / x / y / z` 及该类型的成长、战斗、产出信息 |
| `SELECT, "action_result", "", 0` | 本模组、本城最近一次创建、编辑、规则或召唤的 `ok / id / count / tick` 与 `:message` |

[检查器](sh_inspector/src) 演示七个插入位置。用 [visibility](UI.md) 控制关联窗自动显示、手动开关或隐藏菜单入口。绑定 `target = ui`、`panel = inline`，`subject` 使用 `slot:citizen_header`、`slot:equipment`、`slot:morale`、`slot:workshop_output`、`slot:selection`、`slot:storage_hover` 或 `slot:developer`，多个位置以 `|` 分隔。保留一个非空的 `label`。运行时读 `$slot / $kind / $recipe`，`Call.subject` 传当前内容标识，`actor` 为当前对象，`args[1]` 为品质，`args[2]` 为实物编号，未提供的数字为 0。

- `UI_GRID` 的 `a` 是控件键，`b` 每行使用 `键\t图标或模型\t标题\t品质\t角色`，`n` 为 1 到 16 列，每次至多 128 行。品质 0 不画角标。角色留空或填 `drag / drop / both`。点击返回从 1 开始的序号，右键为负数，拖入返回 `UI_GRID_DROP + 序号`，用 `@控件键` 读取拖入的标识。仅同命名空间可以互拖。
- `UI_PAGE` 的 `a` 是控件键，`n` 是正页数，返回从 0 开始的页号。搜索改变时可用 `UI_RESET` 重置页号。
- `UI_PLACEMENT` 的 `a` 是当前包的动作短名，`b` 为 JSON，例如 `{"kind":"furniture","uri":"my_mod:table","yaw":90,"repeat":true,"data":{"quality":3}}`。`n` 原样传给动作。点击确定、旋转或取消时，由地图工具处理模型定位和合法性提示。动作从 `Call.subject` 读取 `kind / uri / cell / yaw / cancelled / data`。取消时 `cell` 为空。放置只提交意图，动作必须检查输入再提交模拟命令。


## 调试命令与权限

`UI_DEBUG` 表示本地房主已开启开发者模式，`QUERY, "mod_debug"` 可在动作里复核。以下操作必须从 `action` 提交，宿主在排队和执行时都检查权限。远程玩家和独立服务端不会获得调试权限。每次动作只提交一条这类命令。返回 1 表示已经受理，执行结果由 `action_result` 给出。

| 命令 | 参数 |
| --- | --- |
| `DEV_CREATE` | `a` 取 `item / furniture / monster / creature / fish / plant / landmark / camp_prop / citizen`，`b` 为创建参数 JSON，`n` 为 0 |
| `DEV_EDIT` | `a` 为字段，`b` 是数字文本或三围数组，`n` 是己方居民 ID |
| `DEV_RULE` | `a` 为规则，`b` 留空，`n` 是整数值 |
| `SPAWN_UNIT` | 使用有费用和上限的普通召唤权限，与前三项分开，详见单位一节 |

`DEV_CREATE` 的 `uri` 使用目录提供的标识或生物键，`cell` 是三个整数，`yaw` 允许 0、90、180、270 度。`citizen` 填职业别名，不用传落点。单次物品或家具 1 至 99 件，怪物、生物、鱼和植物 1 至 30 个，其余 1 个。怪物可在 `drops` 追加最多 32 行 `[物品标识,品质,数量]`，每行 1 至 99 件，总计连同生成数量不超过 1024 件。

```json
{
  "uri": "example:table", "cell": [50, 22, 80],
  "count": 1, "quality": 3, "yaw": 90
}
```

`stats` 可填 `hp / power / armor / speed_mult / attack_speed`。战宠可指定 `level`，怪物可指定 `menace / pierce / courage / reward / raiding`。`DEV_EDIT` 的 `attributes` 填 `[智力,体魄,精神]`。单项可填 `hp / max_hp / job_xp / job_level / happiness / morale_target / guts / food_energy / sleepiness / move_speed / weapon_atk / weapon_range / armor_def`。

`DEV_RULE` 可用 `damage_pct`（0 至 10000）、`pierce_pct`（0 至 100）、`free_craft / damage_numbers`（0 或 1）和 `finish_mining`（1）。免料只影响没有领料的生产批次，仍要符合工位、燃料和金币要求。关掉开发者模式会重置调试规则。

## 字幕与通知

`citizen_activity` 和 `hostile_activity` 在活动切换时发送。`subject` 是活动名，`input` 为 1 表示开始、0 表示结束，`actor / owner / pos` 指明对象、城镇和位置，`args[0]` 是关联对象。可按 `chat / listen / downed / rescued / pursue / flee` 等状态分派。示例见 [城里城外](sh_banter/src/lib.rs)。

`WORLD_TEXT` 的 `a` 为文字或 `i18n(...)`，最多 384 个 UTF-8 字节。`n` 为跟随对象，0 使用事件位置或 `b` 中的 `pos`。`b` 留空或传至多 1024 字节的 JSON。可在 `icon` 填写包内图标路径。持续 100 至 15000 毫秒，冷却按模组、对象、城镇和频道隔离，客户端根据视野、遮挡和优先级限量排版。

```json
{
  "ms": 2200, "color": [255, 235, 180], "priority": 2,
  "lift": 3.8, "channel": "warning", "cooldown_ms": 5000, "floating": false
}
```

`SHORT_BULLETIN` 的 `a` 为标题、`b` 为正文，`n` 是 1 到 3600 秒，0 表示 5 秒。当前城镇的横幅与通知条目到期一并清理。可以用 `sh_core:modifiers.title_notice_seconds` 设置称号提醒的时长。

## 地图、模型与钓鱼

`map_spans` 在主地图地表计算后、区块压缩和寻路数据构建前批量调用。`subject` 为空匹配全部群系，否则匹配群系标识。Rust 用 `call.map_spans()` 获取 `SpanMap`，`columns()` 返回 `bottom / surface / water` 三张只读表，索引为 `x + z * width`。相同种子、设置和坐标必须得出相同结果。坐标是当前图内的局部坐标，地图原点见 `origin_x / origin_z`。使用 `append` 提交 `MapSpan`。不要保留指针，也不要越界修改宿主内存。

- 地板格 `floor` 与顶板格 `ceiling` 均保留，净高至少 3 格。地板要高于底界。顶板在地表之下，或取地表上方一格形成入口。离地图边界至少两格，每列最多八层，不可交叠。必须能经相邻台阶走到外部。
- `water` 为水面高度，0 表示无水。水体必须封闭。`floor_material / roof_material` 为 0 时保留原材质，也可用材质编号 2 到 17 或 20 到 26。`reserved` 填 0。
- `habitat` 为 0 时不投放内容，1 至 4 对应 `dry / entrance / bank / underwater`。`sh_core:modifiers.map_ecology` 使用 `site / kind / uri / weight` 和可选的 `biome`，`kind` 支持 `plant / creature / fish`。水下鱼的 URI 使用鱼种第一阶段标识。示例见 [洞厅](sh_caves/src/lib.rs) 与 [投放表](sh_cave_wildlife/data/biome.json)。
- 模型的 `color_map` 和 `material_map` 将颜色映射到材质。`render_material` 文件名可包含 `transparent`、`transparent_with_depth_bloom`、`transparent_add_bloom`、`glowy`、`glowing`、`bright` 或 `shiny`。宿主统一处理透明部分、深度和模型原点。
- `sh_core:modifiers.decorations` 按家具 URI 指定 `anchor`、`half_extent` 和最多 32 个 `themes`。每个主题包含 `name / weight / layers`，可附 `bed` 高度表和两色渐变。每层填 `models / count / size / altitude / motion / speed / glow`，`motion` 可用 `fixed / sway / swim / patrol`。每个主题最多 128 个装饰实例。主题和运动由家具编号稳定派生，不占用野生动物数量。
- `activity_defs.fishing` 中的 `bank_radius` 取 1 到 8 时绑定本包可安装的岸边家具。`rod = true` 使用甩竿、等待、收线三段动作。见 [渔业配置](Activities.md)。`bank_radius = 0` 保留双模型渔具的放置方式。

## 离线数据工作台

在安装目录运行 `ModSDK\tools\sh_workbench.exe`，完成后自行打开 `ModSDK\数据工作台.html`。可通过 `--root` 指定游戏目录，`--output` 指定 HTML 文件。生成器只读取已启用的包、词典、别名、覆盖和静态混入，不执行模组 DLL。它不会保存玩家配置。若要更新目录，重新生成页面。

搜索名称、URI 或路径，筛选来源和类型。展开定义来源可查看合并顺序。改动后检查右侧差异和加载诊断，选择空闲命名空间，导出 ZIP。压缩包内含 `mods/<命名空间>/manifest.json`、差异文件和按需生成的中文词典。原文件不会改变。工作台检查可编辑字段的类型、范围及目录引用，跨系统规则以宿主加载时的完整校验为准。

## 存档与联机

使用存档格式 15 和联机协议 47。格式 14 或改版的旧存档不能直接载入本构建。请另建城镇并保留原存档和配套版本。备份时一起保留同名 `.regions` 目录。

每个新存档记录物品目录。后续添加兼容物品时优先按该档原顺序建立已有项，再追加新项。已有物品、装备槽位、词条池与单位身份不允许静默替换。旧项缺失或内容不兼容时按错误中的 URI 核对模组。不可通过编辑全局顺序文件或跳过摘要来消除冲突。联机时客户端按房主的目录协商顺序，继续比较完整目录和内容摘要。
