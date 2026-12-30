# API 14 开发指南

这一版保留 `sh_mod_bind_v1` 和调用帧布局。使用新入口的 DLL 请在清单的 `native` 中指定 `"min_api": 14`。可直接使用 [Rust 接口](sh_mod_api/src/lib.rs) 或 [C 头文件](include/sh_mod.h)，无需链接 IronVoxel。这些入口不依赖 ACE。

## 固定模拟步

绑定表中声明 `{"id":"my_mod:step","target":"fixed_step","method":"step"}`。单机、房主或独立服务端每推进一个模拟步，在步末调用一次。暂停时不调用。`tick` 是世界步数，`input` 是本步秒数。这是全局事件，`owner` 和 `actor` 为 0。需要按玩家归属查询时，使用该城镇的操作或居民事件。

只为正在移动的对象推进计时，路径失效或目标变化时再寻路。日切和昼夜阶段可分别订阅 `day_start` 和 `day_phase`，转职完成使用 `citizen_promoted`。

## 地形与路径查询

用 `send(op, a, b, n)` 调用。坐标为十进制整格 `x,y,z`，Y 向上，站立格指脚所在的空间。越界、未探索的输入坐标和无效参数返回 `INVALID`。

| op | a | b | n | 返回值 |
| --- | --- | --- | --- | --- |
| `CELL_INFO` | 坐标 | `surface_y` | 0 | 地表高度 |
| `CELL_INFO` | 坐标 | `walk` 或 `ride` | 0 | 能否步行或骑乘站立，1 表示可以 |
| `CELL_INFO` | 坐标 | `clear` | 正整数高度 | 从该格起向上指定高度内无阻挡时为 1 |
| `CELL_INFO` | 坐标 | `farm`、`stockpile` 或 `building` | 0 | 农田、堆场或建筑编号，空地为 0 |
| `ROUTE_FIND` | 起点 | 一个或多个目标，以分号分隔，最多 4096 字节 | 0 步行，1 骑乘 | 路径格数，不含起点。已到达为 0，未找到可用路径为 -1 |
| `ROUTE_POINT` | `x`、`y` 或 `z` | 空字符串 | 从 0 开始的序号 | 对应坐标分量 |

界面可用 `CELL_INFO`。寻路限模拟回调，结果只保留到下一次寻路或本次回调结束。步行沿用居民导航。骑乘按四向移动，单步高差最多两格，要求实体支撑、三格净空和跨步时的头部空间，避开梯子和脚手架。路径经过未探索地块或超出搜索预算时返回 -1。查询不会移动单位或接管居民任务。

选中居民或可见敌人后，用 `FIELD` 读取 `yaw_deg` 可取得朝向角度。敌人还支持 `boss`、`moving` 和 `scale_milli`。前两项返回 0 或 1，最后一项是模型缩放值乘 1000 取整。

## Rust 最小示例

沿用[枪手示例的编译方式](gunner/README.md#重新编译)，使用 `cdylib` 和 `sh_mod_api`。下面的 `src/lib.rs` 配合上面的绑定表，每 60 步向两个目标查询一次路线。请将示例坐标换成地图上已探索的站立格。

```rust
use sh_mod_api::*;

//只在找到下一步时读取并记录坐标。
unsafe extern "C" fn step(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if f.tick % 60 != 0 { return CONTINUE; }
    unsafe {
        let len = f.send(ROUTE_FIND, "12,9,15", "18,9,15;19,10,16", 1);
        if len > 0 {
            let [x, y, z] = ["x", "y", "z"].map(|axis| f.send(ROUTE_POINT, axis, "", 0));
            f.log(LOG_DEBUG, &format!("下一格 {x},{y},{z}"));
        }
    }
    CONTINUE
}

handlers! { "step" => step }
```

## 动画和连发

动画文件在 `frames` 同级填写 `"sample_fps": 60`。默认每秒 30 帧，采样率必须为有限正数。动画时长和远程武器的出手帧按同一采样率换算。

带有 `entity_data["sh_core:ranged_attack"]` 的主手武器，在 `entity_data["stonehearth:combat:weapon_data"]` 中填写 `"volley": 3`。每个 `active_frames` 出手帧同时生成三枚独立弹体，分别结算命中和伤害。默认 1，允许 1 至 32 的整数。要分时发射，请分开设置出手帧。
