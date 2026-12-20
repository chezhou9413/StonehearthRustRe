# 实体组件

一个木匠可以有自己的练习次数，一把椅子也可以保留制作时的署名。组件定义负责字段和默认值，玩法 DLL 在工作、事件或玩家操作中读写这些字段。客户端面板可以读取本城数据。完整用法可参考 [枪手的命中记录](gunner/src/lib.rs)。

## 声明组件

在[模组清单](gunner/manifest.json)顶层加入 `"component_defs": "file(data/components.json)"`。纯数据模组可以单独声明组件。需要在命中时写入射击记录时，请参阅[战斗接口](Combat.md)。

[组件文件](gunner/data/components.json) 是一个数组。下面两项分别给每位木匠提供练习记录，给工作台预留可手动挂载的使用计数。

```json
[
  {
    "id": "my_pack:training", "entity": "citizen",
    "subject": "stonehearth:jobs:carpenter", "automatic": true,
    "defaults": { "numbers": { "lessons": 0, "certified": 0 }, "texts": { "title": "" } }
  },
  {
    "id": "my_pack:bench", "entity": "furniture",
    "defaults": { "numbers": { "courses": 0 } }
  }
]
```

- `id` 使用本包命名空间和局部名。局部名、字段名禁止包含 `:` 或 `/`，不能留空或带首尾空白。数字和文本不能共用一个字段名。
- `defaults` 至少声明一个字段。`numbers` 为有符号 64 位整数，最小值保留给 `INVALID`。`texts` 为 UTF-8 文本。
- 居民组件可填 `race`，使用内置种族名或 `reedfolk:races:reedfolk` 这样的完整标识。若同时指定职业，两项均须匹配。
- `subject` 可省略。居民按当前职业的完整别名匹配，家具和实物按物品短键或 URI 匹配，建筑不填。转职后暂时无法访问不再匹配的职业组件，转回原职业可继续使用已有数据。
- `automatic` 默认关闭，首次写入前需调用 `COMP_ATTACH`。开启后，匹配的实体直接拥有默认值。读取默认值不会单独生成存档记录。

## 选取实体

先调用 `SELECT` 或 `SELECT_NTH`。Rust 作者也可用 `f.select_entity(ENTITY_OBJECT, id)` 或 `f.select_nth("object", "", i)`。编号与类型配对使用，序号从 0 开始，只适合在当前回调内遍历。选择失败会清空上一次选择。

| `SELECT` 的 `a` | `QUERY` 的 `a` | 事件种类 | 常用字段 |
| --- | --- | --- | --- |
| `citizen` | `town_citizens` | `ENTITY_CITIZEN` | `id`、`owner`、`level`、`xp`、`:name`、`:job`、`:race` |
| `building` | `town_buildings` | `ENTITY_BUILDING` | `complete`、`voxels`、`placed`、`fixtures`、`installed`、`:name`、`:status` |
| `furniture` | `furniture` | `ENTITY_FURNITURE` | `building`、`object`、`reserved_by`、`quality`、`hp`、`max_hp`、`:uri`、`:name`、`:icon` |
| `object` | `objects` | `ENTITY_OBJECT` | `holder`、`quality`、`index`、`:location`、`:uri`、`:key`、`:name`、`:icon` |

每类实体都提供 `id`、`owner` 和 `x`、`y`、`z`。数值用 `FIELD` 查询，带冒号的键用 `read_string`。`station` 选中的工作台也能使用家具组件。家具字段 `building` 和 `object` 为关联建筑和实物的编号，未关联时为 0。`item` 选中的是目录定义，单件署名等数据请通过 `object` 读写。

### 单件物品

- `objects` 列出本城地面物品和带有独立编号的在途、在库、装备或已部署实物。只有能匹配实物组件定义的物品才需要在普通制作和落地时保留长期编号。没有单件编号的库存、抽象储备和堆叠中的每个单位无法单独选中。
- `:location` 为 `ground` 时，`holder` 是当前地面编号。`storage`、`installed`、`bench` 对应箱柜、家具或工作台编号，临时工位可能为 0。`hand`、`pack`、`gear` 和 `golem` 对应居民或魔像编号。追踪一件物品应保存 `id`，搬运会改变 `holder`。
- 交易托管、已交付的原料和安装预约等中间状态不保证可选中。实物仍在时保留组件。被消耗或销毁后的记录会定期清理。家具直接搬迁会转移家具组件。需要收回仓库再安装仍保留的属性应写入 `object`。
- 普通工坊和模组工作都通过 `craft_completed` 传入制作人 `actor` 和职业 `subject`。`args[2]` 为 1 时有实物，`args[1]` 是物品目录序号，`args[0]` 是可选取的实物编号，0 表示没有可用编号。延后处理时需重新检查选择结果。

## 配方品质

工坊目录中的配方分类可在 `recipes` 旁声明 `"sh_core:quality_scale": {"component":"foundry:training","field":"metal","maximum":10000,"bonus_percent":100}`。组件须为适用于本职业的自动居民组件，字段为数字，`maximum` 为正整数。宿主将完工者的字段值限定在零到上限之间，按比例给非普通品质的基础权重加成。此例在满值时使基础权重翻倍。配方选用这个倍率后不再叠加超出配方等级的倍率，仍使用职业等级对应的概率表和灵感加成。工坊预览与结算读取同一份数值。未声明时保持本体规则。

配合 `craft_batch_completed` 和居民的 `diligence` 字段可以在每批生产后更新熟练度，增量从下一批开始生效。

## 读写字段

下表各列对应 `f.send(op, a, b, n)`。空白字符串参数传 `""`，未使用的数字填 0。C/C++ 常量带 `SH_` 前缀，见 [头文件](include/sh_mod.h)。

| 操作 | `a` | `b` | `n` | 返回或效果 |
| --- | --- | --- | --- | --- |
| `COMP_HAS` | 组件 | | | 已挂载返回 1，未知、不匹配或未挂载返回 0 |
| `COMP_GET` | 组件 | 数字字段 | | 返回字段值，失败返回 `INVALID` |
| `COMP_ATTACH` | 组件 | | | 挂载，已存在时保留当前值 |
| `COMP_REMOVE` | 组件 | | | 移除手动组件，自动组件重置为默认值 |
| `COMP_SET` | 组件 | 数字字段 | 值 | 设置数值 |
| `COMP_ADD` | 组件 | 数字字段 | 增量 | 有符号加法，溢出时失败 |
| `COMP_TEXT` | `组件/字段` | 文本 | | 设置文本 |

局部名默认属于执行包。其他包可以用 `my_pack:training` 这样的完整名称读取数据。写入只允许本包自己的组件。读取文本使用 `f.read_string(":component/my_pack:training/title")`，空文本和找不到字段都会给出零长度，需先用 `COMP_HAS` 检查可选依赖。

```rust
//在权威端的完工回调中操作已经选中的工作台。
unsafe {
    if !f.select_entity(ENTITY_FURNITURE, f.args[0] as u32) { return ERROR; }
    if f.send(COMP_ATTACH, "bench", "", 0) != 1 { return ERROR; }
    if f.send(COMP_ADD, "bench", "courses", 1) != 1 { return ERROR; }
    let Some(total) = f.component("bench", "courses") else { return ERROR };
    f.send(LOG, &format!("工作台已完成 {total} 次练习"), "", 0);
}
```

同一次回调可读取刚写入的值。写命令成功返回 1，未声明的字段、错误类型、越权和溢出都会使本次待提交的组件与玩法命令一起被拒绝。回调必须返回 `CONTINUE` 才能提交。后续处理器按已确定的顺序看到前一处理器的结果。

## 监听与界面

在 DLL 绑定表 中声明处理器。`component_changed` 的 `subject` 可按完整组件名筛选。`object` 窗口可按物品 URI 筛选。

```json
[
  {
    "id": "my_pack:certificate", "target": "component_changed", "method": "certificate",
    "subject": "my_pack:training", "params": [3, 0, 0, 0]
  },
  {
    "id": "my_pack:chair", "target": "ui", "panel": "object", "method": "chair",
    "subject": "stonehearth:furniture:simple_wooden_chair", "label": "木匠署名"
  }
]
```

- 事件传入所属城镇 `owner`、实体编号 `actor`、实体种类 `args[0]` 和完整组件名 `subject`。`input` 为 `COMP_ATTACHED`、`COMP_UPDATED` 或 `COMP_REMOVED`。更新自动组件或重置其覆盖值都属于 `COMP_UPDATED`。
- 一次提交对同一实体的同一组件最多发出一次变化通知，最终值相同时不发。通知在模拟固定步派发，处理通知时产生的新通知留到下一步。事件读到的是当前值。发放称号前可检查 `certified`，避免重复发奖。默认值自动生效和实体销毁清理不发挂载或移除通知。
- [UI](UI.md) 可读组件。玩家操作应通过 `UI_ACTION` 交给权威端，重新检查目标和条件。`building`、`furniture`、`object` 三类窗口的 `actor` 分别是建筑、家具和实物编号。
- 组件值随世界保存，联机按变化的实体同步。存档校验已有组件的绑定和字段类型，允许增加字段或调整默认值。客户端与服务端仍需使用相同定义和加载顺序。
