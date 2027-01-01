use glam::{IVec3, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::{PlayerCommand, installation::{PlacementError, StockSelection, line_cells}};
use super::{FurniturePreview, RunningState, SfxKind, ToolMode, dispatch_player_command, picking::ray_box_hit, placement};

//左键锁定首件和安装面，松开时按实际拖动距离提交单件或整排。
pub(super) struct Gesture {
    start: Vec2,
    pub target: FurniturePreview,
    normal: IVec3,
    end: Option<IVec3>,
    rotation: i32,
    limit: usize,
    dragged: bool,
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
            for (a, b) in spec.exact_regions(angle) {
                if let Some(t) = ray_box_hit(origin, dir, f.cell.as_vec3() + a, f.cell.as_vec3() + b)
                    && t < limit {
                    picked = (!f.built && f.building_id.is_none() && f.owner == self.world.viewer).then_some(f.id);
                    limit = t;
                }
            }
        }
        picked
    }

    //扣除房主还没回执的同款实物，制作订单不占库存。
    pub(super) fn fence_stock(&self, uri: &str) -> usize {
        if self.ui_state.dev_god_mode { return usize::MAX; }
        let reserved: usize = self.pending_placements.iter().map(|p| p.for_uri(uri)).sum();
        (self.world.installation_stock(self.world.viewer, uri) as usize).saturating_sub(reserved)
    }

    //围栏门的柱脚和横栏都可能只占小半格。只吸附同一排相差一格的接头。
    pub(super) fn snap_fence_gate(&self, spec: &sh_assets::vanilla::items::FurnitureSpec,
        cell: IVec3, yaw: f32, moving: Option<u32>) -> IVec3 {
        let (lo, hi) = spec.exact_bounds(yaw.to_degrees().round() as i32);
        let axis = if hi.x - lo.x > hi.z - lo.z { IVec3::X } else { IVec3::Z };
        let mut snap = cell;
        for f in &self.world.furniture {
            let offset = f.cell - cell;
            let d = offset.dot(axis);
            if d == 0 || offset != axis * d || f.owner != self.world.viewer || Some(f.id) == moving { continue; }
            let Some(kind) = self.world.resources.find(&f.uri) else { continue };
            let Some(other) = &self.world.resources.get(kind).meta.furniture else { continue };
            if other.fence.is_none() { continue; }
            let (a, b) = other.exact_bounds(f.yaw.to_degrees().round() as i32);
            let shift = d as f32 + (if d > 0 { a - hi } else { b - lo }).dot(axis.as_vec3());
            if shift == 0.0 { return cell; }
            if shift.abs() == 1.0 { snap = cell + axis * shift as i32; }
        }
        snap
    }

    //有制作配方的部件不受当前库存数量限制。
    fn fence_limit(&self, uri: &str) -> usize {
        if self.ui_state.fence_crafts.contains_key(uri) { usize::MAX } else { self.fence_stock(uri) }
    }

    //指定实物和现场施工只下一单，库存格按指定品质计数。
    fn line_stock(&self, uri: &str) -> usize {
        let Some(kind) = self.world.resources.find(uri) else { return 0 };
        let owner = self.world.viewer;
        let count = match self.ui_state.selected_furniture_source {
            Some(StockSelection::Exact(_) | StockSelection::Craft { .. }) => 1,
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

    //沿拖动的长边先铺一排，短边从最后一段的末格转向。两排共用组合顺序和库存。
    fn fence_line(&self, f: &mut FurniturePreview, to: IVec3, normal: IVec3) {
        let pattern = &self.ui_state.fence_pattern;
        let delta = to - f.cell;
        let axes = if delta.x.abs() >= delta.z.abs() { [IVec3::X, IVec3::Z] } else { [IVec3::Z, IVec3::X] };
        let mut stock = std::collections::HashMap::new();
        let mut origin = f.cell;
        let mut leg = 0;
        let mut end = 0.0_f32;
        let mut side = 0.0;
        let mut last_post = false;
        for (i, uri) in pattern.iter().cycle().enumerate() {
            let Some(kind) = self.world.resources.find(uri) else { break };
            let Some(spec) = &self.world.resources.get(kind).meta.furniture else { break };
            let Some((length, post)) = spec.fence else { break };
            let (lo, hi) = spec.exact_bounds(0);
            let along_z = hi.z - lo.z > hi.x - lo.x;
            let (cell, angle) = loop {
                let axis = axes[leg];
                let distance = delta.dot(axis);
                let direction = axis * distance.signum();
                //横栏的长边沿线排列，旋转键可以翻转门和非对称栏杆的朝向。
                let turn = i32::from(along_z != (axis == IVec3::Z));
                let angle = (turn + 2 * (self.ui_state.placement_rot_steps + i32::from(distance < 0))).rem_euclid(4) * 90;
                //横栏和门柱共用边界，连续横栏则保留定义里的节距。
                let (lo, hi) = spec.exact_bounds(angle);
                let v = axis.as_vec3();
                let (start, stop) = if distance >= 0 { (lo.dot(v), hi.dot(v)) }
                    else { (1.0 - hi.dot(v), 1.0 - lo.dot(v)) };
                let offset = if i == 0 { 0 } else { (end - start).ceil() as i32 };
                if offset <= distance.abs() {
                    let gap = (length - (stop - start).ceil() as i32).max(0);
                    end = offset as f32 + stop + gap as f32;
                    let cross = axes[1].as_vec3();
                    side = if delta.dot(axes[1]) < 0 { 1.0 - lo.dot(cross) } else { hi.dot(cross) };
                    break (origin + direction * offset, angle);
                }
                if leg == 1 || delta.dot(axes[1]) == 0 { return; }
                origin += direction * (end.ceil() as i32 - 1);
                leg = 1;
                //横栏末端可以直接补角柱，已有角柱时从它的侧面继续连接。
                end = if !last_post && post && end.fract() != 0.0 { 0.0 } else { side };
            };
            let yaw = (angle as f32).to_radians();
            let problem = self.world.installation_problem(kind, cell, yaw, None, Some(normal), None);
            if i == 0 {
                f.yaw = yaw;
                f.problem = problem;
            }
            if problem.is_some() { break; }
            let left = stock.entry(kind).or_insert_with(|| self.fence_limit(uri));
            if *left == 0 { break; }
            *left -= 1;
            if i != 0 {
                f.extra.push(cell);
                f.variants.push((uri.clone(), yaw));
            }
            last_post = post;
        }
    }

    //只在右键单击完成后拾取并撤销一单，拖动镜头不触发撤单。
    pub(super) fn furniture_right_click(&mut self, assets: &AssetDatabase) {
        let Some(cursor) = self.cursor_pixels() else { return };
        self.renderer.scene.sync(&self.world, assets, &self.models);
        if let Some(furniture_id) = self.pending_at(cursor) {
            dispatch_player_command(self, PlayerCommand::CancelPlacement { furniture_id });
            self.audio.play_ui(SfxKind::UiCancel);
        } else {
            self.cancel_map_tool();
            self.ui_state.show_furniture_panel = false;
        }
    }

    //从鼠标按下的位置开始排布。
    pub(super) fn begin_furniture_drag(&mut self, start: Vec2, mut target: FurniturePreview) {
        let normal = self.hover_hit.map_or(IVec3::Y, |h| h.normal);
        let limit = if self.ui_state.placing_fence {
            self.fence_limit(&target.uri)
        } else { self.line_stock(&target.uri) };
        if limit == 0 { target.problem = Some(PlacementError::Unavailable.message()); }
        let rotation = self.ui_state.placement_rot_steps;
        self.furniture_drag = Some(Gesture { start, target, normal, end: None, rotation, limit, dragged: false });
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

    //鼠标只改变末端，转向后按新宽度重排。
    pub(super) fn update_furniture_drag(&mut self) {
        let Some(mut gesture) = self.furniture_drag.take() else { return };
        let Some(cursor) = self.cursor_pixels() else { return };
        let Gesture { start, target: f, normal, end, rotation, limit, dragged } = &mut gesture;
        *dragged |= start.distance(cursor) >= self.drag_threshold();
        if self.tool != ToolMode::PlaceFurniture || self.ui_state.selected_furniture_uri.as_ref() != Some(&f.uri) { return; }
        let Some(kind) = self.world.resources.find(&f.uri) else { return };
        let Some(spec) = &self.world.resources.get(kind).meta.furniture else { return };
        let yaw = self.ui_state.placement_rot_steps.rem_euclid(4) as f32 * std::f32::consts::FRAC_PI_2;
        let fence = self.ui_state.placing_fence && self.ui_state.fence_pattern.first() == Some(&f.uri)
            && self.ui_state.selected_furniture_source.is_none();
        if fence && *dragged && *limit > 0 && let Some(to) = self.line_end(f.cell, *normal)
            && to != f.cell {
            if *end != Some(to) || *rotation != self.ui_state.placement_rot_steps {
                *end = Some(to);
                *rotation = self.ui_state.placement_rot_steps;
                f.extra.clear();
                f.variants.clear();
                self.fence_line(f, to, *normal);
            }
            self.furniture_drag = Some(gesture);
            return;
        }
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
            if let Some(to) = next {
                for cell in line_cells(spec, f.cell, to, f.yaw).take(*limit).skip(1) {
                    if self.world.installation_problem(kind, cell, f.yaw, None, Some(*normal), None).is_some() { break; }
                    f.extra.push(cell);
                }
            }
        }
        self.furniture_drag = Some(gesture);
    }

    //保持单击首格与拖动首格一致。
    pub(super) fn finish_furniture_drag(&mut self) {
        let Some(Gesture { target, dragged, end, .. }) = self.furniture_drag.take() else { return };
        if let Some(reason) = target.problem { placement::show_error(self, reason); }
        else if !dragged || end.is_some() { placement::submit(self, target); }
    }
}
