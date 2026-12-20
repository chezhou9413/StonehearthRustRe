use std::fmt::Write;

use sh_assets::vanilla::tonics::{Potion, Tonic, TonicKind, Tonics};

//药剂提示取当前内容包的实际倍率，百分数精确到十分位。
pub(crate) fn description(rules: &Tonics, tonic: &Tonic) -> String {
    let mut text = format!("全城生效 {} 游戏小时", tonic.hours);
    let mut add = |name: &str, factor: f32| {
        let tenths = ((factor - 1.0) * 1000.0).round() as i32;
        if tenths == 0 { return; }
        let percent = tenths as f32 / 10.0;
        let _ = write!(text, " · {name} {percent:+}%");
    };
    match tonic.kind {
        TonicKind::Stamina => add("耐力", rules.stamina),
        TonicKind::Courage => add("勇气", rules.courage),
        TonicKind::Energy => {
            add("困意", rules.sleepiness);
            add("勤勉", rules.diligence);
            add("移速", rules.speed);
        }
        TonicKind::Strength => add("肌力", rules.muscle),
        TonicKind::Potion => return match &rules.potions[&tonic.item] {
            Potion::Enhance { add: [mind, body, spirit], limit } =>
                format!("{text} · 心智 {mind:+} · 体魄 {body:+} · 精神 {spirit:+} · 最多 {limit} 层，属性最低为 1"),
            Potion::Haste { speed, hp_cap } => format!("{text} · 移速 {:+.0}% · 生命上限降至 {hp_cap}", (speed - 1.0) * 100.0),
            Potion::Joy { calories, .. } => format!("居民会跳舞并感到愉快，饱食度变为 {calories}"),
            Potion::Forget => "清除全城居民的当前想法，心情恢复到基础值".into(),
            Potion::Recall { sleepiness, .. } => format!("将可行动的居民传送回营地，困意变为 {sleepiness}"),
            Potion::Appearance => "选择一名居民重新随机外观，性别和种族保持不变".into(),
        },
        TonicKind::Purify => return format!("净化全城对应的负面状态，并在 {:.0} 游戏分钟内免疫", tonic.hours * 60.0),
    }
    text
}

//选择名单从房主同步的居民重新生成，取消与选人都由房主结算。
pub(crate) fn choose_appearance(ctx: &egui::Context, world: &sh_sim::GameWorld, owner: u8, actions: &mut super::UiActions) {
    if !world.appearance_pending(owner) { return; }
    let mut decision = None;
    egui::Window::new("外观药水").collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label("选择一名居民，重新随机其外观。");
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for c in world.citizens.iter().filter(|c| c.potion_target(owner)) {
                if ui.button(format!("{} · {}", c.name, c.role)).clicked() { decision = Some(Some(c.id)); }
            }
        });
        if ui.button("放弃这次改变（药水已消耗）").clicked() { decision = Some(None); }
    });
    if let Some(citizen_id) = decision {
        actions.player_commands.push(sh_sim::PlayerCommand::ChangeAppearance { citizen_id });
        actions.clicked_ui = true;
    }
}
