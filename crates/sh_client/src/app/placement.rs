use glam::IVec3;
use sh_assets::vanilla::fixtures::wall_rotation;

use sh_sim::installation::{PlacementError, PlacementResult, StockSelection};
use sh_sim::{ConnectionState, PlayerCommand};

use super::{RunningState, SelectedTarget, SfxKind, ToolMode};

//只跟踪已经发给房主的放置请求。回执到达前允许玩家取消工具或改选别的品质。
pub(super) struct Pending {
    tool: ToolMode,
    uri: String,
    source: Option<StockSelection>,
    instant: bool,
}

//由房主预约货源，单机也走同一条路径。
pub(super) fn submit(state: &mut RunningState, cell: IVec3, yaw: f32) {
    if state.pending_placement.is_some() { return; }
    let tool = state.tool;
    let uri = match tool {
        ToolMode::MoveFurniture(id) => state.world.furniture.iter().find(|f| f.id == id).map(|f| f.uri.clone()),
        ToolMode::PlaceFurniture | ToolMode::MovePlant(_) => state.ui_state.selected_furniture_uri.clone(),
        _ => None,
    };
    let Some(uri) = uri else { return; };
    let source = if tool == ToolMode::PlaceFurniture { state.ui_state.selected_furniture_source } else { None };
    let instant = tool == ToolMode::PlaceFurniture && state.ui_state.dev_god_mode && source.is_none();
    state.ui_state.placement_notice = None;
    if let Some(remote) = state.remote_client.as_mut() {
        if remote.state != ConnectionState::Connected {
            remote.furniture_result = None;
            show_error(state, "尚未连接到房主");
            return;
        }
        remote.furniture_result = None;
        let command = if let ToolMode::MovePlant(node_id) = tool {
            PlayerCommand::MovePlant { node_id, cell: cell.to_array(), yaw }
        } else if let ToolMode::MoveFurniture(furniture_id) = tool {
            PlayerCommand::FurnitureControl { furniture_id, op: 5, cell: cell.to_array(), yaw, target_id: 0 }
        } else {
            PlayerCommand::PlaceStandaloneFurniture { uri: uri.clone(), cell: cell.to_array(), yaw, instant, source }
        };
        remote.send_command(command);
        state.pending_placement = Some(Pending { tool, uri, source, instant });
    } else {
        let result = if let ToolMode::MovePlant(id) = tool {
            state.world.move_plant(0, id, cell, yaw)
        } else if let ToolMode::MoveFurniture(id) = tool {
            state.world.move_furniture(0, id, cell, yaw)
        } else {
            state.world.submit_placement(0, uri, cell, yaw, instant, source)
        };
        finish(state, result);
    }
}

//取消或切换工具后丢弃过期回执，不改变新工具的选择。
pub(super) fn receive_confirmation(state: &mut RunningState) {
    let Some(request) = &state.pending_placement else {
        if let Some(remote) = state.remote_client.as_mut() {
            remote.furniture_result = None;
        }
        return;
    };
    let active = state.tool == request.tool && match request.tool {
        ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_) => true,
        _ => state.ui_state.selected_furniture_uri.as_ref() == Some(&request.uri)
            && state.ui_state.selected_furniture_source == request.source
            && (state.ui_state.dev_god_mode && request.source.is_none()) == request.instant,
    };
    let Some(remote) = state.remote_client.as_mut().filter(|r| r.state == ConnectionState::Connected) else {
        if let Some(remote) = state.remote_client.as_mut() {
            remote.furniture_result = None;
        }
        state.pending_placement = None;
        if active { show_error(state, "与房主的连接已断开"); }
        return;
    };
    let Some(result) = remote.furniture_result.take() else { return; };
    state.pending_placement = None;
    if active { finish(state, result); }
}

//拒绝的请求不播成功音。位置冲突时保留朝向和物品，让玩家直接换一格。
fn finish(state: &mut RunningState, result: PlacementResult) {
    match result {
        Ok(receipt) => {
            state.audio.play_ui(SfxKind::PlaceStructure);
            if receipt.more_items { return; }
            if !state.ui_state.show_furniture_panel {
                state.selected = receipt.furniture_id.map(SelectedTarget::Furniture);
            }
        }
        Err(reason) => {
            show_error(state, reason.message());
            if matches!(reason, PlacementError::InvalidLocation) { return; }
        }
    }
    state.ui_state.selected_furniture_source = None;
    state.tool = ToolMode::Select;
}

//让放置失败原因在地图上短暂可见。
pub(super) fn show_error(state: &mut RunningState, reason: &str) {
    state.ui_state.placement_notice = Some((state.egui_ctx.input(|i| i.time) + 5.0, reason.to_owned()));
    state.audio.play_ui(SfxKind::BuildError);
}

impl RunningState {
    //窗帘拾取可见的窗框表面，墙体和地形仍会挡住后面的窗。
    pub(super) fn window_hit(&self, origin: glam::Vec3, dir: glam::Vec3) -> Option<sh_sim::VoxelRayHit> {
        let limit = self.hover_hit.map_or(self.camera.far, |h| h.distance);
        self.world.terrain.raycast_window(origin, dir, limit, |p|
            self.renderer.mining_cut.entity_visible(p) && !self.renderer.building_cut.hidden(&self.world, p))
    }

    //指针、模型预览和下单共用同一个安装面，只有地面家具采用键盘旋转。
    pub(super) fn furniture_target(&self) -> Option<super::FurniturePreview> {
        let moving = match self.tool {
            ToolMode::MoveFurniture(id) => Some(id),
            ToolMode::PlaceFurniture | ToolMode::MovePlant(_) => None,
            _ => return None,
        };
        let original = match moving {
            Some(id) => Some(self.world.furniture.iter().find(|f| f.id == id)?),
            None => None,
        };
        let uri = match original {
            Some(f) => f.uri.as_str(),
            None => self.ui_state.selected_furniture_uri.as_deref()?,
        };
        let kind = self.world.resources.find(uri)?;
        let meta = &self.world.resources.get(kind).meta;
        let spec = meta.furniture.as_ref()?;
        let hit = if spec.placeable_on_windows {
            let (origin, dir) = self.cursor_ray()?;
            self.window_hit(origin, dir).or(self.hover_hit)?
        } else { self.hover_hit? };
        let backing = if spec.placeable_on_windows && let Some(frame) = self.world.terrain.window_at(hit.cell) {
            frame.align(hit.cell, hit.normal, spec)
        } else { hit.cell };
        let cell = backing + hit.normal;
        let yaw = if spec.placeable_on_walls && hit.normal.y == 0 {
            (wall_rotation(hit.normal)? as f32).to_radians()
        } else {
            self.ui_state.placement_rot_steps.rem_euclid(4) as f32 * std::f32::consts::FRAC_PI_2
        };
        let owner = self.remote_client.as_ref().map_or(0, |r| r.local_player_id);
        let instant = self.tool == ToolMode::PlaceFurniture && self.ui_state.dev_god_mode && self.ui_state.selected_furniture_source.is_none();
        let problem = if meta.open_loot || (!instant && moving.is_none() && spec.hide_placement_ui) {
            Some(PlacementError::Unavailable.message())
        } else if instant {
            if owner != 0 && !self.world.mp_settings.game_speed_anarchy {
                Some(PlacementError::Denied.message())
            } else if !self.world.terrain.in_bounds(cell.x, cell.y, cell.z) {
                Some("已超出地图范围")
            } else if meta.summon_stone {
                self.world.installation_problem(kind, cell, yaw, None, Some(hit.normal), None)
            } else {
                None
            }
        } else {
            self.world.installation_problem(kind, cell, yaw, moving, Some(hit.normal), None).or_else(|| {
                if let ToolMode::MovePlant(id) = self.tool {
                    (self.world.movable_plant(owner, id) != Some(kind)).then(|| PlacementError::MoveUnavailable.message())
                } else if let Some(f) = original {
                    (!self.world.can_move_furniture(owner, f)).then(|| PlacementError::MoveUnavailable.message())
                } else {
                    self.world.placement_limit(owner, kind).map(PlacementError::message)
                }
            })
        };
        Some(super::FurniturePreview { uri: uri.to_owned(), cell, yaw, problem })
    }
}
