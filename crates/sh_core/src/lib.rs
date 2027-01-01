use sh_mod_api::{Call, CONTINUE, ERROR, PATCH_DEF, STRENGTH, handlers};

handlers!("strength_mining" => strength_mining, "career_threshold" => career_threshold,
    "cleric_tome" => cleric_tome);

//只给启用 ACE 的初始法典补上同系列的远射动作，保留原本的治疗量和其他包指定的弹道。
unsafe extern "C" fn cleric_tome(frame: *mut Call<'_>) -> i32 {
    let f = unsafe { &*frame };
    let Some(source) = (unsafe { f.subject.read() }) else { return ERROR };
    if source.contains("\"projectile_speed\"") { return CONTINUE; }
    let Some(aliases) = (unsafe { f.read_string(":aliases") }) else { return ERROR };
    if !aliases.contains("\"stonehearth_ace:mixins:weapons:cleric_tome\"") { return CONTINUE; }
    let Some(patch) = (unsafe { f.read_string("/sh_core/data/defs/cleric_tome.json") }) else { return ERROR };
    if unsafe { f.send(PATCH_DEF, &patch, "", 0) } == 1 { CONTINUE } else { ERROR }
}

//按力量旗帜的抽签结果放大当次矿物产出，不重新抽取矿物种类。
unsafe extern "C" fn strength_mining(frame: *mut Call<'_>) -> i32 {
    let f = unsafe { &mut *frame };
    if f.flags & STRENGTH != 0 && f.args[0] < f.args[1] { f.result *= f.params[0]; }
    CONTINUE
}

//累计职业等级按核心包的起始经验与每级增量计算，在通用基准上追加增量。
unsafe extern "C" fn career_threshold(frame: *mut Call<'_>) -> i32 {
    let f = unsafe { &mut *frame };
    f.result += f.args[0] * f.args[1].max(0.0);
    CONTINUE
}
