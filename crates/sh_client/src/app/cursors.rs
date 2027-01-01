use sh_assets::i18n as lang;
use std::collections::HashMap;

use glam::IVec3;
use sh_assets::AssetDatabase;
use winit::event_loop::ActiveEventLoop;
use crate::settings::hotkeys::{Hold, held};
use winit::window::CustomCursor;

use super::{RunningState, pick_world_target};
use crate::ui::{ScreenState, SelectedTarget, ToolMode};

//保留 CUR 中的热点和透明掩码，以系统光标延迟跟随鼠标。
pub(super) struct GameCursors {
    cursors: HashMap<&'static str, CustomCursor>,
    current: Option<(&'static str, egui::CursorIcon)>,
}

impl GameCursors {
    //通过与实体素材相同的虚拟路径读取当前客户端用到的光标。
    pub(super) fn load(
        event_loop: &ActiveEventLoop,
        assets: &AssetDatabase,
    ) -> Result<Self, String> {
        let mut cursors = HashMap::new();
        for key in [
            "ui_arrow",
            "ui_hand",
            "default",
            "hover",
            "over_selection",
            "attack_cursor",
            "mine",
            "invalid",
            "harvest",
            "terrain",
            "clear",
            "loot",
            "cancel",
            "zone_farm",
            "zone_pasture",
            "zone_stockpile",
            "zone_trapping_grounds",
            "ladder",
            "place_template",
            "room",
            "wall",
            "split_wall",
            "building_clear",
            "roof",
            "road",
            "stair",
            "cut_hole",
            "paint",
            "create_floor",
            "decor",
            "block",
            "camera_pan",
        ] {
            let path = match key {
                "ui_arrow" => "stonehearth/ui/root/css/images/cursors/arrow.cur".to_owned(),
                "ui_hand" => "stonehearth/ui/root/css/images/cursors/Finalhand.cur".to_owned(),
                name => format!("stonehearth/data/cursors/{name}.cur"),
            };
            let bytes = assets.read_media(&path)
                .map_err(|err| lang::trf("client.app.read_cursor_failed", &[format_args!("{path}"), format_args!("{err}")]))?;
            if bytes.len() < 22 || bytes[..6] != [0, 0, 2, 0, 1, 0] {
                return Err(lang::trf("client.app.cursor_invalid_cur_directory", &[format_args!("{path}")]));
            }
            let x = u16::from_le_bytes([bytes[10], bytes[11]]);
            let y = u16::from_le_bytes([bytes[12], bytes[13]]);
            let img = image::load_from_memory_with_format(&bytes, image::ImageFormat::Ico)
                .map_err(|err| lang::trf("client.app.decoding_cursor_failed", &[format_args!("{path}"), format_args!("{err}")]))?
                .into_rgba8();
            let (w, h) = img.dimensions();
            let source = CustomCursor::from_rgba(img.into_raw(), w as u16, h as u16, x, y)
                .map_err(|err| lang::trf("client.app.create_cursor_failed", &[format_args!("{path}"), format_args!("{err}")]))?;
            cursors.insert(key, event_loop.create_custom_cursor(source));
        }
        Ok(Self {
            cursors,
            current: None,
        })
    }
}

impl RunningState {
    //只覆盖箭头、指向手和地图工具光标，文本编辑及窗口拉伸仍由窗口后端处理。
    pub(super) fn update_cursor_shape(
        &mut self,
        assets: &AssetDatabase,
        icon: egui::CursorIcon,
        over_handle: bool,
        fixture_valid: bool,
    ) -> (Option<SelectedTarget>, Option<super::draft_drag::DraftHit>) {
        use super::draft_drag::DraftHit;
        let in_world = self.screen == ScreenState::InGame && self.pointer_in_world();
        let picking = in_world && !over_handle && self.draft_drag.is_none()
            && matches!(self.tool, ToolMode::Select | ToolMode::PartyAttack)
            && !self.right_dragging
            && !self.middle_dragging
            && !held(&self.keys_down, Hold::Drag);
        //草图挡住其后的场景实体，光标与占地框沿用同一次射线拾取。
        let draft_hit = if picking && self.ui_state.editing_draft(self.tool, self.selected) {
            self.cursor_ray().and_then(|ray| self.pick_draft(ray))
        } else { None };
        let hovered = if picking && draft_hit.is_none() {
            self.cursor_ray().and_then(|(origin, dir)| {
                if self.tool == ToolMode::PartyAttack {
                    return self.aim_attack(assets, origin, dir);
                }
                pick_world_target(self, assets, origin, dir, self.hover_hit)
            })
        } else {
            None
        };
        let key = if self.last_cursor.is_none() {
            None
        } else if let Some(target) = draft_hit {
            let draft = &self.ui_state.active_draft;
            let selected = match target {
                DraftHit::Fixture(i) => draft.selected_fixtures.contains(&i),
                DraftHit::Voxel(hit) => draft.selected_voxel(hit.cell, draft.voxels[&hit.cell].structure),
            };
            Some(if selected { "over_selection" } else { "hover" })
        } else if in_world {
            Some(self.map_cursor(hovered, fixture_valid))
        } else {
            match icon {
                egui::CursorIcon::Default => Some("ui_arrow"),
                egui::CursorIcon::PointingHand => Some("ui_hand"),
                _ => None,
            }
        };
        if let Some(key) = key
            && self.game_cursors.current != Some((key, icon))
        {
            self.window
                .set_cursor(self.game_cursors.cursors[key].clone());
        }
        self.game_cursors.current = key.map(|key| (key, icon));
        (hovered, draft_hit)
    }

    //使用工具自身的地表判定，地图拾取热点与点击提交的位置一致。
    fn map_cursor(&self, hovered: Option<SelectedTarget>, fixture_valid: bool) -> &'static str {
        if self.middle_dragging || held(&self.keys_down, Hold::Drag) {
            return "camera_pan";
        }
        if matches!(hovered, Some(SelectedTarget::EnemyCampPiece(..)))
            && (self.tool == ToolMode::PartyAttack || self.combat_selection().is_some()) { return "attack_cursor"; }
        if let Some(SelectedTarget::WildCritter(id)) = hovered && self.aiming_hunter()
            && self.world.wild_critters.iter().any(|w| w.id == id && self.world.can_target_prey(w))
        { return "attack_cursor"; }
        if let Some(SelectedTarget::Hostile(id)) = hovered
            && (self.tool == ToolMode::PartyAttack || self.combat_selection().is_some())
        {
            return if self.world.hostiles.by_id(id).is_some_and(|m| self.world.can_target_enemy(m)) {
                "attack_cursor"
            } else { "invalid" };
        }
        if self.tool == ToolMode::Select {
            return match hovered {
                Some(target) if self.selected == Some(target) => "over_selection",
                Some(_) => "hover",
                None => "default",
            };
        }
        //操作草图时只检查可见构件，不用后方地面的朝向判断墙面是否有效。
        if self.tool == ToolMode::BuildRemove {
            if self.removal_target().is_none() { return "invalid"; }
        } else if self.tool == ToolMode::BuildStairs {
            if self.stair_target().is_err() { return "invalid"; }
        } else if matches!(self.tool, ToolMode::BuildPortal | ToolMode::BuildFixture) {
            if !fixture_valid { return "invalid"; }
        } else if self.drag_start_cell.is_none() && matches!(self.tool, ToolMode::BuildSplitWall | ToolMode::BuildPaint
            | ToolMode::BuildEyedropper | ToolMode::BuildEraser)
        {
            let Some(p) = self.cursor_ray().and_then(|(o, d)| self.draft_cell(o, d)) else { return "invalid" };
            if self.tool == ToolMode::BuildSplitWall && self.ui_state.active_draft.split_target(p).is_err() {
                return "invalid";
            }
        } else if self.drag_start_cell.is_none() && self.tool.is_building_draft_tool()
            && self.ui_state.active_draft.base_ground_y.is_some()
        {
            //光标和实际起笔共用蓝图表面与楼层选择。
            if super::draft_brush_cell(self).is_none() { return "invalid"; }
        } else if self.drag_start_cell.is_none() {
            let Some(hit) = self.hover_hit else {
                return "invalid";
            };
            let flat = hit.normal == IVec3::Y;
            let invalid = match self.tool {
                ToolMode::Teleport(id) => !flat || self.world.teleport_target(self.world.viewer, id, hit.cell + hit.normal).is_none(),
                ToolMode::Stockpile => {
                    !flat || !self.world.stockpile_cell_allowed(hit.cell + IVec3::Y)
                        || !self.renderer.mining_cut.supports_zone_mark(hit.cell)
                        || self.renderer.building_cut.hidden(&self.world, hit.cell)
                }
                ToolMode::Farm => !flat || self.world.farm_cell(hit.cell + IVec3::Y)
                    .is_none_or(|underground| if underground { self.ui_state.farm_layout != 0 } else { self.ui_state.farm_underground })
                    || !self.renderer.mining_cut.supports_zone_mark(hit.cell)
                    || self.renderer.building_cut.hidden(&self.world, hit.cell),
                ToolMode::ZoneTrapping | ToolMode::ZonePasture => {
                    !flat || self.world.animal_zone_floor(hit.cell.x, hit.cell.z, self.tool == ToolMode::ZoneTrapping) != Some(hit.cell.y + 1)
                }
                ToolMode::BuildCustomRoom
                | ToolMode::BuildCustomWall
                | ToolMode::BuildCustomFloor
                | ToolMode::BuildBlocks
                | ToolMode::BuildRoad
                | ToolMode::BuildRoof => !flat,
                ToolMode::PlaceTemplate => self.ui_state.blueprint_problem.is_some(),
                ToolMode::PlaceFurniture | ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_)
                | ToolMode::MoveCampProp(_) => !fixture_valid,
                ToolMode::BuildLadder => self.world.ladder_column(hit.cell, glam::IVec2::new(hit.normal.x, hit.normal.z)).is_none(),
                _ => false,
            };
            if invalid {
                return "invalid";
            }
        }
        match self.tool {
            ToolMode::Select | ToolMode::PlaceCampBanner | ToolMode::PartyDefend | ToolMode::PartyAttack
            | ToolMode::PartyMove | ToolMode::Teleport(_) | ToolMode::SignalPing => "default",
            ToolMode::Harvest | ToolMode::Hunt | ToolMode::Uproot => "harvest",
            ToolMode::Forage | ToolMode::LayGrass => "terrain",
            ToolMode::MineTunnel | ToolMode::MineCustom => "mine",
            ToolMode::LootItem | ToolMode::PackFurniture => "loot",
            ToolMode::ClearItem => "clear",
            ToolMode::Cancel => "cancel",
            ToolMode::Stockpile => "zone_stockpile",
            ToolMode::Farm => "zone_farm",
            ToolMode::ZoneTrapping => "zone_trapping_grounds",
            ToolMode::ZonePasture => "zone_pasture",
            ToolMode::BuildLadder => "ladder",
            ToolMode::PlaceTemplate => "place_template",
            ToolMode::BuildCustomRoom => "room",
            ToolMode::BuildCustomWall => "wall",
            ToolMode::BuildSplitWall => "split_wall",
            ToolMode::BuildCustomFloor => "create_floor",
            ToolMode::BuildRoad => "road",
            ToolMode::BuildStairs => "stair",
            ToolMode::BuildRoof => "roof",
            ToolMode::BuildRemove => "building_clear",
            ToolMode::BuildEraser => "cut_hole",
            ToolMode::BuildPaint | ToolMode::BuildEyedropper => "paint",
            ToolMode::PlaceFurniture | ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_) | ToolMode::MoveCampProp(_)
            | ToolMode::BuildFixture | ToolMode::BuildPortal => "decor",
            ToolMode::BuildBlocks => "block",
        }
    }
}
