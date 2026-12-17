use sh_assets::vanilla::jobs::{ArrowMode, ArrowRules};

//按钮表示当前能力，悬停时同时说明下一项。
fn label(mode: ArrowMode) -> &'static str {
    match mode {
        ArrowMode::Plain => "普通箭",
        ArrowMode::Slow => "减速箭",
        ArrowMode::Fire => "火焰箭",
    }
}

//持续时间使用游戏分钟，概率与受击时的实际判定共用定义。
pub(super) fn tip(mode: ArrowMode, next: ArrowMode, rules: &ArrowRules) -> String {
    let effect = match mode {
        ArrowMode::Plain => "命中时不附加状态。".to_owned(),
        ArrowMode::Slow => format!("命中时有 {:.0}% 的概率使移动速度变为原来的 {:.0}%，持续 {} 游戏分钟。",
            rules.slow.chance * 100.0, rules.speed_multiplier * 100.0, rules.slow.minutes),
        ArrowMode::Fire => format!("命中时有 {:.0}% 的概率点燃目标，持续 {} 游戏分钟。每 {} 分钟损失 {} 点生命。",
            rules.fire.chance * 100.0, rules.fire.minutes, rules.pulse_minutes, rules.pulse_damage),
    };
    format!("当前使用{}\n{effect}\n点击切换到{}。已射出的箭保留外观，附加效果按命中时的箭袋判定。", label(mode), label(next))
}
