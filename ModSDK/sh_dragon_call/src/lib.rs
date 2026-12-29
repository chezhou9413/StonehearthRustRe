use serde_json::{Value, json};
use sh_mod_api::*;

const DRAGONS: [(&str, &str); 4] = [
    ("stonehearth_ace:pets:dragon_young_copper", "铜龙 · 易伤"),
    ("stonehearth_ace:pets:dragon_young_fire", "火龙 · 灼烧"),
    ("stonehearth_ace:pets:dragon_young_ice", "冰龙 · 减速"),
    ("stonehearth_ace:pets:dragon_young_nature", "自然龙 · 中毒"),
];

//保留其他包已经登记的单位，补充四个幼龙的召唤费用。已有召唤规则时明确报冲突。
unsafe extern "C" fn bind_cost(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    let Some(source) = (unsafe { f.subject.read() }) else { return ERROR };
    let Ok(mut doc) = serde_json::from_str::<Value>(source) else { return ERROR };
    let Some(units) = doc["mod_units"].as_array_mut() else { return ERROR };
    for (uri, _) in DRAGONS {
        let Some(unit) = units.iter_mut().find(|u| u["entity"] == uri) else {
            unsafe { f.log(LOG_ERROR, &format!("缺少战宠，{uri}")) };
            return ERROR;
        };
        if !unit["summon"].is_null() {
            unsafe { f.log(LOG_ERROR, &format!("战宠的召唤动作已被占用，{uri}")) };
            return ERROR;
        }
        unit["summon"] = json!({"action":"sh_dragon_call:summon","item":"stonehearth:refined:gold_flakes",
            "count":3, "radius":8, "limit":1});
    }
    let patch = json!({"mixintypes":{"mod_units":"override"},"mod_units":units});
    if unsafe { f.send(PATCH_DEF, &patch.to_string(), "", 0) } == 1 { CONTINUE } else { ERROR }
}

//本机只显示预览和上一次操作的结果。右键取消不会提交召唤。
unsafe extern "C" fn dragon(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    unsafe {
        f.send(UI_LABEL, "", "消耗 3 份金片。选择居民 8 格内的可见空地，每种幼龙限 1 只。", 0);
        for (uri, label) in DRAGONS {
            if f.send(UI_BUTTON, uri, label, 0) == 1 {
                let preview = json!({"kind":"creature","uri":uri});
                f.send(UI_PLACEMENT, "summon", &preview.to_string(), f.actor.into());
            }
        }
        if f.send(SELECT, "action_result", "", 0) == 1 && let Some(message) = f.read_string(":message") {
            f.send(UI_LABEL, "", &message, 0);
        }
    }
    CONTINUE
}

//只传递请求，房主校验权限、库存、距离、视线和每城上限。
unsafe extern "C" fn summon(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    let Some(input) = (unsafe { f.subject.read() }) else { return ERROR };
    let Ok(pick) = serde_json::from_str::<Value>(input) else { return ERROR };
    if pick["cancelled"] == true { return CONTINUE; }
    let Some((uri, _)) = DRAGONS.into_iter().find(|(uri, _)| pick["uri"] == *uri) else { return ERROR };
    let Ok([x,y,z]) = serde_json::from_value::<[i32;3]>(pick["cell"].clone()) else { return ERROR };
    let accepted = unsafe { f.send(SPAWN_UNIT, uri, &format!("{x},{y},{z}"), f.input as i64) };
    if accepted == 1 { CONTINUE } else { ERROR }
}

handlers! { "bind_cost" => bind_cost, "dragon" => dragon, "summon" => summon }
