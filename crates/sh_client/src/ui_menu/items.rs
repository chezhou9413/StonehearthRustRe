use sh_assets::i18n as lang;
use sh_sim::JobId;

use crate::ui::{ManagementPanel, StartSubMenu, ToolMode};

//菜单项直接对应现有面板、工具或模拟指令。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Panel(ManagementPanel),
    Menu(StartSubMenu),
    Tool(ToolMode),
    Alert,
}

//图片保留安装包中的原始尺寸，快捷键文本只在悬停时显示。
#[derive(Clone, Copy)]
pub(super) struct Item<'a> {
    pub image: &'a str,
    pub title: &'static str,
    pub key: &'a str,
    pub command: Command,
    pub job: Option<JobId>,
}

impl Item<'_> {
    //工坊显示当前王国的职业名称，其余按钮沿用底栏词条。
    pub fn localized_title(&self, world: &sh_sim::GameWorld) -> String {
        if let Some(job) = self.job {
            return match self.command {
                Command::Tool(ToolMode::Farm) => sh_assets::i18n::t("ui.dock.farm"),
                Command::Tool(ToolMode::ZoneTrapping) => sh_assets::i18n::t("ui.dock.trapping"),
                Command::Panel(ManagementPanel::Workshop(_)) => world.job_display_name(world.viewer, job).to_owned(),
                _ => job.localized_label(),
            };
        }
        let k = match self.command {
            Command::Panel(ManagementPanel::Town) => "ui.dock.town",
            Command::Panel(ManagementPanel::Citizens) => "ui.dock.citizens",
            Command::Panel(ManagementPanel::Build) => "ui.dock.build",
            Command::Panel(ManagementPanel::Furniture) => "ui.dock.place_furniture",
            Command::Panel(ManagementPanel::Multiplayer) => "ui.dock.multiplayer",
            Command::Panel(ManagementPanel::Party(0)) => "ui.dock.party_1",
            Command::Panel(ManagementPanel::Party(1)) => "ui.dock.party_2",
            Command::Panel(ManagementPanel::Party(2)) => "ui.dock.party_3",
            Command::Panel(ManagementPanel::Party(_)) => "ui.dock.party_4",
            Command::Menu(StartSubMenu::Place) => "ui.dock.place",
            Command::Menu(StartSubMenu::Harvest) => "ui.dock.harvest",
            Command::Menu(StartSubMenu::Zone) => "ui.dock.zone",
            Command::Menu(StartSubMenu::Crafter) => "ui.dock.crafters",
            Command::Menu(StartSubMenu::Fight) => "ui.dock.fight",
            Command::Menu(StartSubMenu::Bulletins) => "ui.dock.bulletins",
            Command::Tool(ToolMode::BuildLadder) => "ui.dock.build_ladder",
            Command::Tool(ToolMode::Harvest) => "ui.dock.harvest_cmd",
            Command::Tool(ToolMode::MineTunnel) => "ui.dock.mine_tunnel",
            Command::Tool(ToolMode::MineCustom) => "ui.dock.mine_custom",
            Command::Tool(ToolMode::Cancel) => "ui.dock.cancel_task",
            Command::Tool(ToolMode::LootItem) => "ui.dock.loot",
            Command::Tool(ToolMode::ClearItem) => "ui.dock.clear",
            Command::Tool(ToolMode::Stockpile) => "ui.dock.stockpile",
            Command::Tool(ToolMode::ZonePasture) => "ui.dock.pasture",
            Command::Alert => "ui.dock.town_alert",
            _ => return lang::t(self.title),
        };
        lang::t(k)
    }
}

//按菜单图片目录生成静态资源路径。
macro_rules! item {
    ($image:literal, $title:literal, $key:literal, $action:expr) => {
        Item {
            image: concat!("stonehearth/ui/game/start_menu/images/", $image, ".png"),
            title: $title,
            key: $key,
            command: $action,
            job: None,
        }
    };
}

//工坊使用对应职业的专用底栏按钮。
macro_rules! workshop {
    ($dir:literal, $label:literal, $job:expr) => {
        Item {
            image: concat!(
                "stonehearth/jobs/",
                $dir,
                "/images/",
                $dir,
                "_menu_icon.png"
            ),
            title: $label,
            key: "",
            command: Command::Panel(ManagementPanel::Workshop($job)),
            job: Some($job),
        }
    };
}

use Command::{Alert, Menu, Panel, Tool};

pub(super) const ROOT: &[Item] = &[
    item!("town", "ui.menu.town_overview", "I", Panel(ManagementPanel::Town)),
    item!("citizens", "ui.menu.citizens", "C", Panel(ManagementPanel::Citizens)),
    item!("build", "ui.menu.design_build", "B", Panel(ManagementPanel::Build)),
    item!("place_item", "ui.menu.place", "", Menu(StartSubMenu::Place)),
    item!(
        "harvest",
        "ui.menu.harvest_mine",
        "Shift+H",
        Menu(StartSubMenu::Harvest)
    ),
    item!("zone", "ui.menu.zones", "Z", Menu(StartSubMenu::Zone)),
    item!("dock_crafters", "ui.menu.workshops", "", Menu(StartSubMenu::Crafter)),
    item!("fight", "ui.menu.fight_defend", "", Menu(StartSubMenu::Fight)),
    Item {
        image: "stonehearth/ui/game/bulletin/bulletin_notification/images/quest_icon.png",
        title: "ui.bulletins.assignments", key: "", command: Menu(StartSubMenu::Assignments), job: None,
    },
    item!(
        "manage_bulletins",
        "ui.menu.bulletins",
        "Shift+1",
        Menu(StartSubMenu::Bulletins)
    ),
    item!(
        "multiplayer_menu",
        "ui.menu.multiplayer",
        "",
        Panel(ManagementPanel::Multiplayer)
    ),
];

//按安装包中的顺序列出各组的命令。
pub(super) fn submenu(menu: StartSubMenu) -> (&'static str, &'static [Item<'static>]) {
    match menu {
        StartSubMenu::Place => (
            lang::tr("ui.menu.place"),
            &[
                item!(
                    "place_item",
                    "ui.menu.place_item",
                    "P",
                    Panel(ManagementPanel::Furniture)
                ),
                item!("build_ladder", "ui.menu.build_ladder", "L", Tool(ToolMode::BuildLadder)),
                item!("loot", "ui.menu.haul_town_items", "Shift+L", Tool(ToolMode::LootItem)),
                item!("cancel", "ui.menu.cancel_tasks", "", Tool(ToolMode::Cancel)),
            ],
        ),
        StartSubMenu::Harvest => (
            lang::tr("ui.menu.harvest_mine"),
            &[
                item!("harvest_cmd", "ui.menu.harvest", "H", Tool(ToolMode::Harvest)),
                item!("mine", "ui.menu.mine_tunnel_x4", "M", Tool(ToolMode::MineTunnel)),
                item!("mine_block", "ui.menu.custom_mine", "N", Tool(ToolMode::MineCustom)),
                item!("cancel", "ui.menu.cancel_tasks", "", Tool(ToolMode::Cancel)),
                item!("loot", "ui.menu.loot_items", "Shift+L", Tool(ToolMode::LootItem)),
                item!("clear", "ui.menu.clear_items", "", Tool(ToolMode::ClearItem)),
                Item { title: "ui.menu.forage", image: "", command: Tool(ToolMode::Forage), key: "", job: None },
            ],
        ),
        StartSubMenu::Zone => (
            lang::tr("ui.menu.zones"),
            &[
                item!("zone_stockpile", "ui.menu.stockpile", "O", Tool(ToolMode::Stockpile)),
                Item {
                    job: Some(JobId::Farmer),
                    ..item!("zone_farm", "ui.menu.farm", "F", Tool(ToolMode::Farm))
                },
                Item {
                    job: Some(JobId::Trapper),
                    ..item!("zone_trap", "ui.menu.trapping_grounds", "T", Tool(ToolMode::ZoneTrapping))
                },
                item!("zone_pasture", "ui.menu.pasture", "", Tool(ToolMode::ZonePasture)),
            ],
        ),
        StartSubMenu::Crafter => (
            lang::tr("ui.menu.workshops"),
            &[
                workshop!("carpenter", "ui.menu.carpenter_workshop", JobId::Carpenter),
                workshop!("weaver", "ui.menu.weaver_workshop", JobId::Weaver),
                workshop!("mason", "ui.menu.mason_workshop", JobId::Mason),
                workshop!("blacksmith", "ui.menu.blacksmith_workshop", JobId::Blacksmith),
                workshop!("cook", "ui.menu.kitchen", JobId::Cook),
                workshop!("potter", "ui.menu.potter_workshop", JobId::Potter),
                workshop!("herbalist", "ui.menu.herbalist_workshop", JobId::Herbalist),
                workshop!("engineer", "ui.menu.engineer_workshop", JobId::Engineer),
                workshop!("geomancer", "ui.menu.geomancer_workshop", JobId::Geomancer),
            ],
        ),
        StartSubMenu::Fight => (
            lang::tr("ui.menu.fight_defend"),
            &[
                item!("town_defense", "ui.menu.town_defense_alert", "R", Alert),
                item!("party_1", "ui.menu.red_party", "7", Panel(ManagementPanel::Party(0))),
                item!("party_2", "ui.menu.blue_party", "8", Panel(ManagementPanel::Party(1))),
                item!("party_3", "ui.menu.green_party", "9", Panel(ManagementPanel::Party(2))),
                item!("party_4", "ui.menu.purple_party", "0", Panel(ManagementPanel::Party(3))),
            ],
        ),
        StartSubMenu::Bulletins => (lang::tr("ui.menu.bulletins"), &[]),
        StartSubMenu::Assignments => (lang::tr("ui.bulletins.assignments"), &[]),
    }
}
