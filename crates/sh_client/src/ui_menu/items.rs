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
    pub key: &'static str,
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
            _ => return self.title.to_string(),
        };
        sh_assets::i18n::t_or(k, self.title)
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
    item!("town", "城镇概览", "I", Panel(ManagementPanel::Town)),
    item!("citizens", "居民", "C", Panel(ManagementPanel::Citizens)),
    item!("build", "建造", "B", Panel(ManagementPanel::Build)),
    item!("place_item", "放置", "", Menu(StartSubMenu::Place)),
    item!(
        "harvest",
        "采集与挖掘",
        "Shift+H",
        Menu(StartSubMenu::Harvest)
    ),
    item!("zone", "分区", "Z", Menu(StartSubMenu::Zone)),
    item!("dock_crafters", "工坊", "", Menu(StartSubMenu::Crafter)),
    item!("fight", "防卫", "", Menu(StartSubMenu::Fight)),
    item!(
        "manage_bulletins",
        "公告",
        "Shift+1",
        Menu(StartSubMenu::Bulletins)
    ),
    item!(
        "multiplayer_menu",
        "多人联机",
        "",
        Panel(ManagementPanel::Multiplayer)
    ),
];

//按安装包中的顺序列出各组的命令。
pub(super) fn submenu(menu: StartSubMenu) -> (&'static str, &'static [Item<'static>]) {
    match menu {
        StartSubMenu::Place => (
            "放置",
            &[
                item!(
                    "place_item",
                    "放置家具",
                    "P",
                    Panel(ManagementPanel::Furniture)
                ),
                item!("build_ladder", "搭建木梯", "L", Tool(ToolMode::BuildLadder)),
            ],
        ),
        StartSubMenu::Harvest => (
            "采集与挖掘",
            &[
                item!("harvest_cmd", "采集资源", "H", Tool(ToolMode::Harvest)),
                item!("mine", "开挖隧道", "M", Tool(ToolMode::MineTunnel)),
                item!("mine_block", "自定义矿区", "N", Tool(ToolMode::MineCustom)),
                item!("cancel", "取消任务", "", Tool(ToolMode::Cancel)),
                item!("loot", "优先搬运", "Shift+L", Tool(ToolMode::LootItem)),
                item!("clear", "清除障碍", "", Tool(ToolMode::ClearItem)),
                Item { title: "野外觅食", image: "", command: Tool(ToolMode::Forage), key: "", job: None },
            ],
        ),
        StartSubMenu::Zone => (
            "分区",
            &[
                item!("zone_stockpile", "仓储堆场", "O", Tool(ToolMode::Stockpile)),
                Item {
                    job: Some(JobId::Farmer),
                    ..item!("zone_farm", "农田", "F", Tool(ToolMode::Farm))
                },
                Item {
                    job: Some(JobId::Trapper),
                    ..item!("zone_trap", "狩猎区", "T", Tool(ToolMode::ZoneTrapping))
                },
                item!("zone_pasture", "牧场", "", Tool(ToolMode::ZonePasture)),
            ],
        ),
        StartSubMenu::Crafter => (
            "工坊",
            &[
                workshop!("carpenter", "木匠工坊", JobId::Carpenter),
                workshop!("weaver", "织工工坊", JobId::Weaver),
                workshop!("mason", "石匠工坊", JobId::Mason),
                workshop!("blacksmith", "铁匠工坊", JobId::Blacksmith),
                workshop!("cook", "厨房", JobId::Cook),
                workshop!("potter", "陶工工坊", JobId::Potter),
                workshop!("herbalist", "草药师工坊", JobId::Herbalist),
                workshop!("engineer", "工程师工坊", JobId::Engineer),
                workshop!("geomancer", "地术师工坊", JobId::Geomancer),
            ],
        ),
        StartSubMenu::Fight => (
            "防卫",
            &[
                item!("town_defense", "城镇警戒", "R", Alert),
                item!("party_1", "赤红小队", "7", Panel(ManagementPanel::Party(0))),
                item!("party_2", "蔚蓝小队", "8", Panel(ManagementPanel::Party(1))),
                item!("party_3", "翡翠小队", "9", Panel(ManagementPanel::Party(2))),
                item!("party_4", "紫罗兰小队", "0", Panel(ManagementPanel::Party(3))),
            ],
        ),
        StartSubMenu::Bulletins => ("公告", &[]),
    }
}
