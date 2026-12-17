use sh_mod_api::{Call, CONTINUE, STRENGTH, handlers};

handlers!("strength_mining" => strength_mining, "career_threshold" => career_threshold);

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
