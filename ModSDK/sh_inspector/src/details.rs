use super::{Ui, FIELD, INVALID, SELECT, UI_COLOR, UI_HEADING};

//字段不适用于当前对象时省略整行。
fn line(ui: &Ui<'_>, fields: &[(&str, &str)]) -> bool {
    let values: Vec<_> = fields.iter().filter_map(|&(key, title)| {
        let value = ui.field(key);
        if value == INVALID { return None; }
        let number = if key.ends_with("_x10") { format!("{:.1}", value as f64 * 0.1) }
            else if key.ends_with("_pct") { format!("{value}%") } else { value.to_string() };
        Some(format!("{title} {number}"))
    }).collect();
    if values.is_empty() { return false; }
    ui.label(&values.join("   ·   "));
    true
}

//选中居民时展示实际生效的战斗值和附近家具偏好。
pub(super) fn character(ui: &Ui<'_>) {
    if ui.send(SELECT, "citizen", "", ui.actor()) != 1 { return; }
    if ui.read("$slot") == "slot:morale" {
        line(ui, &[("happiness","士气"),("affinities","家具偏好"),("work_bonus_pct","工效加成"),("affinity_combat_pct","战斗倍率")]);
    } else {
        line(ui, &[("attack_power","攻击"),("defense","防御"),("attack_speed_pct","攻速"),("attack_range_x10","射程"),("armor_pierce_pct","穿甲")]);
        if ui.send(super::UI_BUTTONS, "inspect", "居民详细数据", 0) == 1 { ui.send(super::UI_OPEN, "citizen_view", "", 1); }
    }
}

//只在有实物编号时显示词条，目录和工坊预览显示品质范围。
pub(super) fn inline(ui: &Ui<'_>) {
    let Some(uri) = (unsafe { ui.0.subject.read() }) else { return };
    let object = ui.0.args[2] as i64;
    if object != 0 {
        if ui.send(SELECT, "object", "", object) == 1 { item(ui, true); }
        return;
    }
    let quality = if ui.0.args[1] == 0.0 {
        1 + ui.send(super::UI_COMBO, "preview", "普通预览\n优良预览\n精良预览\n大师预览", 0)
    } else { ui.0.args[1] as i64 };
    if ui.send(SELECT, "item_preview", uri, quality) == 1 { item(ui, false); }
}

//保持选中栏简短，详细数值在单独窗口显示。
pub(super) fn selection(ui: &Ui<'_>) {
    let kind = ui.read("$kind");
    let actor = if kind == "object" { ui.0.args[2] as i64 } else { ui.actor() };
    if ui.send(SELECT, &kind, "", actor) != 1 { return; }
    let affixes = ui.read(":affixes");
    if !affixes.is_empty() { ui.send(UI_COLOR, "", &affixes, 0xffd27eff); return; }
    match kind.as_str() {
        "citizen" => { line(ui, &[("level","等级"),("attack_power","攻击"),("defense","防御"),("attack_speed_pct","攻速")]); }
        "hostile" => { line(ui, &[("attack","攻击"),("armor","护甲"),("cooldown_ms","冷却毫秒")]); }
        "building" => { line(ui, &[("placed","已建体素"),("voxels","总体素"),("installed","已装家具")]); }
        "farm" | "pasture" => { line(ui, &[("width","宽度"),("depth","深度"),("count","数量"),("hungry","饥饿")]); }
        _ => { line(ui, &[("quality","品质"),("quality_worth","价值"),("capacity","容量"),("gizmo_range_x10","射程"),("ammo","弹量")]); }
    }
}

//基础面板与调试目录共用物品详情。
fn item(ui: &Ui<'_>, actual: bool) {
    line(ui, &[("quality_worth","价值"),("appeal_x10","魅力"),("capacity","容量"),("decay_rate_pct","腐败倍率")]);
    line(ui, &[("atk_x10","攻击"),("def_x10","防御"),("range_x10","射程"),("min_level","要求等级")]);
    line(ui, &[("servings","份数"),("satiety_x10","饱食"),("food_buff_pct","增益时长")]);
    line(ui, &[("shelf_min_hours","最短保鲜时数"),("shelf_max_hours","最长保鲜时数")]);
    line(ui, &[("drink_servings","饮用次数"),("drink_x10","解渴"),("tonic_heal_x10","药剂回复"),("heal_x10","治疗")]);
    line(ui, &[("gizmo_ammo","弹匣"),("gizmo_damage_x10","伤害"),("gizmo_range_x10","射程")]);
    line(ui, &[("volley","齐射"),("pierce_targets","命中上限"),("ammo_per_round","每轮耗弹"),("time_modifier_pct","工位耗时")]);
    if actual {
        let affixes = ui.read(":affixes");
        if !affixes.is_empty() { ui.send(UI_COLOR, "", &affixes, 0xffce76ff); }
        line(ui, &[("expires_minutes","剩余保鲜分钟")]);
    } else {
        line(ui, &[("affix_min","最少词条"),("affix_max","最多词条")]);
    }
}

//读取物品的可用职业、配方和掉落来源。
pub(super) fn show(ui: &Ui<'_>, kind: &str) {
    let name = ui.read(":name");
    if !name.is_empty() { ui.send(UI_HEADING, "", &name, 0); }
    let uri = ui.read(":uri");
    if !uri.is_empty() { ui.label(&uri); }
    match kind {
        "item" | "furniture" | "object" => {
            if kind == "furniture" { line(ui, &[("hp","耐久"),("max_hp","上限"),("ammo","余弹"),("max_ammo","弹匣")]); }
            item(ui, kind == "object");
            if kind == "item" {
                let roles: Vec<_> = (0..ui.field("roles").clamp(0,32)).map(|i| ui.read(&format!(":role/{i}"))).collect();
                if !roles.is_empty() { ui.label(&format!("可用职业  {}", roles.join("、"))); }
                if ui.section("source", "制作来源") {
                    for i in 0..ui.field("recipes").clamp(0,64) { ui.label(&ui.read(&format!(":producer/{i}"))); }
                }
            }
        }
        "citizen" => {
            line(ui, &[("level","等级"),("xp","经验"),("xp_next","升级所需"),("happiness","士气")]);
            line(ui, &[("mind","基础思维"),("body","基础体魄"),("spirit","基础精神")]);
            line(ui, &[("effective_mind","当前思维"),("effective_body","当前体魄"),("effective_spirit","当前精神")]);
            line(ui, &[("move_speed_x10","移速"),("attack_cooldown_ms","剩余冷却毫秒")]);
            line(ui, &[("hp","生命"),("max_hp","上限"),("attack_power","攻击"),("defense","防御")]);
            line(ui, &[("attack_range_x10","射程"),("armor_pierce_pct","穿甲"),("attack_speed_pct","攻速")]);
        }
        "building" => {
            line(ui, &[("placed","已建体素"),("voxels","总体素"),("installed","已装家具"),("fixtures","家具总数")]);
        }
        "hostile" => {
            line(ui, &[("hp","生命"),("max_hp","上限"),("attack","攻击"),("armor","护甲")]);
            line(ui, &[("cooldown_ms","冷却毫秒"),("attack_speed_pct","攻速"),("raiding","攻城"),("fleeing","撤离")]);
        }
        "crop" => {
            line(ui, &[("min_level","等级"),("stages","阶段"),("pollinatable","可授粉")]);
            ui.label(&ui.read(":product"));
        }
        "job" => { line(ui, &[("max_level","等级上限"),("staff","人数"),("recipes","配方")]); }
        "landmark" => { line(ui, &[("width","宽度"),("length","长度")]); }
        _ => {
            line(ui, &[("hp","生命"),("max_hp","上限"),("attack_x10","攻击"),("armor_x10","护甲")]);
            line(ui, &[("level","等级"),("xp","经验"),("xp_next","升级所需"),("interval_ms","间隔毫秒")]);
            line(ui, &[("growth_minutes","成长分钟"),("renewal_minutes","产出分钟"),("calories","饱食")]);
            if kind == "monster" && ui.section("drops", "基础掉落") {
                for i in 0..ui.field("drops").clamp(0,128) {
                    let get = |field| ui.send(FIELD, field, "", i);
                    ui.label(&format!("{} ×{}–{}  {:.2}%", ui.read(&format!(":drop/{i}")),
                        get("drop_min"), get("drop_max"), get("drop_chance_ppm") as f64 / 10000.0));
                }
            }
        }
    }
}
