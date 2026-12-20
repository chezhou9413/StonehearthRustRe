use sh_mod_api::*;

//六级专长只对实弹生效，伤害门槛和倍率从绑定表传入。
unsafe extern "C" fn marksman(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &mut *ptr };
    if f.args[2] as u32 == HIT_PROJECTILE && f64::from(f.level) >= f.params[0]
        && f.args[1] <= f.args[3] * f.params[1]
    {
        f.result *= f.params[2];
    }
    CONTINUE
}

//命中通知的主体是受击者，按来源编号把有效命中和击杀记到枪手本人。
unsafe extern "C" fn hit(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    if f.args[1] as u32 != HIT_PROJECTILE || f.args[2] as u32 != ENTITY_HOSTILE || f.input <= 0.0 {
        return CONTINUE;
    }
    unsafe {
        if f.select_citizen(f.args[0] as u32) && f.has_component("record") {
            f.send(COMP_ADD, "record", "hits", 1);
            if f.args[3] <= 0.0 { f.send(COMP_ADD, "record", "kills", 1); }
        }
    }
    CONTINUE
}

//房主从本城重新选取枪手。重复的自动施放指令只设置目标状态。
unsafe extern "C" fn order(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    let Ok(id) = u32::try_from(f.input as i64) else { return CONTINUE };
    unsafe {
        if !f.select_citizen(id) || !f.has_component("record") { return CONTINUE; }
        match f.subject.read() {
            Some("auto") => { f.send(COMP_SET, "record", "auto", f.params[0] as i64); }
            Some("manual") => { f.send(COMP_SET, "record", "auto", 0); }
            Some("focus") if f.send(SKILL_STATUS, "focus", "", 0) == SKILL_READY => {
                f.send(CAST_SKILL, "focus", "", 0);
            }
            _ => {}
        }
    }
    CONTINUE
}

//战术面板展示已装备的实物和当前职业加成，避免在 DLL 里另存一份武器数值。
unsafe extern "C" fn panel(ptr: *mut Call<'_>) -> i32 {
    let f = unsafe { &*ptr };
    unsafe {
        if !f.select_citizen(f.actor) || !f.has_component("record") { return CONTINUE; }
        let Some(weapon) = f.read_string(":mainhand") else { return ERROR };
        let (Some(power), Some(n), Some(range), Some(pierce)) = (f.field("attack_power"),
            f.field("volley"), f.field("attack_range"), f.field("armor_pierce_pct")) else { return ERROR };
        let (Some(hits), Some(kills), Some(auto)) = (f.component("record", "hits"),
            f.component("record", "kills"), f.component("record", "auto")) else { return ERROR };
        f.send(UI_HEADING, "", &weapon, 0);
        f.send(UI_LABEL, "", &sh_mod_api::message("gunner:rust.lib.attack_range_armor_penetration", &[format_args!("{power}"), format_args!("{n}"), format_args!("{range}"), format_args!("{pierce}")]), 0);
        f.send(UI_LABEL, "", &sh_mod_api::message("gunner:rust.lib.hits_defeated", &[format_args!("{hits}"), format_args!("{kills}")]), 0);

        let rate = f.send(QUERY, "ticks_per_second", "", 0);
        if rate <= 0 { return ERROR; }
        let active = f.send(STATUS_WAIT, "steady", "", 0);
        let status = f.send(SKILL_STATUS, "focus", "", 0);
        let label = if active > 0 {
            sh_mod_api::message("gunner:rust.lib.aiming_s_left", &[format_args!("{}", (active + rate - 1) / rate)])
        } else if status == SKILL_COOLDOWN {
            let left = f.send(SKILL_WAIT, "focus", "", 0);
            sh_mod_api::message("gunner:rust.lib.take_aim_cooldown_s", &[format_args!("{}", (left + rate - 1) / rate)])
        } else if status == SKILL_READY { "i18n(gunner:rust.lib.take_aim)".to_owned() }
        else { "i18n(gunner:rust.lib.take_aim_unavailable)".to_owned() };
        if f.send(UI_BUTTON, "focus", &label, i64::from(status != SKILL_READY)) == 1 {
            f.send(UI_ACTION, "order", "focus", f.actor.into());
        }
        let (next, label) = if auto > 0 { ("manual", "i18n(gunner:rust.lib.auto_aim_switch_manual)") }
            else { ("auto", "i18n(gunner:rust.lib.manual_enable_auto_aim)") };
        if f.send(UI_BUTTON, "toggle", label, 0) == 1 {
            f.send(UI_ACTION, "order", next, f.actor.into());
        }
    }
    CONTINUE
}

handlers!("marksman" => marksman, "hit" => hit, "order" => order, "panel" => panel);
