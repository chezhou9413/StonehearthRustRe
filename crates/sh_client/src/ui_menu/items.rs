use sh_assets::i18n as lang;
use sh_sim::JobId;

use crate::ui::{ManagementPanel, StartSubMenu, ToolMode};

//菜单项直接对应现有面板、工具或模拟指令。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Command {
    Panel(ManagementPanel),
    Menu(StartSubMenu),
    Tool(ToolMode),
    Extension,
    Fence,
    Alert,
}

//图片保留安装包中的原始尺寸，快捷键文本只在悬停时显示。
#[derive(Clone, Copy)]
pub(super) struct Item<'a> {
    pub image: &'a str,
    pub widget: Option<&'a sh_assets::ui::Widget>,
    pub key: &'a str,
    pub command: Command,
    pub job: Option<JobId>,
}

impl Item<'_> {
    //工坊显示当前王国的职业名称，其余按钮沿用底栏词条。
    pub fn localized_title(&self, world: &sh_sim::GameWorld) -> String {
        if let Some(w) = self.widget && !w.title.is_empty() { return lang::label(&w.title).to_owned(); }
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
            Command::Tool(ToolMode::PackFurniture) => "ui.dock.pack_furniture",
            Command::Tool(ToolMode::Uproot) => "ui.dock.uproot",
            Command::Tool(ToolMode::ClearItem) => "ui.dock.clear",
            Command::Tool(ToolMode::Stockpile) => "ui.dock.stockpile",
            Command::Tool(ToolMode::ZonePasture) => "ui.dock.pasture",
            Command::Alert => "ui.dock.town_alert",
            Command::Menu(StartSubMenu::Assignments) => "ui.bulletins.assignments",
            Command::Tool(ToolMode::Forage) => "ui.menu.forage",
            Command::Tool(ToolMode::LayGrass) => "ui.menu.lay_grass",
            Command::Tool(ToolMode::Hunt) => "ui.menu.hunt",
            Command::Fence => "place_fence",
            _ => unreachable!(),
        };
        lang::t(k)
    }
}

//数据只引用稳定的操作标识，实际行为继续复用快捷键、教程与原生面板。
impl<'a> Item<'a> {
    pub fn from_widget(w: &'a sh_assets::ui::Widget) -> Self {
        use sh_assets::ui::Command as Op;
        use Command::{Panel, Menu, Tool};
        let command = w.command.map_or(Command::Extension, |key| match key {
            Op::Town => Panel(ManagementPanel::Town),
            Op::Citizens => Panel(ManagementPanel::Citizens),
            Op::Build => Panel(ManagementPanel::Build),
            Op::Place => Menu(StartSubMenu::Place),
            Op::Harvest => Menu(StartSubMenu::Harvest),
            Op::Zone => Menu(StartSubMenu::Zone),
            Op::Crafter => Menu(StartSubMenu::Crafter),
            Op::Fight => Menu(StartSubMenu::Fight),
            Op::Multiplayer => Panel(ManagementPanel::Multiplayer),
            Op::Bulletins => Menu(StartSubMenu::Bulletins),
            Op::Assignments => Menu(StartSubMenu::Assignments),
            Op::Furniture => Panel(ManagementPanel::Furniture),
            Op::Ladder => Tool(ToolMode::BuildLadder),
            Op::Fence => Command::Fence,
            Op::Loot => Tool(ToolMode::LootItem),
            Op::PackFurniture => Tool(ToolMode::PackFurniture),
            Op::Uproot => Tool(ToolMode::Uproot),
            Op::Cancel => Tool(ToolMode::Cancel),
            Op::Gather => Tool(ToolMode::Harvest),
            Op::MineTunnel => Tool(ToolMode::MineTunnel),
            Op::MineCustom => Tool(ToolMode::MineCustom),
            Op::Clear => Tool(ToolMode::ClearItem),
            Op::Forage => Tool(ToolMode::Forage),
            Op::LayGrass => Tool(ToolMode::LayGrass),
            Op::Hunt => Tool(ToolMode::Hunt),
            Op::Stockpile => Tool(ToolMode::Stockpile),
            Op::Farm => Tool(ToolMode::Farm),
            Op::Trapping => Tool(ToolMode::ZoneTrapping),
            Op::Pasture => Tool(ToolMode::ZonePasture),
            Op::Carpenter => Panel(ManagementPanel::Workshop(JobId::Carpenter)),
            Op::Weaver => Panel(ManagementPanel::Workshop(JobId::Weaver)),
            Op::Mason => Panel(ManagementPanel::Workshop(JobId::Mason)),
            Op::Blacksmith => Panel(ManagementPanel::Workshop(JobId::Blacksmith)),
            Op::Cook => Panel(ManagementPanel::Workshop(JobId::Cook)),
            Op::Potter => Panel(ManagementPanel::Workshop(JobId::Potter)),
            Op::Herbalist => Panel(ManagementPanel::Workshop(JobId::Herbalist)),
            Op::Engineer => Panel(ManagementPanel::Workshop(JobId::Engineer)),
            Op::Geomancer => Panel(ManagementPanel::Workshop(JobId::Geomancer)),
            Op::Alert => Command::Alert,
            Op::Red => Panel(ManagementPanel::Party(0)),
            Op::Blue => Panel(ManagementPanel::Party(1)),
            Op::Green => Panel(ManagementPanel::Party(2)),
            Op::Yellow => Panel(ManagementPanel::Party(3)),
        });
        let job = match command {
            Panel(ManagementPanel::Workshop(job)) => Some(job),
            Tool(ToolMode::Farm) => Some(JobId::Farmer),
            Tool(ToolMode::ZoneTrapping) => Some(JobId::Trapper),
            _ => None,
        };
        Self { widget: Some(w), image: &w.icon, command, key: "", job }
    }
}

//子菜单使用数据中的顺序，标题随当前语言变化。
pub(super) fn submenu(menu: StartSubMenu) -> (&'static str, &'static str) {
    match menu {
        StartSubMenu::Place => ("stonehearth:ui:menu:place", lang::tr("ui.menu.place")),
        StartSubMenu::Harvest => ("stonehearth:ui:menu:harvest", lang::tr("ui.menu.harvest_mine")),
        StartSubMenu::Zone => ("stonehearth:ui:menu:zone", lang::tr("ui.menu.zones")),
        StartSubMenu::Crafter => ("stonehearth:ui:menu:crafter", lang::tr("ui.menu.workshops")),
        StartSubMenu::Fight => ("stonehearth:ui:menu:fight", lang::tr("ui.menu.fight_defend")),
        StartSubMenu::Bulletins | StartSubMenu::Assignments => unreachable!(),
    }
}
