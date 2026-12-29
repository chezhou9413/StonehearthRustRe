use super::*;

//属性编辑只提交宿主允许的字段。未输入的项目保留模板数值。
pub(super) fn attributes(ui: &Ui<'_>, actor: i64) {
    if !ui.section("edit", "修改居民或装备") { return; }
    let fields = ["attributes","hp","max_hp","job_xp","job_level","happiness","morale_target","guts",
        "food_energy","sleepiness","move_speed","weapon_atk","weapon_range","armor_def"];
    let n = ui.send(UI_COMBO, "attr", "三围\n生命\n生命上限\n职业经验\n职业等级\n幸福度\n士气目标\n勇气\n饱食\n困意\n移速\n主手攻击\n主手射程\n护甲防御", 0);
    let Some(&field) = fields.get(n as usize) else { return };
    let hint = if n == 0 { "思维、体魄、精神，例如 [4,5,6]" } else { "输入数值" };
    ui.send(UI_INPUT, "attr_value", hint, 0);
    let value = ui.read("@attr_value");
    if !value.is_empty() && ui.button("write", &format!("应用至 #{actor}")) {
        ui.apply(json!({"edit":field,"value":value.trim()}), actor);
    }
    let i = ui.send(UI_BUTTONS, "status", "疾行\n解除疾行\n愉悦\n解除愉悦", 0);
    if (1..=4).contains(&i) {
        ui.apply(json!({"status":if i <= 2 {"swift"} else {"joy"},"clear": i % 2 == 0}), actor);
    }
}

pub(super) fn citizen(ui: &Ui<'_>) {
    attributes(ui, ui.actor());
    ui.result();
}

//修改本地会话规则，批量完成挖掘需单独确认。
pub(super) fn rules(ui: &Ui<'_>) {
    for (key,label) in [("damage_numbers","伤害飘字"),("free_craft","免材料制作")] {
        let current = ui.query(key);
        if ui.button(key, &format!("{label} · {}", if current == 0 {"开启"} else {"关闭"})) {
            ui.apply(json!({"rule":key}), 1 - current);
        }
    }
    for (key,label,limit) in [("damage_pct","伤害倍率",10000),("pierce_pct","额外穿甲",100)] {
        ui.label(&format!("{label}  {}%",ui.query(key)));
        ui.send(UI_INPUT, key, &format!("百分数 0–{limit}"), 0);
        if let Ok(v) = ui.read(&format!("@{key}")).parse::<i64>() && (0..=limit).contains(&v)
            && ui.button(&format!("{key}_set"), &format!("设为 {v}%")) {
            ui.apply(json!({"rule":key}), v);
        }
    }
    if ui.section("mining","完成所有已指定的采矿任务") && ui.button("confirm","确认立即开挖") {
        ui.apply(json!({"rule":"finish_mining"}), 1);
    }
}

//拖放只传标识。数量和品质在当前草稿中编辑，不直接改变地图。
pub(super) fn drops(ui: &Ui<'_>, list: &mut Vec<(String,u8,u16)>, quality: u8) {
    if quality != 0 {
        if ui.send(UI_GRID, "loot", "loot\t\t掉落池 · 拖入物品\t0\tdrop", 1) == UI_GRID_DROP + 1 && list.len() < 32 {
            let uri = ui.read("@loot");
            if !uri.is_empty() { list.push((uri, quality, 1)); }
        }
        ui.label("把物品拖入掉落池，再切换到怪物目录。");
    }
    let mut remove = None;
    for (i,(uri,q,n)) in list.iter_mut().enumerate() {
        ui.label(&format!("{uri}  品质 {q}  ×{n}"));
        match ui.send(UI_BUTTONS, &format!("drop_{i}"), "−1\n+1\n换品质\n移除", 0) {
            1 => *n = n.saturating_sub(1).max(1),
            2 => *n = (*n + 1).min(99),
            3 => *q = *q % 4 + 1,
            4 => remove = Some(i),
            _ => {}
        }
    }
    if let Some(index) = remove { list.remove(index); }
}

//将数量、属性和掉落草稿随放置请求传回本包动作，取消时不创建对象。
pub(super) fn create(ui: &Ui<'_>, kind: &str, uri: &str, quality: i64, quick: bool, drops: &[(String,u8,u16)]) {
    if kind == "job" {
        if quick || ui.button("hire", "加入一名该职业居民") {
            ui.apply(json!({"kind":"citizen","uri":uri,"data":{}}), 0);
        }
        return;
    }
    let kind = if kind == "item" && ui.field("installable") == 1
        && ui.send(UI_CHECKBOX, "built", "直接安装家具", 0) == 1 { "furniture" } else { kind };
    let mut data = json!({});
    if matches!(kind, "item" | "furniture") { data["quality"] = quality.into(); }
    if !matches!(kind, "camp_prop" | "landmark") {
        let limit = if matches!(kind, "item" | "furniture") { 99 } else { 30 };
        data["count"] = (ui.send(UI_SLIDER,"quantity","额外数量",limit - 1) + 1).clamp(1,limit).into();
        ui.label(&format!("每次放置 {} 件", data["count"]));
    }
    if kind == "monster" && !drops.is_empty() { data["drops"] = json!(drops); }
    if (kind == "monster" || kind == "creature" && ui.field("can_attack") == 1)
        && ui.section("override", "指定单位属性") {
        let mut stats = json!({});
        for (field,label) in [("hp","生命"),("power","攻击"),("armor","护甲"),("speed_mult","移速倍率"),("attack_speed","攻速倍率"),
            ("level","战宠等级"),("menace","威胁"),("pierce","护甲穿透 0–1"),("courage","勇气"),("reward","击杀经验")] {
            if field == "level" && kind != "creature" || kind == "creature" && matches!(field,"menace"|"pierce"|"courage"|"reward") { continue; }
            ui.send(UI_INPUT,field,label,0);
            let value = ui.read(&format!("@{field}"));
            if value.is_empty() { continue; }
            let Ok(v) = value.trim().parse::<serde_json::Number>() else { ui.label("请检查输入的数值"); return };
            stats[field] = Value::Number(v);
        }
        if kind == "monster" { stats["raiding"] = (ui.send(UI_CHECKBOX,"raid","进攻城镇",0) == 1).into(); }
        data["stats"] = stats;
    }
    let repeat = ui.send(UI_CHECKBOX, "repeat", "连续放置", 0) == 1;
    if quick || ui.button("place", "在地图放置") {
        let payload = json!({"kind":kind,"uri":uri,"repeat":repeat,"data":data}).to_string();
        if payload.len() > 3400 { ui.label("掉落表过长，请减少条目"); return; }
        ui.send(UI_PLACEMENT,"apply",&payload,0);
    }
}
