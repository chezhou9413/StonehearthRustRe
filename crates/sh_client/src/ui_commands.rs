use sh_assets::i18n as lang;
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
    Assignments,
}

//可以从底栏或键盘直接切换的管理窗口。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManagementPanel {
    Town,
    Compendium,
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
    LayGrass,
    Hunt,
    MineTunnel,
    MineCustom,
    BuildLadder,
    LootItem,
    PackFurniture,
    Uproot,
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
        let exit = lang::tr("ui.commands.right_click_exit_current_tool");
        Some(match self {
            Self::Select => return None,
            Self::PlaceCampBanner => (lang::tr("ui.commands.click_ground_place_camp_flag"), lang::tr("ui.commands.time_paused_until_settle_left")),
            Self::MoveCampProp(_) => (lang::tr("ui.commands.left_click_confirm_camp_location"), lang::tr("ui.commands.right_click_cancel")),
            Self::Harvest => (lang::tr("ui.commands.drag_over_resources_harvest"), exit),
            Self::Forage => (lang::tr("ui.commands.start_grass_drag_over_flat"), exit),
            Self::LayGrass => (lang::tr("ui.commands.grass_on_soil"), exit),
            Self::Hunt => (lang::tr("ui.menu.hunt"), lang::tr("ui.menu.hunt_hint")),
            Self::MineTunnel => (lang::tr("ui.commands.drag_mark_mining_area"), lang::tr("ui.commands.hold_ctrl_subtract_right_click")),
            Self::MineCustom => (
                lang::tr("ui.commands.drag_mark_mining_area"),
                lang::tr("ui.commands.shift_wheel_adjusts_width_alt"),
            ),
            Self::BuildLadder => (lang::tr("ui.commands.click_wall_set_top_ladder"), lang::tr("ui.commands.preview_ladder_ground_pointer_workers")),
            Self::LootItem => (lang::tr("ui.commands.drag_over_items_collect"), exit),
            Self::PackFurniture => (lang::tr("ui.commands.pack_furniture"), exit),
            Self::Uproot => (lang::tr("ui.commands.uproot"), exit),
            Self::ClearItem => (lang::tr("ui.commands.drag_over_objects_remove_permanently"), exit),
            Self::Stockpile => (lang::tr("ui.commands.drag_ground_create_stockpile"), exit),
            Self::Farm => (lang::tr("ui.commands.drag_ground_create_farm"), lang::tr("ui.commands.farmers_will_till_soil_sow")),
            Self::ZoneTrapping => (lang::tr("ui.commands.draw_trapping_ground_then_choose"), lang::tr("ui.commands.choose_flat_unzoned_grass_dirt")),
            Self::ZonePasture => (lang::tr("ui.commands.draw_pasture_then_choose_livestock"), lang::tr("ui.commands.choose_flat_unzoned_grass_dirt")),
            Self::PartyDefend => (lang::tr("ui.commands.click_ground_place_defense_flag"), lang::tr("ui.commands.party_will_gather_here_intercept")),
            Self::PartyAttack => (lang::tr("ui.commands.click_enemy_building_attack_click"), lang::tr("ui.commands.shift_click_building_clear_entire")),
            Self::PartyMove => (lang::tr("ui.commands.click_ground_place_rally_flag"), lang::tr("ui.commands.party_will_move_here_quickly")),
            Self::Teleport(_) => (lang::tr("ui.commands.rescue_click_nearby_walkable_ground"), lang::tr("ui.commands.up_blocks_along_each_axis")),
            Self::SignalPing => (lang::tr("ui.commands.click_map_send_signal"), lang::tr("ui.commands.all_players_see_colored_beacon")),
            Self::PlaceTemplate => (lang::tr("ui.commands.click_place_blueprint"), lang::tr("ui.commands.rotate_before_placing_select_blueprint")),
            Self::BuildCustomRoom => (lang::tr("ui.commands.drag_room_click_two_opposite"), lang::tr("ui.commands.enable_expansion_join_adjacent_rooms")),
            Self::BuildCustomWall => (lang::tr("ui.commands.drag_wall_click_endpoints"), exit),
            Self::BuildCustomFloor => (lang::tr("ui.commands.drag_add_floor_plan"), exit),
            Self::BuildBlocks => (lang::tr("ui.commands.drag_stack_custom_roof_wall"), lang::tr("ui.commands.use_toolbar_above_change_block")),
            Self::BuildRoad => (lang::tr("ui.commands.drag_pave_road_faster_travel"), exit),
            Self::BuildStairs => (lang::tr("ui.commands.click_ground_side_wall_place"), lang::tr("ui.commands.height_follows_wall_right_click")),
            Self::BuildRoof => (lang::tr("ui.commands.drag_above_building_create_adjustable"), exit),
            Self::BuildSplitWall => (lang::tr("ui.commands.click_straight_wall_split_post"), exit),
            Self::BuildPortal => (lang::tr("ui.commands.click_wall_fit_doors_windows"), exit),
            Self::BuildRemove => (lang::tr("ui.commands.click_remove_outlined_part_hold"), exit),
            Self::BuildEraser => (lang::tr("ui.commands.click_remove_block_drag_cut"), exit),
            Self::BuildPaint => (lang::tr("ui.commands.choose_brush_hold_left_mouse"), exit),
            Self::BuildEyedropper => (lang::tr("ui.commands.click_block_plan_sample_material"), exit),
            Self::BuildFixture => (lang::tr("ui.commands.click_ground_floor_wall_preview"), lang::tr("ui.commands.rotate_floor_furniture_needed_wall")),
            Self::PlaceFurniture => (lang::tr("ui.commands.click_floor_wall_place_item"), lang::tr("ui.commands.wall_items_face_outward_right")),
            Self::MoveFurniture(_) => (lang::tr("ui.commands.choose_destination_worker_will_fetch"), lang::tr("ui.commands.right_click_cancel")),
            Self::MovePlant(_) => (lang::tr("ui.commands.choose_open_ground_workers_will"), lang::tr("ui.commands.right_click_cancel")),
            Self::Cancel => (lang::tr("ui.commands.drag_over_orders_cancel"), exit),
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
            IngredientSource::Planter { id, pos } => {
                self.activate_tool(tool, ToolMode::Select);
                actions.focus_pos = Some(pos);
                actions.select_target = Some(SelectedTarget::Furniture(id));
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

    //按钮与快捷键从同一个摆放姿态开始搬迁。
    pub(crate) fn begin_move(&mut self, tool: &mut ToolMode, mode: ToolMode, uri: &str, yaw: f32) {
        self.activate_tool(tool, mode);
        self.selected_furniture_uri = Some(uri.to_owned());
        self.selected_furniture_source = None;
        self.placement_rot_steps = ((yaw / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4);
    }

    //切换指令时收起上一项的面板，结束它在地图上的操作。
    pub fn activate_tool(&mut self, tool: &mut ToolMode, mode: ToolMode) {
        self.custom_build.expanded_drawer = None;
        self.open_submenu = None;
        self.show_town_panel = false;
        self.compendium.open = false;
        self.show_citizens_panel = false;
        self.show_build_panel = false;
        self.show_furniture_panel = false;
        self.editing_fence = false;
        self.placing_fence = false;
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
            ManagementPanel::Compendium => self.compendium.open,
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
            ManagementPanel::Compendium => self.compendium.open = open,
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
