# 战斗技能、状态与战术 · API 6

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

## 编写战斗定义

清单顶层添加 `"combat_defs": "file(data/combat.json)"`。数据包可独立定义效果和自动技能。需要自定义逻辑时再配置 `native`，并将 `min_api` 设为 6。技能和状态的 `id` 都使用本包完整标识，`label` 填显示名。引用状态可用本包局部名或其他包的完整标识。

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
- `pulse.interval` 是正数步长，`hp` 每层每次变化的生命点数。正数治疗，负数造成持续伤害。到期步恰好有脉冲时仍结算一次。治疗不会使倒地单位复活。

### 技能

| 字段 | 规则 |
| --- | --- |
| `job`、`min_level` | 完整职业别名及最低等级。扩展职业同样适用 |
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

- `combat_planner` 在存在敌人的世界每秒模拟时间按城镇执行一次，按可选职业 `subject` 过滤，`input` 为本城匹配人数。示例遍历可见敌人并调用 `COMBAT_FOCUS`。多包建议取较高优先级，同分保留先登记者。玩家点名优先。建议不能绕过防区、姿态、威胁和可达性判断。
- `skill_cast` 的 `subject` 为完整技能名，`actor` 为施法者，`input` 为主目标编号，`args` 依次是目标类型、是否自动、冷却步数、波及半径。
- `status_changed` 的 `subject` 为完整状态名，`actor` 为目标。`input` 是 `STATUS_GAINED`、`STATUS_REFRESHED`、`STATUS_CLEARED` 或 `STATUS_EXPIRED`。`args` 依次是目标类型、原施加者、层数、剩余步数。移除时记录移除前的层数。
- `combat_hit` 在扣血后通知。`subject` 为关联居民职业，`actor` 为受击者，`input` 为实际损失生命。`args` 依次是来源编号、伤害类型、目标类型和剩余生命。目标可能已经离场，应重新检查选择结果。通知在固定步统一派发，处理通知引发的新战斗事件留到后续模拟步。
- `attack_damage` 处理居民对敌人的伤害，`damage` 处理居民承伤。两者均为数值补丁，使用 `prefix` 或 `postfix`。`input` 为扣血前、已处理护甲和状态倍率的数值。`actor` 为关联居民。前者 `args` 为敌人编号、命中前生命、伤害类型、最大生命。后者为居民命中前生命、来源编号、伤害类型、最大生命。数值补丁不提供世界命令服务。
- 伤害类型为 `HIT_MELEE`、`HIT_PROJECTILE`、`HIT_SKILL`、`HIT_PERIODIC`、`HIT_OTHER`。覆盖居民与敌人之间的近战、投射物、新技能和自定义持续效果。野生动物、建筑、机关陷阱和部分原有特殊伤害沿用各自的结算路径。

技能按固定步直接生效，状态、来源、技能冷却和集火建议进入存档。自定义远程主手可以指定模型与开火帧，弹道仍按引擎的飞行与碰撞规则计算。
