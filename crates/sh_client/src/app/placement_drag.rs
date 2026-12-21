use std::collections::HashSet;
use glam::{IVec3, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{PlayerCommand, installation::{PlacementError, StockSelection, line_cells}};
use super::{FurniturePreview, RunningState, SfxKind, ToolMode, dispatch_player_command, picking::ray_box_hit, placement};

//按下时锁定操作，取消途中划过空地也不会切换成摆放。
pub(super) enum Gesture {
    Cancel { last: Vec2, seen: HashSet<u32> },
    Line { start: Vec2, target: Option<FurniturePreview>, normal: IVec3, end: Option<IVec3>, limit: usize, dragged: bool },
}

impl Gesture {
    //取消时隐藏手中待放的模型。
    pub(super) fn preview(&self) -> Option<&FurniturePreview> {
        match self {
            Self::Line { target, .. } => target.as_ref(),
            Self::Cancel { .. } => None,
        }
    }
}

impl RunningState {
    //按实际旋转占地拾取自己的独立订单，地形和墙体会截断射线。
    fn pending_at(&self, cursor: Vec2) -> Option<u32> {
        let size = &self.renderer.config;
        let (origin, dir) = self.camera.screen_ray(cursor, Vec2::new(size.width as f32, size.height as f32));
        let mut limit = self.pointer_terrain_hit(origin, dir).map_or(self.camera.far, |hit| hit.distance);
        let mut picked = None;
        let candidates = self.renderer.scene.furniture.ray_candidates(|a, b|
            ray_box_hit(origin, dir, a, b).is_some_and(|t| t < limit));
        for index in candidates {
            let f = &self.world.furniture[index];
            if !self.renderer.mining_cut.entity_visible(f.cell) { continue; }
            let Some(kind) = self.world.resources.find(&f.uri) else { continue };
            let Some(spec) = &self.world.resources.get(kind).meta.furniture else { continue };
            let angle = (f.yaw.to_degrees().round() as i32).rem_euclid(360);
            for (a, b) in spec.rotated_regions(angle) {
                if let Some(t) = ray_box_hit(origin, dir, (f.cell + a).as_vec3(), (f.cell + b).as_vec3())
                    && t < limit {
                    picked = (!f.built && f.building_id.is_none() && f.owner == self.world.viewer).then_some(f.id);
                    limit = t;
                }
            }
        }
        picked
    }

    //指定实物和现场施工只下一单，库存格按指定品质计数。
    fn line_stock(&self, uri: &str) -> usize {
        let Some(kind) = self.world.resources.find(uri) else { return 0 };
        let owner = self.world.viewer;
        let count = match self.ui_state.selected_furniture_source {
            Some(StockSelection::Exact(_)) => 1,
            Some(StockSelection::Quality(q)) => self.world.available_fixture_counts(owner)[kind.0 as usize][q as usize - 1],
            None if self.ui_state.dev_god_mode => return usize::MAX,
            None if self.world.resources.get(kind).meta.furniture.as_ref().is_some_and(|s| s.build_on_site) => 1,
            None => self.world.installation_stock(owner, uri),
        };
        let mut available = count as usize;
        if let Some(slot) = self.world.resources.get(kind).meta.siege_slot() {
            let (used, max) = self.world.siege_slots(owner).counts_for(slot);
            available = available.min(max.saturating_sub(used));
        }
        available.saturating_sub(placement::pending_count(self))
    }

    //按主轴和各段实际占地排布，立柱与横栏的连接端使用 ACE 声明的重合长度。
    fn fence_line(&self, f: &mut FurniturePreview, to: IVec3, normal: IVec3) {
        let pattern = &self.ui_state.fence_pattern;
        let delta = to - f.cell;
        let axis = if delta.x.abs() >= delta.z.abs() { IVec3::X } else { IVec3::Z };
        let limit = delta.dot(axis).abs();
        if limit == 0 || pattern.first() != Some(&f.uri) { return; }
        let direction = axis * delta.dot(axis).signum();
        let angle = (f.yaw.to_degrees().round() as i32).rem_euclid(360);
        let mut stock = std::collections::HashMap::new();
        let mut end = 0;
        let mut last_end = false;
        for (i, uri) in pattern.iter().cycle().enumerate() {
            let Some(kind) = self.world.resources.find(uri) else { break };
            let Some(spec) = &self.world.resources.get(kind).meta.furniture else { break };
            let Some((length, post)) = spec.fence else { break };
            let left = stock.entry(kind).or_insert_with(|| {
                if self.ui_state.dev_god_mode { return usize::MAX; }
                let reserved: usize = self.pending_placements.iter().map(|p| p.for_uri(uri)).sum();
                (self.world.installation_stock(self.world.viewer, uri) as usize).saturating_sub(reserved)
            });
            if *left == 0 { break; }
            *left -= 1;
            let (lo, hi) = spec.fixture_bounds(angle);
            let (start, stop) = if direction.dot(axis) > 0 { (lo.dot(axis), hi.dot(axis)) }
                else { (1 - hi.dot(axis), 1 - lo.dot(axis)) };
            let span = (length - i32::from(!post && last_end)).max(stop - start).max(1);
            if i == 0 {
                end = start + span;
            } else {
                let offset = end - start;
                if offset > limit { break; }
                let cell = f.cell + direction * offset;
                if self.world.installation_problem(kind, cell, f.yaw, None, Some(normal), None).is_some() { break; }
                f.extra.push(cell);
                f.variants.push(uri.clone());
                end += span;
            }
            last_end = post;
        }
    }

    //待放家具立即取消，空地要等到松开才能区分退出与成排摆放。
    pub(super) fn begin_furniture_drag(&mut self, assets: &AssetDatabase) {
        let Some(start) = self.cursor_pixels() else { return };
        self.renderer.scene.sync(&self.world, assets, &self.models);
        if let Some(furniture_id) = self.pending_at(start) {
            dispatch_player_command(self, PlayerCommand::CancelPlacement { furniture_id });
            self.audio.play_ui(SfxKind::UiCancel);
            self.furniture_drag = Some(Gesture::Cancel { last: start, seen: HashSet::from([furniture_id]) });
            return;
        }
        let mut target = if self.tool == ToolMode::PlaceFurniture { self.furniture_target() } else { None };
        let normal = self.hover_hit.map_or(IVec3::Y, |h| h.normal);
        let limit = target.as_ref().map_or(0, |f| self.line_stock(&f.uri));
        if limit == 0 && let Some(f) = &mut target && f.problem.is_none() { f.problem = Some(PlacementError::Unavailable.message()); }
        self.furniture_drag = Some(Gesture::Line { start, target, normal, end: None, limit, dragged: false });
    }

    //贴墙家具沿起点所在墙面水平延伸，其余家具沿起点高度投影。
    fn line_end(&self, anchor: IVec3, normal: IVec3) -> Option<IVec3> {
        let (origin, dir) = self.cursor_ray()?;
        if normal.y != 0 {
            let height = anchor.y + i32::from(normal.y < 0);
            let p = super::pick_marquee_xz(&self.world, origin, dir, height as f32)?;
            return Some(IVec3::new(p.x, anchor.y, p.y));
        }
        let hit = self.hover_hit?;
        if normal.x != 0 { Some(IVec3::new(anchor.x, anchor.y, hit.cell.z)) }
        else { Some(IVec3::new(hit.cell.x, anchor.y, anchor.z)) }
    }

    //快速划过时在相邻帧之间补采样，已发过的取消命令不重复发送。
    pub(super) fn update_furniture_drag(&mut self, assets: &AssetDatabase) {
        let Some(mut gesture) = self.furniture_drag.take() else { return };
        let Some(cursor) = self.cursor_pixels() else { return };
        if self.tool != ToolMode::PlaceFurniture && !(self.tool == ToolMode::Select && self.ui_state.show_furniture_panel) { return; }
        match &mut gesture {
            Gesture::Cancel { last, seen } => {
                let steps = (last.distance(cursor) / self.drag_threshold()).ceil() as usize;
                if steps != 0 {
                    self.renderer.scene.sync(&self.world, assets, &self.models);
                    //先完成拾取，避免本地撤单交换实体下标后继续使用旧索引。
                    let picked: Vec<_> = (1..=steps)
                        .filter_map(|i| self.pending_at(last.lerp(cursor, i as f32 / steps as f32)))
                        .filter(|id| seen.insert(*id)).collect();
                    if !picked.is_empty() { self.audio.play_ui(SfxKind::UiCancel); }
                    for furniture_id in picked {
                        dispatch_player_command(self, PlayerCommand::CancelPlacement { furniture_id });
                    }
                }
                *last = cursor;
            }
            Gesture::Line { start, target, normal, end, limit, dragged } => {
                *dragged |= start.distance(cursor) >= self.drag_threshold();
                if let Some(f) = target {
                    if self.tool != ToolMode::PlaceFurniture || self.ui_state.selected_furniture_uri.as_ref() != Some(&f.uri) { return; }
                    let Some(kind) = self.world.resources.find(&f.uri) else { return };
                    let Some(spec) = &self.world.resources.get(kind).meta.furniture else { return };
                    //拖动中旋转时也从原点按新宽度重排。
                    let yaw = self.ui_state.placement_rot_steps.rem_euclid(4) as f32 * std::f32::consts::FRAC_PI_2;
                    if f.yaw != yaw && normal.y != 0 && *limit > 0 {
                        f.yaw = yaw;
                        f.extra.clear();
                        f.variants.clear();
                        *end = None;
                        f.problem = self.world.installation_problem(kind, f.cell, yaw, None, Some(*normal), None);
                    }
                    let next = if *dragged && f.problem.is_none() { self.line_end(f.cell, *normal) } else { None };
                    if *end != next {
                        *end = next;
                        f.extra.clear();
                        f.variants.clear();
                        if let Some(to) = next && self.ui_state.placing_fence
                            && self.ui_state.fence_pattern.first() == Some(&f.uri) && self.ui_state.selected_furniture_source.is_none() {
                            self.fence_line(f, to, *normal);
                        } else if let Some(to) = next {
                            for cell in line_cells(spec, f.cell, to, f.yaw).take(*limit).skip(1) {
                                if self.world.installation_problem(kind, cell, f.yaw, None, Some(*normal), None).is_some() { break; }
                                f.extra.push(cell);
                            }
                        }
                    }
                }
            }
        }
        self.furniture_drag = Some(gesture);
    }

    //只在地图上松开才提交预览，空地单击同时关闭目录。
    pub(super) fn finish_furniture_drag(&mut self) {
        let Some(Gesture::Line { target, dragged, end, .. }) = self.furniture_drag.take() else { return };
        if !dragged {
            self.cancel_map_tool();
            self.ui_state.show_furniture_panel = false;
        } else if let Some(f) = target {
            if let Some(reason) = f.problem { placement::show_error(self, reason); }
            else if end.is_some() { placement::submit(self, f); }
        }
    }
}
