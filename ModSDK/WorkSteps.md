# 分步任务 · API 6

下面的工作片段把锯切分成测量、组装和复核。普通学员需要 400 步，结业木匠在组装后跳过复核，只需 320 步。两者都只领取三份木材，完工时制作一把木椅。时间只计算实际操作，不含路程。

## 声明步骤

清单的 `native.min_api` 设为 6。下面是工作 Def 中 `work` 对象的节选。取料、设备和产出沿用 [工作定义](Gameplay.md)，可同时配置 [自动派工](Automation.md)。

```json
{
  "ticks": 400, "min_level": 1, "animation": "saw",
  "steps": [
    {"id": "measure", "ticks": 60, "animation": "fiddle"},
    {"id": "cut", "ticks": 260, "handler": "inspect"},
    {"id": "fit", "ticks": 80, "animation": "work"}
  ]
}
```

- `steps` 可省略。每步的 `id` 在本工作内唯一且非空，`finish` 为保留字。每步的 `ticks` 是正整数，省略时使用主工作必填的 `ticks`。`animation` 可以选 `work`、`saw`、`fiddle`，省略时沿用主工作动画。
- 不指定 `handler` 时按顺序执行。指定时填本包的步骤处理器局部 ID。示例在同一份原生 Def 数组中声明 `{"id":"my_pack:inspect","target":"work_step","method":"inspect"}`，并将 `method` 对应的函数登记到 DLL 入口表。

## 控制执行顺序

每次做完有处理器的步骤时调用一次 `work_step`。`subject` 为步骤 ID，`actor` 为居民编号，`input` 为本步骤使用的工时。`args` 依次为工位编号或 0、已交付件数、是否自动派工、从 0 起算的步骤序号。

| 操作 | `send(op, a, b, n)` 的后三个参数 | 结果 |
| --- | --- | --- |
| `WORK_GOTO` | 步骤 ID，空，0 | 转到指定步骤。允许循环，由作者设置退出条件 |
| `WORK_GOTO` | `"finish"`，空，0 | 直接进入主工作结算 |
| `WORK_MOVE` | x 的十进制字符串，z 的十进制字符串，整数 y | 前往指定世界格后开始下一步 |
| `WORK_MOVE` | `"station"`，空，0 | 回到预约工位，无工位时回到原作业点 |
| `WORK_ABORT` | 空，空，0 | 中断工作并放弃本次回调中的命令 |

未指定移动时沿用当前作业点。离开工位期间仍保留预约。移动需要下一步，在末步移动时还需用 `WORK_GOTO` 指定实际步骤。宿主检查地形、边界和连通性，途中仍可能因道路变化而中断。

示例的 `inspect` 检查居民能否继续升级。不符合时发送 `WORK_ABORT`，已结业时发送 `WORK_GOTO` 到 `finish`，其余居民按顺序复核。正常处理后返回 `CONTINUE`。

## 结算与进度

每次回调单独提交。返回 `ERROR`、中止或提交校验失败会中断工作，解除预约并退回本次工作未消耗的材料。先前步骤已成功提交的经验、金币和组件变化仍然保留。需要整项成功才发放的奖励请放进主工作回调。

只有最后的 `work` 回调可以使用 `WORK_PRODUCT`。成功结算一次后消耗材料、发放产物。该回调的 `subject` 是职业别名，`input` 是主工作声明的 `ticks`，`args[3]` 是最后执行的步骤序号。

人物面板选中居民后读 `:work_step`、`work_step_index` 和当前步骤的 `work_remaining`、`work_ticks`。选中工作定义后读 `steps` 获取步骤数，`FIELD step_ticks` 的 `n` 填步骤序号，`:step/0` 返回首步 ID。
