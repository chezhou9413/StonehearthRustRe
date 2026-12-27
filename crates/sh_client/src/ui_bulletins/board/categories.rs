use sh_assets::i18n as lang;
use sh_sim::{BulletinItem, BulletinKind};

//设置中的五项开关与通知页签使用同一顺序。
pub(crate) const NOTICE_CATEGORIES: [&str; 5] = [
    "ui.bulletins.town_news", "ui.bulletins.citizen_news", "ui.bulletins.diplomacy_news",
    "ui.bulletins.battle_news", "ui.bulletins.warning_news",
];

//分类只根据事件元数据判断，不依赖消息语言或模组改过的标题。
#[derive(Default, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) enum Group {
    Town,
    Citizen,
    Diplomacy,
    Battle,
    Warning,
    Trade,
    Quest,
    #[default]
    All,
}

impl Group {
    pub(super) const NEWS: [Self; 6] = [Self::All, Self::Town, Self::Citizen, Self::Diplomacy, Self::Battle, Self::Warning];
    pub(super) const ASSIGNMENTS: [Self; 3] = [Self::All, Self::Trade, Self::Quest];

    //来访商人和任务在待办中显示，相关横幅仍归入城镇事件。
    pub(super) fn of(b: &BulletinItem) -> Self {
        if b.is_assignment() {
            return if matches!(b.kind, BulletinKind::TradeOffer | BulletinKind::Shop) { Self::Trade } else { Self::Quest };
        }
        if b.raid_wave.is_some() || b.kind == BulletinKind::Combat { return Self::Battle; }
        if b.is_alert() { return Self::Warning; }
        if b.zoom_to_citizen.is_some() || matches!(b.kind, BulletinKind::LevelUp | BulletinKind::Profession { .. }) {
            return Self::Citizen;
        }
        if b.speaker_name.is_some() || b.portrait_path.is_some() || !b.choices.is_empty() { return Self::Diplomacy; }
        Self::Town
    }

    //关闭分类后仍可在列表中查阅。
    pub(super) fn enabled(self, enabled: &[bool; 5]) -> bool {
        match self {
            Self::Trade | Self::Quest => enabled[Self::Town as usize],
            Self::All => true,
            _ => enabled[self as usize],
        }
    }

    //页签包含当前分组的消息数。
    pub(super) fn label(self, count: usize) -> String {
        let key = match self {
            Self::All => return lang::trf("ui.bulletins.all", &[format_args!("{count}")]),
            Self::Trade => "ui.bulletins.trade_tab",
            Self::Quest => "ui.bulletins.quest_tab",
            _ => NOTICE_CATEGORIES[self as usize],
        };
        format!("{} ({count})", lang::tr(key))
    }
}
