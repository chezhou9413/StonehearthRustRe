use sh_assets::i18n as lang;
use glam::IVec3;
use sh_assets::vanilla::fixtures::wall_rotation;

use sh_sim::installation::{PlacementError, PlacementResult, StockSelection};
use sh_sim::{ConnectionState, PlayerCommand};

use super::{FurniturePreview, RunningState, SelectedTarget, SfxKind, ToolMode};

//只跟踪已经发给房主的放置请求。回执到达前允许玩家取消工具或改选别的品质。
pub(super) struct Pending {
    seq: u64,
    cell: IVec3,
    extra: Vec<IVec3>,
    angle: i32,
    tool: ToolMode,
    uri: String,
    source: Option<StockSelection>,
    instant: bool,
}

impl Pending {
    //组合围栏中的每个款式独立扣除待回执的库存。
    pub(super) fn for_uri(&self, uri: &str) -> usize {
        if self.uri == uri && self.tool == ToolMode::PlaceFurniture { self.count() } else { 0 }
    }

    //一条放置请求可包含一整列家具。
    pub(super) fn count(&self) -> usize { 1 + self.extra.len() }

    //工具切换后旧回执仍需出队，但不能关闭玩家后来选择的工具。
    fn active(&self, state: &RunningState) -> bool {
        state.tool == self.tool && (matches!(self.tool, ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_))
            || (state.ui_state.selected_furniture_uri.as_ref() == Some(&self.uri)
                && state.ui_state.selected_furniture_source == self.source
                && (state.ui_state.dev_god_mode && self.source.is_none()) == self.instant))
    }

    //按提交时的朝向显示待确认占地，移动鼠标或旋转下一件不会影响已提交位置。
    pub(super) fn draw(&self, marks: &mut crate::map_marks::MapMarks, world: &sh_sim::GameWorld) {
        if let Some(kind) = world.resources.find(&self.uri)
            && let Some(spec) = &world.resources.get(kind).meta.furniture {
            let (lo, hi) = spec.fixture_bounds(self.angle);
            for cell in std::iter::once(self.cell).chain(self.extra.iter().copied()) {
                marks.fixture_footprint(cell + lo, cell + hi, self.angle, false);
            }
        }
    }
}

//房主尚未回执的同类订单也要扣除可用库存。
pub(super) fn pending_count(state: &RunningState) -> usize {
    state.pending_placements.iter().filter(|p| p.active(state)).map(Pending::count).sum()
}

//由房主预约货源，单机也走同一条路径。
pub(super) fn submit(state: &mut RunningState, target: FurniturePreview) {
    if !target.variants.is_empty() {
        //沿用单件的房主校验和回执，混合排列不能当作同款首尾连线。
        for (uri, cell) in target.pieces() {
            let piece = FurniturePreview { uri: uri.to_owned(), cell, yaw: target.yaw, extra: Vec::new(), variants: Vec::new(), problem: None };
            if !submit_piece(state, piece, true) { break; }
        }
    } else {
        submit_piece(state, target, false);
    }
}

//单机和联机均按预览顺序提交，任一已知失败都停止后续订单。
fn submit_piece(state: &mut RunningState, target: FurniturePreview, pattern: bool) -> bool {
    let (cell, yaw) = (target.cell, target.yaw);
    let end = target.extra.last().copied().unwrap_or(cell);
    let tool = state.tool;
    let source = if tool == ToolMode::PlaceFurniture { state.ui_state.selected_furniture_source } else { None };
    let instant = tool == ToolMode::PlaceFurniture && state.ui_state.dev_god_mode && source.is_none();
    state.ui_state.placement_notice = None;
    if let Some(remote) = state.remote_client.as_mut() {
        //一件指定实物只能使用一次，同格连点也只发一次。
        if state.pending_placements.iter().any(|p| target.cells().any(|c| p.cell == c || p.extra.contains(&c))
            || (tool != ToolMode::PlaceFurniture && p.tool == tool)
            || (matches!(source, Some(StockSelection::Exact(_))) && p.source == source)) {
            show_error(state, lang::tr("client.app.location_item_awaiting_confirmation_owner"));
            return false;
        }
        let command = if let ToolMode::MovePlant(node_id) = tool {
            PlayerCommand::MovePlant { node_id, cell: cell.to_array(), yaw }
        } else if let ToolMode::MoveFurniture(furniture_id) = tool {
            PlayerCommand::FurnitureControl { furniture_id, op: 5, cell: cell.to_array(), yaw, target_id: 0 }
        } else {
            PlayerCommand::PlaceStandaloneFurniture { uri: target.uri.clone(), cell: cell.to_array(), end: end.to_array(), yaw, instant, source }
        };
        match remote.send_command(command) {
            Ok(seq) => state.pending_placements.push_back(Pending {
                seq, cell, extra: target.extra, angle: (yaw.to_degrees().round() as i32).rem_euclid(360), tool, uri: target.uri, source, instant,
            }),
            Err(reason) => { show_error(state, &reason); return false; },
        }
    } else {
        let result = if let ToolMode::MovePlant(id) = tool {
            state.world.move_plant(0, id, cell, yaw)
        } else if let ToolMode::MoveFurniture(id) = tool {
            state.world.move_furniture(0, id, cell, yaw)
        } else {
            state.world.submit_placement_line(0, target.uri, cell, end, yaw, instant, source)
        };
        let success = result.is_ok();
        if !pattern || !success { finish(state, result); }
        return success;
    }
    true
}

//取消或切换工具后丢弃过期回执，不改变新工具的选择。
pub(super) fn receive_confirmation(state: &mut RunningState) {
    let Some(remote) = state.remote_client.as_mut() else { return };
    if remote.state != ConnectionState::Connected {
        remote.furniture_results.clear();
        let active = state.pending_placements.iter().any(|p| p.active(state));
        state.pending_placements.clear();
        if active { show_error(state, lang::tr("client.app.connection_owner_disconnected")); }
        return;
    }
    if remote.furniture_results.is_empty() { return; }
    for (seq, result) in std::mem::take(&mut remote.furniture_results) {
        if state.pending_placements.front().is_some_and(|p| p.seq == seq) {
            let request = state.pending_placements.pop_front().unwrap();
            if request.active(state) { finish(state, result); }
        }
    }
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
                Some(lang::tr("client.app.s_beyond_map"))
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
        Some(FurniturePreview { uri: uri.to_owned(), cell, extra: Vec::new(), variants: Vec::new(), yaw, problem })
    }
}
