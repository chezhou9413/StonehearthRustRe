use sh_assets::i18n as lang;
use super::RunningState;
use crate::audio::SfxKind;
use crate::settings::hotkeys::{BUILD, GLOBAL, BuildKey, Command, combination};
use crate::stress_bench::StressBenchPhase;
use crate::ui::{ManagementPanel, ScreenState, StartSubMenu, ToolMode, UiState};
use sh_assets::AssetDatabase;
use winit::keyboard::KeyCode;

//键盘、菜单与鼠标使用同一套工具和播放状态。
impl RunningState {
    //文本编辑和下拉框优先使用 Esc，其余局内退回操作只交给一层处理。
    pub(super) fn handles_escape(&self) -> bool {
        if self.screen != ScreenState::InGame
            || self.popup_open()
            || self.ui_state.show_save_panel
            || self.ui_state.show_mp_menu
            || self.ui_state.trade_target_player.is_some()
            || self.egui_ctx.memory(|m| m.top_modal_layer().is_some())
        {
            return false;
        }
        let focused = self.egui_ctx.memory(|m| m.focused());
        !focused.is_some_and(|id| egui::TextEdit::load_state(&self.egui_ctx, id).is_some())
    }

    //按工具、面板、选择、系统菜单的层次退回。
    pub(super) fn dismiss_top_layer(&mut self) {
        if self.ui_state.mod_picker.take().is_some() { return; }
        if self.draft_drag.is_some() {
            self.clear_marquee();
            self.audio.play_ui(SfxKind::UiCancel);
            return;
        }
        let ui = &mut self.ui_state;
        let sound = if self.stress_bench.phase == StressBenchPhase::ReportOpen {
            self.stress_bench.phase = StressBenchPhase::FreeRoam;
            self.world.paused = false;
            SfxKind::UiMenuClose
        } else if ui.quit_request.take().is_some() {
            ui.quit_saving = false;
            SfxKind::UiMenuClose
        } else if ui.show_mods_panel {
            ui.show_mods_panel = false;
            ui.mod_draft_config = None;
            ui.mod_reload_error = None;
            SfxKind::UiMenuClose
        } else if ui.show_profiler {
            ui.show_profiler = false;
            SfxKind::UiMenuClose
        } else if ui.show_dev_log {
            ui.show_dev_log = false;
            SfxKind::UiMenuClose
        } else if ui.mod_panel_open {
            ui.mod_panel_open = false;
            SfxKind::UiMenuClose
        } else if ui.show_dev_actions {
            ui.show_dev_actions = false;
            SfxKind::UiMenuClose
        } else if ui.show_dev_inspector {
            ui.show_dev_inspector = false;
            SfxKind::UiMenuClose
        } else if ui.show_clock_popup {
            ui.show_clock_popup = false;
            SfxKind::UiMenuClose
        } else if ui.show_settings_panel {
            ui.show_settings_panel = false;
            ui.settings_draft = None;
            sh_assets::i18n::set_language(&self.settings.language);
            self.audio.apply_settings(&self.settings);
            SfxKind::UiMenuClose
        } else if ui.show_esc_menu {
            ui.show_esc_menu = false;
            SfxKind::UiMenuClose
        } else if ui.bed_picker_open_for.take().is_some() {
            SfxKind::UiMenuClose
        } else if ui.promotion_citizen_id.take().is_some() {
            ui.promotion_stamp_anim = None;
            SfxKind::BulletinPageDown
        } else if ui.character_sheet_citizen_id.take().is_some() || ui.show_crop_palette_for.take().is_some() {
            SfxKind::UiMenuClose
        } else if let Some(drawer) = ui.custom_build.expanded_drawer.take() {
            drawer.sound()
        } else if self.tool != ToolMode::Select && self.tool != ToolMode::PlaceCampBanner {
            self.cancel_map_tool();
            return;
        } else if ui.show_build_panel && let Some(drawer) = ui.custom_build.drawers.pop() {
            drawer.sound()
        } else if ui.open_submenu.take().is_some() || close_front_window(&self.egui_ctx, ui) {
            SfxKind::UiMenuClose
        } else if ui.show_build_panel {
            ui.show_build_panel = false;
            SfxKind::UiMenuClose
        } else if self.selected.take().is_some() {
            SfxKind::UiClick
        } else {
            ui.show_esc_menu = true;
            self.reset_world_input();
            SfxKind::UiMenuOpen
        };
        self.audio.play_ui(sound);
    }

    //吸管是临时工具，取消时回到取色前的操作。
    pub(super) fn cancel_map_tool(&mut self) {
        self.clear_marquee();
        if self.tool.is_building_draft_tool() && self.tool != ToolMode::BuildEyedropper {
            self.ui_state.custom_build.close_drawer(crate::ui_build::BuildDrawer::Materials);
        }
        if self.tool == ToolMode::PlaceFurniture {
            self.ui_state.selected_furniture_source = None;
            self.ui_state.placement_notice = None;
        }
        self.tool = if self.tool == ToolMode::BuildEyedropper {
            self.ui_state.custom_build.before_eyedropper
        } else { ToolMode::Select };
        self.ui_state.open_submenu = None;
        self.audio.play_ui(SfxKind::UiCancel);
    }

    //暂停不改变倍率，任一正数档位会恢复模拟。
    pub(super) fn set_playback_speed(&mut self, speed: f32) {
        let was_paused = self.world.paused;
        let paused = speed == 0.0;
        let next_scale = if paused { self.world.time_scale } else { speed };
        super::dispatch_player_command(
            self,
            sh_sim::PlayerCommand::SetGameSpeed {
                paused,
                time_scale: next_scale,
            },
        );
        if paused {
            if !was_paused {
                self.audio.play_ui(SfxKind::UiPause);
            }
        } else {
            self.audio.play_ui(if was_paused {
                SfxKind::UiResume
            } else {
                SfxKind::UiClick
            });
        }
    }

    //通过快捷键或工具栏切换同一个城镇警戒状态（警戒音效由模拟事件统一播报，避免双响）。
    pub(super) fn toggle_town_alert(&mut self) {
        super::dispatch_player_command(self, sh_sim::PlayerCommand::ToggleTownAlert);
    }

    //快捷键的菜单状态、地图工具和声音与工具栏一致。
    fn command_menu(&mut self, menu: StartSubMenu) {
        self.clear_marquee();
        let opened = self.ui_state.toggle_command_menu(menu, &mut self.tool);
        if opened {
            self.world_input_rect = egui::Rect::NOTHING;
        }
        let sfx = match (menu, opened) {
            (StartSubMenu::Bulletins, true) => SfxKind::BulletinPopup,
            (StartSubMenu::Bulletins, false) => SfxKind::BulletinPageUp,
            (StartSubMenu::Fight, true) => SfxKind::DefendOpen,
            (StartSubMenu::Fight, false) => SfxKind::DefendClose,
            (_, true) => SfxKind::UiMenuOpen,
            (_, false) => SfxKind::UiMenuClose,
        };
        self.audio.play_ui(sfx);
    }

    //打开管理面板时结束正在绘制的选区。
    fn management_panel(&mut self, panel: ManagementPanel) {
        self.clear_marquee();
        let opened = self.ui_state.toggle_management(panel, &mut self.tool);
        if opened {
            self.world_input_rect = egui::Rect::NOTHING;
        }
        self.audio.play_ui(if opened {
            SfxKind::UiMenuOpen
        } else {
            SfxKind::UiMenuClose
        });
    }

    //从键盘选取地图指令。
    fn map_tool(&mut self, mode: ToolMode) {
        self.clear_marquee();
        self.ui_state.activate_tool(&mut self.tool, mode);
        self.audio.play_ui(SfxKind::UiSubmenuSelect);
    }

    //同一组合键在不同工具下可以有不同含义，当前显示的参数栏优先。
    fn custom_shortcut(&mut self, code: KeyCode, assets: &AssetDatabase) -> bool {
        let Some(combo) = combination(code, self.modifiers) else { return false };
        let designing = self.ui_state.designing(self.tool);
        let selected_prop = if self.tool == ToolMode::Select && !designing
            && let Some(crate::ui::SelectedTarget::CampProp(id)) = self.selected {
            Some(id)
        } else { None };
        let placing = selected_prop.is_some() || matches!(self.tool, ToolMode::PlaceFurniture | ToolMode::MoveFurniture(_)
            | ToolMode::MovePlant(_) | ToolMode::PlaceCampBanner | ToolMode::MoveCampProp(_));
        if designing || placing {
            let mut best = None;
            for &row in BUILD {
                if !self.settings.matches_key(row, &combo) { continue; }
                let Command::Designer(key) = row.3 else { continue };
                if !designing && !matches!(key, BuildKey::Rotate(_)) { continue; }
                let draft = &self.ui_state.active_draft;
                let editing = self.ui_state.editing_draft(self.tool, self.selected);
                let selection = editing && self.tool == ToolMode::Select;
                let priority = match key {
                    BuildKey::Rotate(_) => {
                        if !(placing || matches!(self.tool, ToolMode::PlaceTemplate | ToolMode::BuildPortal
                            | ToolMode::BuildFixture | ToolMode::BuildStairs) || selection && draft.selection_count() > 0)
                        { continue; }
                        2
                    }
                    BuildKey::Foundation(_) => {
                        if self.tool != ToolMode::PlaceTemplate
                            || !self.template_preview.as_ref().is_some_and(|p| p.has_foundation()) { continue; }
                        2
                    }
                    BuildKey::Slope(_) | BuildKey::DropWalls => {
                        if self.tool != ToolMode::BuildRoof && !(selection && draft.selected_roof().is_some()) { continue; }
                        2
                    }
                    BuildKey::Blocks(_) | BuildKey::CycleWall => {
                        if self.tool != ToolMode::BuildBlocks && !(selection && draft.selected_blocks().is_some()) { continue; }
                        2
                    }
                    BuildKey::Remove if self.tool != ToolMode::BuildRemove && (!editing || draft.is_empty()) => continue,
                    BuildKey::Level(_) if !editing => continue,
                    _ => 1,
                };
                if best.is_none_or(|(rank, _)| priority > rank) { best = Some((priority, key)); }
            }
            if let Some((_, key)) = best {
                match key {
                    BuildKey::Rotate(step) => {
                        if let Some(id) = selected_prop { self.rotate_camp_prop(id, step); }
                        else { self.rotate_building(step, assets); }
                    }
                    BuildKey::Foundation(sunk) => {
                        self.ui_state.template_sunk = Some(sunk);
                        self.audio.play_ui(SfxKind::BuildRotate);
                    }
                    _ => {
                        if !matches!(key, BuildKey::Fixtures(_) | BuildKey::Templates) { self.clear_marquee(); }
                        self.ui_state.custom_build.shortcut = Some(key);
                    }
                }
                return true;
            }
        }
        if self.tool == ToolMode::PlaceCampBanner { return false; }
        let Some(row) = GLOBAL.iter().find(|&&r| self.settings.matches_key(r, &combo)) else { return false };
        match row.3 {
            Command::Panel(panel) => self.management_panel(panel),
            Command::Map(mode) => self.map_tool(mode),
            Command::Alert => self.toggle_town_alert(),
            Command::Walk => self.enter_walk(),
            Command::Designer(_) => unreachable!(),
        }
        true
    }

    //只在实际按下时分发指令，文字输入、系统组合键和键盘连发均不触发。
    pub(super) fn press_game_key(&mut self, code: KeyCode, consumed: bool, assets: &AssetDatabase) {
        use KeyCode::*;
        if consumed || !self.world_input_enabled() || self.popup_open() || self.egui_ctx.wants_keyboard_input() {
            return;
        }
        if let Some(picker) = &mut self.ui_state.mod_picker {
            if code == Backspace { picker.undo(); return; }
            if matches!(code, Enter | NumpadEnter) {
                if picker.can_finish() {
                    let cmd = self.ui_state.mod_picker.take().unwrap().finish();
                    super::dispatch_player_command(self, cmd);
                }
                return;
            }
        }
        //落营时只处理旋转、镜头和聊天，避免管理快捷键抢走营旗工具。
        if self.custom_shortcut(code, assets) { return; }
        if self.tool == ToolMode::PlaceCampBanner {
            self.keys_down.insert(code);
            if !matches!(code, Home | KeyG | Equal | NumpadAdd | Minus | NumpadSubtract | Enter | NumpadEnter) { return; }
        }
        if self.modifiers.control_key() && !self.modifiers.alt_key() && !self.modifiers.super_key()
            && !self.modifiers.shift_key() && matches!(code, BracketLeft | BracketRight)
        {
            self.ui_state.vision.change_height(code == BracketRight, true, self.world.terrain.size_y());
            self.audio.play_ui(SfxKind::UiSmallClick);
            return;
        }
        if self.modifiers.control_key()
            && !self.modifiers.alt_key()
            && !self.modifiers.super_key()
            && self.ui_state.editing_draft(self.tool, self.selected)
        {
            if code == KeyZ {
                if self.ui_state.active_draft.undo() {
                    self.audio.play_ui(SfxKind::BuildHistory);
                }
                return;
            }
            if code == KeyY {
                if self.ui_state.active_draft.redo() {
                    self.audio.play_ui(SfxKind::BuildHistory);
                }
                return;
            }
        }
        if self.modifiers.control_key() || self.modifiers.alt_key() || self.modifiers.super_key() {
            return;
        }
        if self.ui_state.editing_draft(self.tool, self.selected) && self.tool == ToolMode::Select
            && !self.ui_state.active_draft.selected_fixtures.is_empty()
            && code == Delete
        {
            self.clear_marquee();
            let draft = &mut self.ui_state.active_draft;
            let result = if draft.mixed_fixture_selection() {
                Err(lang::tr("client.app.could_close_temporary_folder_s"))
            } else {
                draft.remove_selected_fixtures(&self.world.resources).map(|_| SfxKind::BuildErase)
            };
            match result {
                Ok(sound) => self.audio.play_ui(sound),
                Err(reason) => {
                    draft.feedback = Some(reason.into());
                    self.audio.play_ui(SfxKind::BuildError);
                }
            }
            return;
        }
        if code == Space {
            if self.pointer_in_world() {
                self.clear_marquee();
                self.keys_down.insert(code);
            }
            return;
        }
        self.keys_down.insert(code);
        match (code, self.modifiers.shift_key()) {
            (Digit7 | Digit8 | Digit9 | Digit0, false) if self.ui_state.mod_picker.is_none()
                && !self.ui_state.editing_draft(self.tool, self.selected) => {
                let party = match code { Digit7 => 0, Digit8 => 1, Digit9 => 2, _ => 3 };
                self.map_tool(ToolMode::Select);
                self.ui_state.selected_party_idx = party;
                self.ui_state.ordering_citizen = None;
                self.selected = Some(crate::ui::SelectedTarget::Party(party));
            }
            (Digit1, true) => self.command_menu(StartSubMenu::Bulletins),
            (KeyH, true) => self.command_menu(StartSubMenu::Harvest),
            (KeyL, true) => self.map_tool(ToolMode::LootItem),
            (KeyZ, false) => self.command_menu(StartSubMenu::Zone),
            (KeyN, false) => self.map_tool(ToolMode::MineCustom),
            (KeyL, false) => self.map_tool(ToolMode::BuildLadder),
            (KeyK, false) => self.map_tool(ToolMode::Place),
            (KeyF, false) if self.world.job_staff_stats(self.world.viewer, sh_sim::JobId::Farmer).0 > 0 => self.map_tool(ToolMode::Farm),
            (KeyT, false) if self.world.job_staff_stats(self.world.viewer, sh_sim::JobId::Trapper).0 > 0 => self.map_tool(ToolMode::ZoneTrapping),
            (KeyV, false) => self.ui_state.vision.cycle_buildings(),
            (KeyX, false) => self.ui_state.vision.toggle_underground(None),
            (Backslash, false) => self.ui_state.vision.toggle_slice(self.world.terrain.size_y()),
            (KeyG | Home, false) => self.camera.reset(self.world.camp_center),
            (Equal | NumpadAdd, _) => self.camera.zoom(1.0),
            (Minus | NumpadSubtract, false) => self.camera.zoom(-1.0),
            (BracketLeft | BracketRight, false) if self.tool == ToolMode::MineCustom => {
                let step = if code == BracketLeft { -1 } else { 1 };
                self.ui_state.mine_custom_depth =
                    (self.ui_state.mine_custom_depth + step).clamp(1, 8);
                self.audio.play_ui(SfxKind::UiSmallClick);
            }
            (BracketLeft | BracketRight, false) => {
                self.ui_state.vision.change_height(code == BracketRight,false,self.world.terrain.size_y());
                self.audio.play_ui(SfxKind::UiSmallClick);
            }
            (Digit1, false) => self.set_playback_speed(0.0),
            (Digit2, false) => self.set_playback_speed(1.0),
            (Digit3, false) => self.set_playback_speed(2.0),
            (Digit4, false) => self.set_playback_speed(4.0),
            (Enter | NumpadEnter, false) if self.world.players.len() > 1 || self.host_server.is_some() || self.remote_client.is_some() => {
                self.ui_state.show_chat_window = !self.ui_state.show_chat_window;
                self.audio.play_ui(SfxKind::UiClick);
            }
            _ => {}
        }
    }
}

//叠放的管理窗口按画面前后顺序响应 Esc，聊天框保留自己的输入焦点。
fn close_front_window(ctx: &egui::Context, state: &mut UiState) -> bool {
    let top = ctx.memory(|m| m.layer_ids()
        .filter(|layer| layer.order == egui::Order::Middle && m.areas().visible_last_frame(layer))
        .last());
    let Some(layer) = top else { return false };
    for (id, open) in [
        ("stonehearth_team_workshop", &mut state.show_workshop_panel),
        ("stonehearth_citizens_manager", &mut state.show_citizens_panel),
        ("stonehearth_town_overview", &mut state.show_town_panel),
        ("stonehearth_reembark", &mut state.crew_picker.open),
        ("stonehearth_furniture_catalog", &mut state.show_furniture_panel),
        ("sh_party_editor", &mut state.show_party_editor),
        ("sh_dev_log_window", &mut state.show_dev_log),
        ("sh_profiler", &mut state.show_profiler),
        ("sh_dev_actions_palette", &mut state.show_dev_actions),
        ("sh_dev_inspector", &mut state.show_dev_inspector),
        ("sh_native_panel", &mut state.mod_panel_open),
        ("sh_immigration_dialog", &mut state.show_immigration_dialog),
        ("sh_city_tier_dialog", &mut state.show_city_tier_dialog),
    ] {
        if layer.id == egui::Id::new(id) {
            return std::mem::take(open);
        }
    }
    if layer.id == egui::Id::new("sh_shop_dialog") {
        return state.active_shop_trader_id.take().is_some();
    }
    if layer.id == egui::Id::new("sh_generic_bulletin_dialog") || layer.id == egui::Id::new("sh_rpg_story_dialog") {
        return state.active_bulletin_id.take().is_some();
    }
    if layer.id == egui::Id::new("sh_active_quest_dialog") {
        return state.active_quest_id.take().is_some();
    }
    if layer.id == egui::Id::new("sh_city_tier_success") {
        return state.town_tier_success_tier.take().is_some();
    }
    false
}
