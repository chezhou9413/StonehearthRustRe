use std::fmt::Write;

use sh_assets::vanilla::tonics::{Tonic, TonicKind, Tonics};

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
    }
    text
}
