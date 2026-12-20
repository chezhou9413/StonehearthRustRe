use sh_assets::i18n as lang;
use std::fmt::Write;

use sh_assets::vanilla::tonics::{Potion, Tonic, TonicKind, Tonics};

//药剂提示取当前内容包的实际倍率，百分数精确到十分位。
pub(crate) fn description(rules: &Tonics, tonic: &Tonic) -> String {
    let mut text = lang::trf("ui.hud.whole_city_effect_game_hours", &[format_args!("{}", tonic.hours)]);
    let mut add = |name: &str, factor: f32| {
        let tenths = ((factor - 1.0) * 1000.0).round() as i32;
        if tenths == 0 { return; }
        let percent = tenths as f32 / 10.0;
        let _ = write!(text, " · {name} {percent:+}%");
    };
    match tonic.kind {
        TonicKind::Stamina => add(lang::tr("ui.hud.endurance"), rules.stamina),
        TonicKind::Courage => add(lang::tr("ui.hud.courage_2"), rules.courage),
        TonicKind::Energy => {
            add(lang::tr("ui.hud.sleepiness"), rules.sleepiness);
            add(lang::tr("ui.hud.courage"), rules.diligence);
            add(lang::tr("ui.hud.speed"), rules.speed);
        }
        TonicKind::Strength => add(lang::tr("ui.hud.fiber"), rules.muscle),
        TonicKind::Potion => return match &rules.potions[&tonic.item] {
            Potion::Enhance { add: [mind, body, spirit], limit } =>
                lang::trf("ui.hud.mind_body_spirit_most_layer", &[format_args!("{text}"),
                            format_args!("{mind:+}"),
                            format_args!("{body:+}"),
                            format_args!("{spirit:+}"),
                            format_args!("{limit}")]),
            Potion::Haste { speed, hp_cap } => lang::trf("ui.hud.speed_life_limit_down", &[format_args!("{text}"),
                format_args!("{:+.0}", (speed - 1.0) * 100.0),
                format_args!("{hp_cap}")]),
            Potion::Joy { calories, .. } => lang::trf("ui.hud.hearthlings_dance_have_fun_diet", &[format_args!("{calories}")]),
            Potion::Forget => lang::tr("ui.hud.clearing_city_s_population_s").into(),
            Potion::Recall { sleepiness, .. } => lang::trf("ui.hud.sending_mobile_hearthlings_back_camp", &[format_args!("{sleepiness}")]),
            Potion::Appearance => lang::tr("ui.hud.selecting_resident_look_again_randomly").into(),
        },
        TonicKind::Purify => return lang::trf("ui.hud.cleaning_up_negative_state_city", &[format_args!("{:.0}", tonic.hours * 60.0)]),
    }
    text
}

//选择名单从房主同步的居民重新生成，取消与选人都由房主结算。
pub(crate) fn choose_appearance(ctx: &egui::Context, world: &sh_sim::GameWorld, owner: u8, actions: &mut super::UiActions) {
    if !world.appearance_pending(owner) { return; }
    let mut decision = None;
    egui::Window::new(lang::tr("ui.hud.appearance_potion")).collapsible(false).resizable(false).show(ctx, |ui| {
        ui.label(lang::tr("ui.hud.choose_resident_re_route_his"));
        egui::ScrollArea::vertical().max_height(300.0).show(ui, |ui| {
            for c in world.citizens.iter().filter(|c| c.potion_target(owner)) {
                if ui.button(format!("{} · {}", c.name, c.role)).clicked() { decision = Some(Some(c.id)); }
            }
        });
        if ui.button(lang::tr("ui.hud.give_up_change")).clicked() { decision = Some(None); }
    });
    if let Some(citizen_id) = decision {
        actions.player_commands.push(sh_sim::PlayerCommand::ChangeAppearance { citizen_id });
        actions.clicked_ui = true;
    }
}
