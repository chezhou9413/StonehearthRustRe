use sh_mod_api::*;

const CHAT: &str = r#"{"ms":2600,"cooldown_ms":7200,"channel":"talk","priority":1}"#;
const DANGER: &str = r#"{"ms":2100,"color":[255,182,123],"cooldown_ms":5600,"channel":"alert","priority":4}"#;
const THANKS: &str = r#"{"ms":2400,"color":[167,244,190],"cooldown_ms":3500,"channel":"help","priority":3}"#;

//按事件时刻和参与者从短句表选一句，不请求模拟随机数。
fn say(f: &Call<'_>, lines: &[&str], style: &str) {
    let seed = f.tick ^ u64::from(f.actor.wrapping_mul(2654435761)) ^ f.args[0] as u64;
    let line = lines[seed as usize % lines.len()];
    unsafe { f.send(WORLD_TEXT, line, style, f.actor.into()); }
}

//只响应进入状态，常见劳动只在少数居民头顶显示。
unsafe extern "C" fn resident(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if f.input == 0. { return CONTINUE; }
    let Some(action) = (unsafe { f.subject.read() }) else { return ERROR };
    match action {
        "chat" => say(f, &["今晚吃什么？","来，坐一会儿。","河边有新鲜事！","你也喜欢这儿？"], CHAT),
        "listen" => say(f, &["然后呢？","嗯，我听着。","那就这么办！"], CHAT),
        "downed" => say(f, &["帮帮我！","这边，有人吗？"], DANGER),
        "rescue" => say(f, &["撑住，我来了！","小心，慢点儿。"], THANKS),
        "rescued" => say(f, &["还好你来了。","谢谢，我好多了。"], THANKS),
        "flee" => say(f, &["快跑！","回城去！"], DANGER),
        "pet_chat" => say(f, &["乖，过来。","想吃点什么？"], CHAT),
        _ if (f.tick + u64::from(f.actor)) % 23 != 0 => {}
        "eat" => say(f, &["开饭啦。","好香！"], CHAT),
        "mine" => say(f, &["这边有矿脉。","再挖一层。"], CHAT),
        "farm" => say(f, &["快发芽吧。","地里长势不错。"], CHAT),
        "craft" => say(f, &["还差一道工序。","让我仔细瞧瞧。"], CHAT),
        "build" => say(f, &["扶好梯子。","这边再加一根梁。"], CHAT),
        "heal" => say(f, &["别动，包扎一下。"], THANKS),
        "celebrate" => say(f, &["干得好！","一起跳支舞吧。"], CHAT),
        _ => {}
    }
    CONTINUE
}

//敌方台词由宿主检查视野，只有进入威胁和逃跑状态时才触发。
unsafe extern "C" fn enemy(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if f.input == 0. || (f.tick ^ u64::from(f.actor)) % 4 != 0 { return CONTINUE; }
    match unsafe { f.subject.read() } {
        Some("pursue") => say(f, &["发现目标！","追上去！"], DANGER),
        Some("flee") => say(f, &["撤！","快离开这里！"], DANGER),
        _ => {}
    }
    CONTINUE
}

//五秒后横幅和通知栏同时清理，公告只发给该居民的城镇。
unsafe extern "C" fn progress(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if unsafe { f.send(SELECT, "citizen", "", f.actor.into()) } == 1
        && let Some(name) = unsafe { f.read_string(":name") } {
        let text = format!("{name} 的职业升到 {} 级", f.level);
        unsafe { f.send(SHORT_BULLETIN, "职业晋升", &text, 5); }
    }
    CONTINUE
}

handlers! { "resident" => resident, "enemy" => enemy, "progress" => progress }
