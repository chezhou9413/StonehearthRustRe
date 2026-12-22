use crate::{Host, Order, RATIONS, decode, encode, expedition::Expedition, map::{AREA, Cell, Guard}, scene};
use sh_mod_api::*;
use std::cell::RefCell;

//只缓存客户端最近一次成功解码的展示数据，读档、切换城镇或回合变化时按持久文本替换。
struct Preview {
    source: String,
    state: Expedition,
    actor: usize,
    blocks: Vec<SceneBox>,
}

thread_local! {
    static VIEW: RefCell<Option<Preview>> = const { RefCell::new(None) };
}

impl Host<'_> {
    //所有操作排队发送给房主，界面不提前发放奖励或更改队员位置。
    fn submit(&self, command: Order) {
        match encode(&command) {
            Ok(payload) => { self.call(UI_ACTION, "run", &payload, self.sequence()); }
            Err(e) => { self.call(LOG, &e, "", LOG_ERROR); }
        }
    }

    //展示空闲入口、远征队或读档错误。
    pub fn board(&self) {
        let status = self.text(&self.key("notice"));
        if !status.is_empty() { self.call(UI_COLOR, "", &status, 0xffc276ff); }
        let source = self.text(&self.key("run"));
        if source.is_empty() {
            self.roster();
            return;
        }
        VIEW.with_borrow_mut(|cache| {
            if cache.as_ref().is_none_or(|v| v.source != source) {
                let state = match decode(&source) {
                    Ok(s) => s,
                    Err(e) => { self.call(UI_COLOR, "", &e, 0xff807aff); return; }
                };
                *cache = Some(Preview { source, state, actor: usize::MAX, blocks: Vec::new() });
            }
            let view = cache.as_mut().unwrap();
            self.dungeon(view);
        });
    }

    //勾选使用持久居民编号。即使派工改变列表顺序也不会点到另一名居民。
    fn roster(&self) {
        self.call(UI_HEADING, "", "i18n(emberdeep:roster)", 0);
        self.call(UI_LABEL, "", "i18n(emberdeep:goal)", 0);
        self.call(UI_SEPARATOR, "", "", 0);
        let count = self.call(QUERY, "town_citizens", "", 0);
        let mut picked = Vec::new();
        for index in 0..count {
            if self.call(SELECT_NTH, "citizen", "", index) != 1 { continue; }
            let Some(member) = self.selected() else { continue };
            let weapon = if member.weapon.is_empty() { "i18n(emberdeep:unarmed)" } else { &member.weapon };
            let text = message("emberdeep:member", &[format_args!("{}", member.name),
                format_args!("{}", member.hp), format_args!("{}", member.max), format_args!("{weapon}"),
                format_args!("{}", member.power), format_args!("{}", member.armor), format_args!("{}", member.range)]);
            if self.call(UI_CHECKBOX, &format!("person{}", member.id), &text, 0) == 1 {
                picked.push(member.id);
            }
        }
        self.call(UI_SEPARATOR, "", "", 0);
        self.call(UI_COLOR, "", &message("emberdeep:picked", &[format_args!("{}", picked.len())]), 0x8de7dfff);
        let mut options = Vec::new();
        let mut choices = Vec::new();
        for (i, key) in RATIONS.iter().enumerate() {
            let stock = self.call(QUERY, "stock", key, 0);
            if stock > 0 {
                options.push(message("emberdeep:stock", &[format_args!("i18n(emberdeep:{key})"), format_args!("{stock}")]));
                choices.push(i);
            }
        }
        if count <= 3 {
            self.call(UI_COLOR, "", "i18n(emberdeep:stay)", 0xffc276ff);
        } else if options.is_empty() {
            self.call(UI_COLOR, "", "i18n(emberdeep:no_food)", 0xffc276ff);
        } else {
            let which = self.call(UI_COMBO, "food", &options.join("\n"), 0) as usize;
            if self.call(UI_BUTTON, "deploy", "i18n(emberdeep:deploy)", i64::from(picked.len() != 3)) == 1
                && let (Ok(team), Some(&food)) = (picked.try_into(), choices.get(which)) {
                self.call(UI_RESET, "focus", "", 0);
                self.call(UI_RESET, "retreat", "", 0);
                self.submit(Order::Deploy(team, food));
            }
        }
        self.call(UI_LABEL, "", "i18n(emberdeep:switch_hint)", 0);
    }

    //编队选择和旋转角度只保存在本机。点击结果按地图格编号传回。
    fn dungeon(&self, view: &mut Preview) {
        let run = &view.state;
        self.call(UI_COLOR, "", &message("emberdeep:pack", &[format_args!("{}", run.turn),
            format_args!("{}", run.food), format_args!("{}", run.copper), format_args!("{}", run.iron),
            format_args!("{}", run.gold), format_args!("{}", run.xp)]), 0xffd487ff);
        let mut actors = String::from("i18n(emberdeep:all)");
        for h in &run.team {
            let name = h.name.replace(['\r', '\n'], " ");
            actors.push_str(&format!("\n{name}   {}/{} HP", h.hp, h.max));
        }
        let actor = self.call(UI_COMBO, "focus", &actors, 0) as usize;
        if actor != view.actor {
            view.blocks = scene::blocks(run, actor);
            view.actor = actor;
        }
        let hit = unsafe { self.0.scene("mine", scene::FOCUS, 22.0, 0.12, 1.01, 1.74, &view.blocks) };
        if (1..=AREA as u64).contains(&hit.unsigned_abs()) {
            let at = hit.unsigned_abs() as Cell - 1;
            let hint = tooltip(run, at);
            self.call(UI_TOOLTIP, "", &hint, 0);
            if hit > 0 && !run.mine.wall(at) { self.submit(Order::Go(at, actor)); }
        }
        let mut flags = 0;
        if run.food == 0 || run.team.iter().enumerate().all(|(i, h)| (actor != 0 && i+1 != actor) || h.hp == h.max) {
            flags |= 1;
        }
        if run.at_exit() { flags |= 2; } else { flags |= 4; }
        let commands = "i18n(emberdeep:eat)\ni18n(emberdeep:rally)\ni18n(emberdeep:home)\ni18n(emberdeep:town)";
        match self.call(UI_BUTTONS, "orders", commands, flags) {
            1 => self.submit(Order::Eat(actor)),
            2 => self.submit(Order::Go(run.mine.exit, 0)),
            3 => self.submit(Order::Home),
            4 => { self.call(UI_OPEN, "board", "", 0); }
            _ => {}
        }
        self.call(UI_COLOR, "", &run.news, 0x8de7dfff);
        self.call(UI_LABEL, "", "i18n(emberdeep:controls)", 0);
        if self.call(UI_SECTION, "retreat", "i18n(emberdeep:retreat)", 0) == 1
            && self.call(UI_BUTTON, "rescue", "i18n(emberdeep:confirm)", 0) == 1 {
            self.call(UI_RESET, "retreat", "", 0);
            self.submit(Order::Rescue);
        }
    }
}

//按实际格子动态给出可执行操作，生命值来自已结算的回合。
fn tooltip(run: &Expedition, at: Cell) -> String {
    let m = &run.mine;
    if let Some(h) = run.team.iter().find(|h| h.at == at) {
        return message("emberdeep:unit", &[format_args!("{}", h.name), format_args!("{}", h.hp),
            format_args!("{}", h.max), format_args!("{}", h.power), format_args!("{}", h.armor)]);
    }
    if let Some(g) = m.guards.iter().find(|g| g.at == at && g.hp != 0) {
        return message(if g.boss { "emberdeep:boss" } else { "emberdeep:guard" },
            &[format_args!("{}", g.hp), format_args!("{}", Guard::health(g.boss))]);
    }
    let key = if m.wall(at) { "rock" }
        else if m.exit == at { "exit" }
        else if m.copper.contains(&at) { "mine_copper" }
        else if m.iron.contains(&at) { "mine_iron" }
        else if m.vault == Some(at) {
            if m.guards.iter().any(|g| g.boss && g.hp > 0) { "locked" } else { "open" }
        } else { "walk" };
    format!("i18n(emberdeep:{key})")
}
