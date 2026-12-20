# 战斗技能、状态与战术

[铜翼哨队 · 枪手](gunner/README.md) 展示远程主手、战斗专长、战绩组件和人物面板。[战斗定义](gunner/data/combat.json) 提供屏息凝神，[DLL](gunner/src/lib.rs) 读取当前武器、记录命中和击杀，并为六级枪手调整伤害。

## 远程武器

[双响连铳](gunner/entities/echo/weapon.json) 通过 `entity_data` 中的 `sh_core:ranged_attack` 绑定一段骨骼动作。职业初始主手使用登记到物品目录的清单别名。升级武器通过 `roles`、`required_job_level` 和 `ilevel` 控制领取条件。

| 字段 | 说明 |
| --- | --- |
| `animation` | 骨骼动作文件，每秒 30 帧。第一帧用作戒备姿势，最后一帧结束射击动作 |
| `active_frames` | 按升序列出所有出手帧，必须大于 0 且不超过动作长度。每个时点分别发射弹丸 |
| `projectile` | 飞行实体，指定自身模型、比例与持续效果 |
| `effect` | 声效按动作时间排程，粒子以每次实际发射位置为原点 |
| `impact` | 弹丸撞到目标或地形时触发。目标离场或弹丸失效时不播放 |
| `pierce` | 0 到 1 之间的护甲忽略比例，作用于职业穿甲后剩余的护甲 |

基础射程、伤害、弹速、发射偏移和目标高度放在 `stonehearth:combat:weapon_data` 中。游戏沿用视线、射击位置、地形碰撞和目标防御判定。

## 炮台与陷阱

可放置实体通过 `components.stonehearth:siege_weapon` 声明机关，在 `entity_data.stonehearth:item_placement_limit.tag` 中填写 `turret` 或 `trap`。机关从 `components.stonehearth:equipment.items` 的第一件武器读取射程、伤害和动作。骨架和默认效果仍由放置实体的 `render_info.animation_table`、`effect_list.default` 指定。陷阱骨架还需提供 `effects/used.json`。

炮台读取武器的 `stonehearth:combat:weapon_data.projectile_uri`。它可指向模组提供的飞行实体，该实体使用 `model_variants.default.models`、`render_info.scale`、`mob.model_origin` 和 `effect_list.default` 指定模型、比例、原点和飞行特效。开火动作的 `attach_item_effect` 轨道指定出膛挂点。弹丸接触目标或地形时，优先播放首个 `stonehearth:combat:ranged_attacks` 动作的 `hit_effect`，其次使用武器数据中的同名字段。

下面的片段可用于已有陷阱。一次性机关按成功命中消耗次数，无法维修或补给。耗尽后会释放占地，若注销前尚有名额且原地仍可放置，城镇会预约同型号的实物补建。

```json
{
  "components": {
    "stonehearth:siege_weapon": { "disposable": true, "max_uses": 1 }
  },
  "entity_data": {
    "stonehearth:item_placement_limit": { "tag": "trap", "default": 4 }
  }
}
```

一次性机关的 `default` 是必填的非负整数。各城分别统计一次性炮台与一次性陷阱，同类物品共用计数，以当前申请部署的物品上限为准。待安装实物和已开工图纸也占名额，搬迁只占一份。普通机关的名额仍由职业专长提供。

### 空底座和装填

通过[工位工作](Gameplay.md#工位寻路与原料)的 `load_gizmo` 指定装填后的炮台。空底座和炮台都须允许地面放置，占地、碰撞和区域原点相同，均不能兼作储物柜。底座没有攻击动作，成品须是非一次性炮台。同一底座可有多种弹药，每个成品只能对应一种底座。

```json
{
  "id": "example:load_bolts", "target": "work", "method": "load_bolts",
  "subject": "stonehearth:jobs:engineer", "label": "装填弩矢",
  "work": {
    "station": "example:empty_turret", "load_gizmo": "example:armed_turret",
    "inputs": [{"item": "example:bolt_box", "count": 1}],
    "ticks": 60, "animation": "fiddle", "auto": {"stage": "profession", "priority": 1}
  }
}
```

底座也占用普通炮台名额。首次通过 `START_WORK` 指定底座编号。完成工作后原地装填，保留实体编号、朝向、品质和耐久比例。弹药耗尽时还原空底座。省略编号时只选上一次装填型号相符的底座，声明了 `auto` 的工作可据此自动补充。维修只修复耐久，装填始终需要实物。

### 命中状态

`components.stonehearth:siege_weapon.hit_statuses` 接受下方战斗状态的完整标识。每项 `chance` 取 0 到 1。`avoid_refresh` 为真时，机关会跳过已有该状态的敌人。`status_area` 让命中状态传播给半径内、视线可达的敌人，可用正整数 `target_limit` 限制副目标数。按距离、实体编号选择副目标，每个目标独立判定概率。范围状态不复制直接伤害，也不重复扣弹。

```json
{
  "hit_statuses": [{"status": "example:exposed", "chance": 0.8, "avoid_refresh": true}],
  "status_area": {"radius": 6, "target_limit": 3}
}
```

陷阱和炮台还支持动作或武器 `entity_data.stonehearth:buffs` 中的 `inflictable_debuffs.slow`。填写 `uri` 和 `chance`，状态实体提供 `icon`、`duration`、`modifiers.speed.multiply`。速度上限 `max: 0` 表示定身。时长如 `30m+20m` 代表基础 30 分钟，最多额外 20 分钟。`modifiers.multiplicative_dmg_received_modifier.add` 可填非负增伤比例。机关的 `target_exclusion_buffs` 中将同一状态 URI 设为 `true` 就会跳过已受该型号束缚的敌人。

## 编写战斗定义

清单顶层添加 `"combat_defs": "file(data/combat.json)"`。数据包可独立定义效果和自动技能。需要自定义逻辑时，在清单中配置[原生入口](README.md#原生入口)。技能和状态的 `id` 都使用本包完整标识，`label` 填显示名。引用状态可用本包局部名或其他包的完整标识。

```json
{
  "statuses": [
    {
      "id": "example:exposed", "label": "破甲", "ticks": 120, "max_stacks": 3,
      "taken_pct": 8, "dealt_pct": -5, "pulse": {"interval": 40, "hp": -1}
    }
  ],
  "skills": [
    {
      "id": "example:cut", "label": "破甲斩", "job": "stonehearth:jobs:footman",
      "target": "enemy", "range": 3, "cooldown_ticks": 100, "recovery_ticks": 20,
      "attack_scale": 1.1, "pierce": 0.2, "apply": ["exposed"], "visual": "cleave",
      "ai": {"priority": 20, "aim": "current"}
    }
  ]
}
```

### 状态

- `ticks` 为有效模拟步数，`max_stacks` 默认 1。重复施加会增加层数并刷新期限，记录最后的施加者。到达上限也能刷新，下一次脉冲的时间保持不变。
- 每一层的 `dealt_pct` 调整输出，`taken_pct` 调整承伤。同方向百分比相加，两个方向的倍率相乘，最低为零。`silence: true` 阻止使用这里定义的技能，普通攻击仍可执行。
- `pulse.interval` 是正数步长，`hp` 和 `hp_pct` 表示每层变化的生命点数与最大生命百分数。正数治疗，负数造成持续伤害。居民还可使用 `sleepiness` 和 `sleepiness_pct` 调整困意。每次按当前上限换算后加上固定点数。至少一个变化量必须非零。
- `pulse.immediate` 为真时首次获得就触发一次。刷新已有状态保留原脉冲时刻。到期步恰好有脉冲时仍结算一次。治疗不会使倒地单位复活。
- 状态的 `resident` 可选填[居民属性修正](Needs.md#居民属性)，按层数累加，移除或到期后自动结束。

### 技能

| 字段 | 规则 |
| --- | --- |
| `job`、`min_level` | 完整职业别名及最低等级。扩展职业同样适用 |
| `races` | 可选的施放者种族列表，空列表允许全部种族。示例见 [鸣铃横扫](examples/reedfolk/data/combat.json) |
| `target` | `enemy` 命中可见的敌人，`ally` 选择本城居民，`caster` 仅施法者本人 |
| `range`、`radius` | 前者是主目标最大距离，后者是选填的波及半径。主目标检查视线，范围效果检查从中心到副目标的遮挡和阵营。停战者和不可直接攻击的剧情主体除外 |
| `cooldown_ticks`、`recovery_ticks` | 前者限制本人再次使用此技能，后者限制下一次攻击或施法。两项均为正整数 |
| `damage`、`attack_scale`、`pierce` | 攻击威力为固定伤害加上本人攻击力乘倍率，护甲按剩余比例计算。`pierce` 取 0 至 1。伤害技能选择敌人 |
| `heal`、`apply`、`remove` | 友方可恢复生命。先处理生命，再移除指定状态，最后施加状态。单纯改变状态也可作为技能 |
| `visual` | 可选 `aim`（持械戒备）、`cast`、`impact`、`cleave`、`fire`、`slow`、`heal`，沿用游戏表现。视觉类型不会额外附加对应数值效果 |
| `ai` | 省略时只通过命令施放。自动施放在居民进入交战并恢复行动后尝试，没有合适技能时沿用原战斗逻辑 |

自动技能按 `priority` 从高到低尝试，同分按定义加载顺序。`priority_from` 可填 `{"component":"record","field":"assault"}`，此时使用居民组件数值作为实际优先级，非正数停用。`aim` 支持当前敌人 `current`、最近目标 `nearest` 和生命比例最低的目标 `weakest`。友方技能在本城居民中选人。`caster_hp_at_most`、`target_hp_at_most` 使用 0 至 100 的生命百分比。`avoid_refresh` 可跳过已经拥有全部待施加状态的目标。

## DLL 与界面

以下为 `send(op, a, b, n)` 的参数。C 常量有 `SH_` 前缀。选取居民使用 `select_citizen`，选取可见敌人使用 `select_entity(ENTITY_HOSTILE, id)`。查询可在 UI 中执行，写入由单机、房主或独立服务端处理。多人界面使用 `UI_ACTION` 提交操作，服务端再次确认归属与资格。

| 操作 | 选中对象 | `a` | `b` | `n` |
| --- | --- | --- | --- | --- |
| `SKILL_STATUS`、`CAST_SKILL` | 施法居民 | 技能名 | 空 | 目标编号，0 表示当前敌人或自己 |
| `SKILL_WAIT` | 施法居民 | 技能名 | 空 | 0，返回冷却剩余步数 |
| `STATUS_STACKS`、`STATUS_WAIT` | 居民或敌人 | 状态名 | 空 | 0，返回层数或剩余步数，未生效返回 0 |
| `STATUS_APPLY`、`STATUS_REMOVE` | 居民或敌人 | 本包状态名 | 空 | 本城施加者编号，0 表示未指定 |
| `COMBAT_FOCUS` | 本城居民 | 优先级整数字符串 | 有效步数字符串 | 可见敌人编号。传 0 时撤销本包建议，两个字符串留空 |

`SKILL_STATUS` 返回 `SKILL_READY`、`SKILL_UNAVAILABLE`、`SKILL_ROLE`、`SKILL_COOLDOWN`、`SKILL_TARGET`、`SKILL_RANGE`、`SKILL_BLOCKED`、`SKILL_SILENCED` 或 `SKILL_RECOVERY`。发起指令前先预览。单次回调同一人只能提交一次施法或工作指令。写入返回 1 表示排队成功。其他指令先击杀目标或改变施放条件时，提交阶段会跳过失效的施法并记录原因。

| 目录 | 读取方式 |
| --- | --- |
| 可见敌人 | `QUERY hostiles` 和 `SELECT_NTH hostile`。字段有 `id hp max_hp armor x y z`、`:name` |
| 技能 | `QUERY skills` 和 `SELECT_NTH skill`，或 `SELECT skill` 按标识选择。可读 `:id :name :job :target` 和 `min_level range radius damage heal cooldown_ticks recovery_ticks automatic` |
| 状态 | `QUERY statuses` 和 `SELECT_NTH status`，或 `SELECT status` 按标识选择。可读 `:id :name` 和 `ticks max_stacks dealt_pct taken_pct silence` |
| 居民 | `FIELD enemy` 返回当前交战敌人，`FIELD focus` 返回当前优先集火建议，无目标返回 0 |

## 事件和数值补丁

- `combat_planner` 在存在敌人的世界每秒模拟时间按城镇执行一次，按可选职业 `subject` 过滤，`input` 为本城匹配人数。处理器可以遍历可见敌人并调用 `COMBAT_FOCUS`。多包建议取较高优先级，同分保留先登记者。玩家点名优先。建议不能绕过防区、姿态、威胁和可达性判断。
- `skill_cast` 的 `subject` 为完整技能名，`actor` 为施法者，`input` 为主目标编号，`args` 依次是目标类型、是否自动、冷却步数、波及半径。
- `status_changed` 的 `subject` 为完整状态名，`actor` 为目标。`input` 是 `STATUS_GAINED`、`STATUS_REFRESHED`、`STATUS_CLEARED` 或 `STATUS_EXPIRED`。`args` 依次是目标类型、原施加者、层数、剩余步数。移除时记录移除前的层数。
- `combat_hit` 在扣血后通知。`subject` 为关联居民职业，`actor` 为受击者，`input` 为实际损失生命。`args` 依次是来源编号、伤害类型、目标类型和剩余生命。目标可能已经离场，应重新检查选择结果。通知在固定步统一派发，处理通知引发的新战斗事件留到后续模拟步。
- `attack_damage` 处理居民对敌人的伤害，`damage` 处理居民承伤。两者均为数值补丁，使用 `prefix` 或 `postfix`。`input` 为扣血前、已处理护甲和状态倍率的数值。`actor` 为关联居民。前者 `args` 为敌人编号、命中前生命、伤害类型、最大生命。后者为居民命中前生命、来源编号、伤害类型、最大生命。数值补丁不提供世界命令服务。
- 伤害类型为 `HIT_MELEE`、`HIT_PROJECTILE`、`HIT_SKILL`、`HIT_PERIODIC`、`HIT_OTHER`。覆盖居民与敌人之间的近战、投射物、新技能和自定义持续效果。野生动物、建筑、机关陷阱和部分原有特殊伤害沿用各自的结算路径。

技能按固定步直接生效，状态、来源、技能冷却和集火建议进入存档。自定义远程主手可以指定模型与开火帧，弹道仍按引擎的飞行与碰撞规则计算。
