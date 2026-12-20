use sh_sim::JobId;

use crate::ui::{SelectedTarget, UiActions, UiState};

impl UiActions {
    //设计器、选中框和引导卡都由房主处理已开工建筑的暂停和恢复。
    pub(crate) fn toggle_construction(&mut self, site_id: u32) {
        self.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
            furniture_id: site_id, op: 8, cell: [0; 3], yaw: 0.0, target_id: 0,
        });
        self.clicked_ui = true;
    }
}

//底栏可以展开的指令分类。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartSubMenu {
    Harvest,
    Zone,
    Place,
    Crafter,
    Fight,
    Bulletins,
}

//可以从底栏或键盘直接切换的管理窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementPanel {
    Town,
    Citizens,
    Build,
    Furniture,
    Workshop(JobId),
    Multiplayer,
    Party(u8),
}

//当前由地图接收的工具指令。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToolMode {
    Select,
    PlaceCampBanner,
    MoveCampProp(u32),
    Harvest,
    Forage,
    MineTunnel,
    MineCustom,
    BuildLadder,
    LootItem,
    ClearItem,
    Stockpile,
    Farm,
    ZoneTrapping,
    ZonePasture,
    PartyDefend,
    PartyAttack,
    PartyMove,
    Teleport(u32),
    SignalPing,
    PlaceTemplate,
    BuildCustomRoom,
    BuildCustomWall,
    BuildCustomFloor,
    BuildBlocks,
    BuildRoad,
    BuildStairs,
    BuildRoof,
    BuildSplitWall,
    BuildPortal,
    BuildRemove,
    BuildEraser,
    BuildPaint,
    BuildEyedropper,
    BuildFixture,
    PlaceFurniture,
    MoveFurniture(u32),
    MovePlant(u32),
    Place,
    Cancel,
}

impl ToolMode {
    pub fn is_building_draft_tool(self) -> bool {
        matches!(
            self,
            Self::BuildCustomRoom
                | Self::BuildCustomWall
                | Self::BuildCustomFloor
                | Self::BuildBlocks
                | Self::BuildRoad
                | Self::BuildStairs
                | Self::BuildRoof
                | Self::BuildSplitWall
                | Self::BuildPortal
                | Self::BuildRemove
                | Self::BuildEraser
                | Self::BuildPaint
                | Self::BuildEyedropper
                | Self::BuildFixture
        )
    }

    //标题和操作说明对应地图命令激活时的 tip_popup。
    pub fn tip(self) -> Option<(&'static str, &'static str)> {
        let exit = "右键退出当前工具";
        Some(match self {
            Self::Select => return None,
            Self::PlaceCampBanner => ("点击地面安置开拓营地与旗帜", "正式扎营前世界处于暂停，选好位置左键落营"),
            Self::MoveCampProp(_) => ("左键确认营地设施位置和朝向", "右键取消"),
            Self::Harvest => ("拖选要采集的资源", exit),
            Self::Forage => ("从草地开始，框选有野生动植物的平地觅食", exit),
            Self::MineTunnel => ("拖选挖掘范围", "按住 Ctrl 可减去范围，右键退出"),
            Self::MineCustom => (
                "拖选挖掘范围",
                "Shift + 滚轮调节宽度，Alt + 滚轮调节深度\n按住 Ctrl 可减去范围，右键退出",
            ),
            Self::BuildLadder => ("点击墙面指定梯顶", "预览从地面到指针的梯段，工人到场搭建，右键退出"),
            Self::LootItem => ("拖选要拾取的物资", exit),
            Self::ClearItem => ("拖选要永久清除的物件", exit),
            Self::Stockpile => ("拖选地面划定仓储区", exit),
            Self::Farm => ("拖选地面划定农田", "农夫会在这里翻土、播种"),
            Self::ZoneTrapping => ("划定狩猎区后选择捕猎目标", "选择平坦且未划区的草地或泥土，每边 10 至 50 格"),
            Self::ZonePasture => ("划定牧场后选择畜种", "选择平坦且未划区的草地或泥土，每边 10 至 50 格"),
            Self::PartyDefend => ("点击地面插下战斗小队驻防旗", "选中小队将集结驻守此地并拦截周边敌人，右键退出"),
            Self::PartyAttack => ("点击敌人或建筑锁定攻击，点击地面沿途迎敌", "Shift + 左键建筑清剿整营，右键退出选点"),
            Self::PartyMove => ("点击地面插下战斗小队行军旗", "选中小队将无视沿途干扰迅速集结至此，右键退出"),
            Self::Teleport(_) => ("紧急解困 · 点击附近可站立的地面", "横纵各限 20 格，每名居民每天一次，右键取消"),
            Self::SignalPing => ("点击地图发送联机信号光柱", "全房玩家可见 5 秒彩色提示光柱"),
            Self::PlaceTemplate => ("点击落下房屋蓝图", "放置前可旋转，选中蓝图后确认开工"),
            Self::BuildCustomRoom => ("拖出房间或依次点两个对角", "勾选扩建可合并邻室，PageUp/Down 切层"),
            Self::BuildCustomWall => ("直接拖墙或依次点击墙的两端", exit),
            Self::BuildCustomFloor => ("拖选地板范围合入草图", exit),
            Self::BuildBlocks => ("拖选堆叠自由方块/屋顶块/墙体块", "上方上下文条可切换方块类别与高度，右键退出"),
            Self::BuildRoad => ("拖选道路范围铺设加速路面", exit),
            Self::BuildStairs => ("点地面或墙侧放置楼梯", "墙侧自动定高，右键退出"),
            Self::BuildRoof => ("拖选建筑上方生成参数化屋顶", exit),
            Self::BuildSplitWall => ("点选房间直墙增加分段柱，再用指针拖动其中一段", exit),
            Self::BuildPortal => ("点击墙面开孔安放门窗，允许落地的配件也可放在楼板上", exit),
            Self::BuildRemove => ("点击移除红色轮廓标出的构件或配件，按住 Shift 连同支撑的上层一起移除", exit),
            Self::BuildEraser => ("单击挖去一格，拖动在墙面、楼板或屋面开孔", exit),
            Self::BuildPaint => ("选好画刷，按住左键划过要重新上色的方块", exit),
            Self::BuildEyedropper => ("点击草图体素吸取对应材质画刷", exit),
            Self::BuildFixture => ("点击地面、楼板或墙面预放配件", "地面家具可旋转，壁挂物自动朝外，右键退出"),
            Self::PlaceFurniture => ("点击楼板或墙面放置物品", "壁挂物自动朝外，右键退出"),
            Self::MoveFurniture(_) => ("点选搬迁位置，工人会前往取件", "右键取消"),
            Self::MovePlant(_) => ("点选空地，工人会收起原株并移栽", "右键取消"),
            Self::Place => ("点击放置石块", exit),
            Self::Cancel => ("拖选要取消的指令", exit),
        })
    }
}

impl UiState {
    //暂时退出设计器时保留未提交草图，只有重新打开后才显示和编辑。
    pub fn designing(&self, tool: ToolMode) -> bool {
        self.show_build_panel || tool.is_building_draft_tool() || tool == ToolMode::PlaceTemplate
    }

    //未应用的改图优先于原址的旧方案。
    pub(crate) fn revising_site(&self, id: u32) -> bool {
        self.site_edit.as_ref().is_some_and(|edit| edit.id == id)
    }

    //草图只在当前编辑它时绘制和响应输入，放置模板或管理工地时原样保留。
    pub(crate) fn editing_draft(&self, tool: ToolMode, selected: Option<SelectedTarget>) -> bool {
        self.designing(tool) && tool != ToolMode::PlaceTemplate
            && !(tool == ToolMode::Select && matches!(selected, Some(SelectedTarget::Building(_))))
    }

    //农田只定位到已有田格，不改变选种、休耕或农夫任务。
    pub(crate) fn focus_ingredient(&mut self, world: &sh_sim::GameWorld, source: sh_sim::farming::IngredientSource,
                                   tool: &mut ToolMode, actions: &mut crate::ui::UiActions) {
        use sh_sim::farming::IngredientSource;
        match source {
            IngredientSource::Harvest(id) => {
                if let Some(node) = world.harvest_node(id) { self.focus_harvest(node, tool, actions); }
            }
            IngredientSource::Transplant(id) => {
                let Some(node) = world.harvest_node(id) else { return; };
                self.activate_tool(tool, ToolMode::Select);
                actions.focus_pos = Some(node.pos);
                actions.select_target = Some(SelectedTarget::HarvestNode(id));
                actions.submenu_select = true;
                actions.clicked_ui = true;
            }
            IngredientSource::Field { zone_id, pos } => {
                self.activate_tool(tool, ToolMode::Select);
                actions.focus_pos = Some(pos);
                actions.select_target = Some(SelectedTarget::FarmZone(zone_id));
                actions.submenu_select = true;
                actions.clicked_ui = true;
            }
        }
    }

    //新资源允许接着框选，已有采集任务只查看进度，不重复下单。
    pub(crate) fn focus_harvest(&mut self, node: &sh_sim::HarvestNode, tool: &mut ToolMode, actions: &mut crate::ui::UiActions) {
        self.activate_tool(tool, if node.harvest_owner.is_some() { ToolMode::Select } else { ToolMode::Harvest });
        actions.focus_pos = Some(node.pos);
        actions.select_target = Some(SelectedTarget::HarvestNode(node.id));
        actions.submenu_select = true;
        actions.clicked_ui = true;
    }

    //切换指令时收起上一项的面板，结束它在地图上的操作。
    pub fn activate_tool(&mut self, tool: &mut ToolMode, mode: ToolMode) {
        self.custom_build.expanded_drawer = None;
        self.open_submenu = None;
        self.show_town_panel = false;
        self.show_citizens_panel = false;
        self.show_build_panel = false;
        self.show_furniture_panel = false;
        self.placement_notice = None;
        self.show_workshop_panel = false;
        self.show_mp_menu = false;
        self.show_party_editor = false;
        self.show_crop_palette_for = None;
        self.animal_palette = false;
        self.animal_change = None;
        self.pet_window = None;
        self.show_mods_panel = false;
        *tool = mode;
    }

    //展开对应指令分类，再次选择同一分类时收起。
    pub fn toggle_command_menu(&mut self, menu: StartSubMenu, tool: &mut ToolMode) -> bool {
        let open = self.open_submenu != Some(menu);
        self.activate_tool(tool, ToolMode::Select);
        self.open_submenu = open.then_some(menu);
        open
    }

    //鼠标和快捷键共用管理窗口的切换与工具退出规则。
    pub fn toggle_management(&mut self, panel: ManagementPanel, tool: &mut ToolMode) -> bool {
        let open = !match panel {
            ManagementPanel::Town => self.show_town_panel,
            ManagementPanel::Citizens => self.show_citizens_panel,
            ManagementPanel::Build => self.show_build_panel,
            ManagementPanel::Furniture => self.show_furniture_panel,
            ManagementPanel::Workshop(job) => self.show_workshop_panel && self.workshop_job == job,
            ManagementPanel::Multiplayer => self.show_mp_menu,
            ManagementPanel::Party(idx) => self.show_party_editor && self.selected_party_idx == idx,
        };
        self.activate_tool(tool, ToolMode::Select);
        match panel {
            ManagementPanel::Town => {
                self.show_town_panel = open;
                self.journal_day = None;
            }
            ManagementPanel::Citizens => self.show_citizens_panel = open,
            ManagementPanel::Build => {
                self.show_build_panel = open;
                if open && self.active_draft.is_empty() {
                    self.custom_build.drawers.clear();
                }
            }
            ManagementPanel::Furniture => {
                self.show_furniture_panel = open;
                if open { self.furniture_search.clear(); }
            }
            ManagementPanel::Multiplayer => self.show_mp_menu = open,
            ManagementPanel::Party(idx) => {
                self.selected_party_idx = idx;
                self.show_party_editor = open;
            }
            ManagementPanel::Workshop(job) => {
                if open && self.workshop_job != job {
                    self.open_workshop(job, None);
                }
                self.show_workshop_panel = open;
            }
        }
        open
    }
}
