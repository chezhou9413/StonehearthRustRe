use serde::Deserialize;

//保留原版语言键，切换语言时按当前语言显示六条城镇晋升路线。
#[derive(Clone, Debug, Deserialize)]
pub struct Proclamation {
    pub title: String,
    pub dialog_title: String,
    pub tier_title: String,
    pub reward_message: String,
    pub reward_message_ctd: String,
    pub achievements: Vec<Achievement>,
}

//每项成就使用本王国的名称和勋带图。
#[derive(Clone, Debug, Deserialize)]
pub struct Achievement {
    pub name: String,
    pub icon: String,
}
