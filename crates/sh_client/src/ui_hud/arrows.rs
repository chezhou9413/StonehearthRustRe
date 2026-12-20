use sh_assets::i18n as lang;
use sh_assets::vanilla::jobs::{ArrowMode, ArrowRules};

//按钮表示当前能力，悬停时同时说明下一项。
fn label(mode: ArrowMode) -> &'static str {
    match mode {
        ArrowMode::Plain => lang::tr("ui.hud.normal_arrow"),
        ArrowMode::Slow => lang::tr("ui.hud.slow_arrows"),
        ArrowMode::Fire => lang::tr("ui.hud.flaming_arrows"),
    }
}

//持续时间使用游戏分钟，概率与受击时的实际判定共用定义。
pub(super) fn tip(mode: ArrowMode, next: ArrowMode, rules: &ArrowRules) -> String {
    let effect = match mode {
        ArrowMode::Plain => lang::tr("ui.hud.do_attach_status_when_hit").to_owned(),
        ArrowMode::Slow => lang::trf("ui.hud.when_hits_hits_probability_moving", &[format_args!("{:.0}", rules.slow.chance * 100.0),
            format_args!("{:.0}", rules.speed_multiplier * 100.0),
            format_args!("{}", rules.slow.minutes)]),
        ArrowMode::Fire => lang::trf("ui.hud.when_hits_hits_probability_ignite", &[format_args!("{:.0}", rules.fire.chance * 100.0),
            format_args!("{}", rules.fire.minutes),
            format_args!("{}", rules.pulse_minutes),
            format_args!("{}", rules.pulse_damage)]),
    };
    lang::trf("ui.hud.current_use_click_switch_arrow", &[format_args!("{}", label(mode)), format_args!("{effect}"), format_args!("{}", label(next))])
}
