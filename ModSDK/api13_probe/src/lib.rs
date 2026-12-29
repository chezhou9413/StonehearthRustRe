use sh_mod_api::*;
use std::sync::atomic::{AtomicU64, Ordering};

const POINTS: [&str; 11] = ["max_hp", "move_speed", "attack_speed", "attack_range", "armor_pierce", "food_shelf_life", "food_satiety", "food_buff_duration", "gizmo_ammo", "gizmo_damage", "gizmo_range"];
static COUNTS: [AtomicU64; POINTS.len()] = [const { AtomicU64::new(0) }; POINTS.len()];

//只计数，不改动任何居民或物品属性。
unsafe extern "C" fn probe(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    let Some(count) = COUNTS.get(f.params[0] as usize) else { return ERROR };
    if count.fetch_add(1, Ordering::Relaxed) == 0 {
        let line = format!("API 13 首次调用 {}，输入 {}，结果 {}", POINTS[f.params[0] as usize], f.input, f.result);
        unsafe { f.log(LOG_INFO, &line) };
    }
    CONTINUE
}

//在当前城镇发送五秒短公告。
unsafe extern "C" fn world(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if unsafe { f.send(SHORT_BULLETIN, "接口 13 探针", "短公告将在 5 秒后关闭", 5) } == 1 { CONTINUE } else { ERROR }
}

//品质表在装载期生成，因此统计从插件加载起累计。
unsafe extern "C" fn report(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    for (point, count) in POINTS.iter().zip(&COUNTS) {
        let row = format!("{point}   {}", count.load(Ordering::Relaxed));
        unsafe { f.send(UI_LABEL, "", &row, 0) };
    }
    CONTINUE
}

handlers! { "probe" => probe, "world" => world, "report" => report }
