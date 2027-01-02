use super::{RunningState, draft_drag::DraftHit};
use crate::map_marks::{self, MapMarks, Paint};
use crate::ui::{ScreenState, SelectedTarget, StartSubMenu, ToolMode};
use glam::{IVec2, IVec3};

impl RunningState {
    //只有操作或查看矿区时剖切地形，常显矿区只显示标记。
    pub(super) fn mining_view(&self) -> bool {
        self.screen == ScreenState::InGame && (matches!(self.tool, ToolMode::MineTunnel | ToolMode::MineCustom)
            || self.tool == ToolMode::Select && matches!(self.selected, Some(SelectedTarget::MiningZone(_))))
    }

    //配件底框采用旋转后的实际占地。拖动过程只标注预览里的新位置。
    fn draft_marks(&self, marks: &mut MapMarks, preview: Option<&super::FurniturePreview>, hit: Option<DraftHit>) {
        if self.tool == ToolMode::BuildSplitWall
            && let Some(cell) = self.cursor_ray().and_then(|(o, d)| self.draft_cell(o, d))
            && let Ok((_, join, foot, top)) = self.ui_state.active_draft.split_target(cell)
        {
            let color = if join.is_some() { [82, 226, 173] } else { [255, 199, 49] };
            marks.draft_box(foot, top, Paint::new(color, 85, 250, 0.085));
        }
        let catalog = &self.world.resources;
        if let Some(f) = preview
            && let Some(spec) = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
        {
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            let pieces = f.pieces().filter_map(|(uri, cell, yaw)| {
                let piece = if uri == f.uri { spec } else { catalog.get(catalog.find(uri)?).meta.furniture.as_ref()? };
                Some((piece, cell, yaw.to_degrees().round() as i32))
            });
            marks.fixture_row(pieces, f.problem.is_some());
            if f.problem.is_some() {
                let paint = Paint::new([255, 55, 38], 30, 185, 0.0);
                for (a, b) in spec.exact_regions(angle) {
                    marks.region_box(f.cell.as_vec3() + a, f.cell.as_vec3() + b, paint);
                }
            }
        }
        //整栋预览和门窗工具都能查看已有门的朝向，其他工具仅标出当前选中的门。
        let mark_door = |marks: &mut MapMarks, f: &sh_assets::building_template::BlueprintFixture, origin: IVec3| {
            let Some(spec) = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { return };
            if spec.door.is_none() { return; }
            let (lo, hi) = spec.exact_bounds(f.rotation_deg);
            let p = origin + f.local_pos;
            marks.door_facing(p.as_vec3() + lo, p.as_vec3() + hi, f.rotation_deg, false);
        };
        if self.tool == ToolMode::PlaceTemplate && let Some(t) = self.template_preview.as_ref().and_then(|p| p.drawing()) {
            for (_, f) in t.visible_fixtures() { mark_door(marks, f, t.origin); }
            return;
        }
        if !self.ui_state.editing_draft(self.tool, self.selected) { return; }
        let draft = self.ui_state.draft_preview.as_ref().unwrap_or(&self.ui_state.active_draft);
        if self.tool == ToolMode::BuildPortal {
            let ceiling = draft.ceiling();
            for f in &draft.fixtures {
                if draft.visible_fixture(f, ceiling) { mark_door(marks, f, IVec3::ZERO); }
            }
        }
        if self.tool != ToolMode::Select { return; }
        let hovered = match hit {
            Some(DraftHit::Voxel(hit)) if draft.is_block_cell(hit.cell) => {
                marks.draft_box(hit.cell, hit.cell, Paint::new([255, 255, 192], 16, 128, 0.0));
                None
            }
            Some(DraftHit::Fixture(i)) => Some(i),
            _ => None,
        };
        let selected = &draft.selected_fixtures;
        if selected.is_empty() && hovered.is_none() { return; }
        let ceiling = draft.ceiling();
        let invalid = self.draft_drag.as_ref().is_some_and(|drag| drag.error.is_some());
        for i in selected.iter().copied().chain(hovered.filter(|i| !selected.contains(i))) {
            let f = &draft.fixtures[i];
            if !draft.visible_fixture(f, ceiling) { continue; }
            let Some(spec) = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref()) else { continue };
            let (lo, hi) = spec.exact_bounds(f.rotation_deg);
            if spec.door.is_some() {
                marks.door_facing(f.local_pos.as_vec3() + lo, f.local_pos.as_vec3() + hi, f.rotation_deg, invalid);
                continue;
            }
            let arrow = f.rotation_deg + spec.placement_arrow_degrees;
            marks.fixture_footprint(f.local_pos.as_vec3() + lo, f.local_pos.as_vec3() + hi, arrow, invalid);
            let paint = if invalid { Paint::new([255, 0, 0], 128, 128, 0.0) }
                else if selected.contains(&i) { Paint::new([255, 255, 0], 16, 128, 0.0) }
                else { Paint::new([255, 255, 192], 16, 128, 0.0) };
            for (a, b) in spec.exact_regions(f.rotation_deg) {
                marks.region_box(f.local_pos.as_vec3() + a, f.local_pos.as_vec3() + b, paint);
            }
        }
    }

    //由实际占格、鼠标命中的表面及当前工具生成本帧地图标记。
    pub(super) fn build_map_marks(&mut self, hovered: Option<SelectedTarget>, assets: &sh_assets::AssetDatabase,
        preview: Option<&super::FurniturePreview>, draft_hit: Option<DraftHit>) -> MapMarks {
        if self.tool != ToolMode::BuildRemove || self.screen != ScreenState::InGame {
            self.removal_preview = None;
        }
        let mut marks = MapMarks::default();
        if self.screen != ScreenState::InGame || self.walk.is_some() {
            return marks;
        }
        self.draft_marks(&mut marks, preview, draft_hit);
        if let Some(lamp) = &self.lamp_preview && preview.is_some_and(|p| lamp.matches(p)) {
            marks.visible.extend_from_slice(&lamp.marks.visible);
        } else {
            self.lamp_preview = None;
        }
        let frustum = self.camera.frustum();
        //金色标注过滤条件来源，绿色标注同组多选目标。
        if let Some(links) = &self.ui_state.storage_links {
            for f in self.world.furniture.iter().filter(|f| links.chosen.contains(&f.id)) {
                let Some(kind) = self.world.resources.find(&f.uri) else { continue };
                let Some(spec) = &self.world.resources.get(kind).meta.furniture else { continue };
                let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
                let (lo, hi) = spec.exact_bounds(angle);
                if !frustum.intersects_aabb(f.cell.as_vec3() + lo, f.cell.as_vec3() + hi) { continue; }
                let rgb = if f.id == links.anchor { [255, 207, 62] } else { [91, 226, 130] };
                marks.region_box(f.cell.as_vec3() + lo, f.cell.as_vec3() + hi, Paint::new(rgb, 38, 225, 0.055));
            }
        }
        let mining_view = self.mining_view();
        let scene = &mut self.renderer.scene;
        for &(index, kind) in &scene.pending_landmarks {
            let f = &self.world.furniture[index];
            if f.built { continue; }
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            if let Some(spec) = &self.world.resources.get(kind).meta.furniture {
                let (lo, hi) = spec.exact_bounds(angle);
                if !frustum.intersects_aabb(f.cell.as_vec3() + lo, f.cell.as_vec3() + hi) { continue; }
            }
            scene.terrain_previews.draw(&mut marks, &self.world, kind, f.cell, angle, Some(f.owner));
        }
        if self.tool == ToolMode::PlaceFurniture && let Some(f) = preview {
            for (uri, cell, yaw) in f.pieces() {
                let angle = yaw.to_degrees().round() as i32;
                if let Some(kind) = self.world.resources.find(uri) {
                    scene.terrain_previews.draw(&mut marks, &self.world, kind, cell, angle, Some(self.world.viewer));
                }
            }
        }
        let cut = &self.renderer.mining_cut;
        if self.world.ace_enabled() && self.settings.show_farm_water_regions
            && let Some(SelectedTarget::FarmZone(id)) = self.selected
            && let Some(field) = self.world.farm_zones.iter().find(|z| z.id == id)
            && let Some(rule) = field.crop.and_then(|c| self.world.resources.water.crops.get(&c)) {
            let radius = IVec2::splat(i32::from(rule.radius));
            let lo = field.origin_xz - radius;
            let hi = field.origin_xz + field.size_xz - IVec2::ONE + radius;
            let color = if field.water.flooded > 0 { [245, 84, 48] }
                else if field.water.volume[rule.radius as usize] >= rule.minimum { [62, 177, 244] }
                else { [240, 174, 68] };
            marks.ground(lo, hi, field.y as f32 + 0.04, 15, Paint::new(color, 24, 220, 0.13));
        }
        if self.world.ace_enabled() && self.settings.show_connector_regions
            && let Some(SelectedTarget::Furniture(id)) = self.selected
            && let Some(f) = self.world.furniture.iter().find(|f| f.id == id)
            && let Some(machine) = &f.mechanical {
            for origin in f.mechanical_cells(&self.world.resources) {
                for port in &self.world.resources.mechanical[&machine.kind].ports {
                    let cell = origin + f.rotate_offset(IVec3::from_array(port.map(i32::from)));
                    marks.draft_box(cell, cell, Paint::new([81, 233, 196], 48, 210, 0.08));
                }
            }
        }
        let options = self.settings.zone_visibility;
        let overview = mining_view || self.ui_state.open_submenu == Some(StartSubMenu::Zone)
            || matches!(self.tool, ToolMode::Stockpile | ToolMode::Farm | ToolMode::ZonePasture | ToolMode::ZoneTrapping
                | ToolMode::MineTunnel | ToolMode::MineCustom)
            || self.tool == ToolMode::Select && matches!(self.selected, Some(SelectedTarget::StockpileZone(_)
                | SelectedTarget::FarmZone(_) | SelectedTarget::PastureZone(_) | SelectedTarget::TrappingZone(_)
                | SelectedTarget::MiningZone(_)));
        let building = self.ui_state.designing(self.tool);
        let highlighted = |zone| self.tool == ToolMode::Select && (self.selected == Some(zone) || hovered == Some(zone));
        map_marks::zone_marks(&mut marks, &mut scene.zone_cells, &self.world, &frustum, cut, &self.renderer.building_cut, |zone, rgb| {
            if highlighted(zone) { return Some(Paint::new([255; 3], 15, 245, 0.0)); }
            let always = match zone {
                SelectedTarget::StockpileZone(_) => options.stockpiles,
                SelectedTarget::FarmZone(_) => options.farms,
                SelectedTarget::PastureZone(_) => options.pastures,
                SelectedTarget::TrappingZone(_) => options.trapping,
                _ => return None,
            };
            if overview { Some(Paint::designation(rgb, 110)) }
            else { (building || always).then(|| Paint::new(rgb, 22, 195, 0.0)) }
        });
        if self.ui_state.editing_draft(self.tool, self.selected) {
            for &p in self.ui_state.active_draft.unsupported.iter().take(256) {
                marks.construction_issue(p);
            }
        }
        for site in self.world.unfinished_buildings().filter(|s| !s.unreachable_cells.is_empty()) {
            if scene.building_alerts.mark(&mut marks, site, self.last_frame) { continue; }
            if self.selected == Some(SelectedTarget::Building(site.id)) {
                for &p in &site.unreachable_cells { marks.construction_issue(p); }
            }
        }
        if let Some(SelectedTarget::Citizen(id)) = self.selected
            && let Some((order, target)) = self.world.town(self.world.viewer).orders.personal_order(id)
            && !(matches!(order, sh_sim::PartyOrder::Attack(_)) && target.is_some())
            && !matches!(order, sh_sim::PartyOrder::Siege { .. } | sh_sim::PartyOrder::Hunt(_))
            && let Some(point) = order.target_pos()
        {
            let c = IVec2::new(point.x.floor() as i32, point.z.floor() as i32);
            let reach = if matches!(order, sh_sim::PartyOrder::Defend(_)) {
                IVec2::splat(self.world.defense_radius())
            } else { IVec2::ONE };
            marks.ground(c - reach, c + reach, point.y + 0.04, 15, Paint::new([255, 212, 68], 65, 245, 0.18));
        }
        if self.tool == ToolMode::Select && let Some(SelectedTarget::Ore(p)) = self.selected
            && self.world.ore_name(self.world.terrain.get(p.x, p.y, p.z)).is_some() {
            marks.draft_box(p, p, Paint::new([255, 224, 98], 24, 255, 0.08));
        }
        let placing = self.ui_state.show_furniture_panel || matches!(self.tool,
            ToolMode::PlaceFurniture | ToolMode::MoveFurniture(_) | ToolMode::MovePlant(_)
            | ToolMode::MoveCampProp(_) | ToolMode::PlaceCampBanner | ToolMode::BuildLadder);
        marks.voxel_grid = mining_view || placing || building && self.settings.building_grid;
        //家具已有占地和正面箭头，不再叠加鼠标单格、表面法线和大格边界。
        let face = match draft_hit {
            _ if preview.is_some() => None,
            Some(DraftHit::Voxel(hit)) => Some(hit),
            Some(DraftHit::Fixture(_)) => None,
            None => self.hover_hit,
        };
        if (mining_view || placing || building) && let Some(hit) = face {
            let draft = self.ui_state.draft_preview.as_ref().unwrap_or(&self.ui_state.active_draft);
            marks.face_normal(hit.cell, hit.normal, |p| self.world.terrain.fixture_support_at(p) || draft.voxels.contains_key(&p));
        }
        //保留单格细线，额外标出鼠标所在的大网格边界。
        if self.world.ace_enabled() && building && self.settings.building_grid && let Some(hit) = face {
            let side = i32::from(self.settings.building_grid_size.clamp(1, 64));
            let lo = IVec2::new(hit.cell.x.div_euclid(side), hit.cell.z.div_euclid(side)) * side;
            marks.ground(lo, lo + IVec2::splat(side - 1), hit.cell.y as f32 + 1.02,
                15, Paint::new([207, 173, 107], 0, 168, 0.065));
        }
        let clip = cut.clip_height();
        if let Some(remote) = &self.remote_client {
            for cmd in remote.pending_marks() { marks.pending(&self.world, cmd, clip); }
            for request in &self.pending_placements { request.draw(&mut marks, &self.world); }
        }
        //搭梯和划区只透显矿道轮廓，保留墙面供梯子拾取。
        let show_mines = overview || self.tool == ToolMode::BuildLadder;
        scene.mining_shells.draw(&mut marks, &self.world.mining_zones, &frustum, clip, show_mines,
            |id| options.mining || show_mines || highlighted(SelectedTarget::MiningZone(id)));

        //驻防绘制实际防区，进攻和行军标记目标位置。
        for (target, player, party, pos) in crate::ui::ownership::flags(&self.world) {
            let cell = pos.floor().as_ivec3();
            if !cut.entity_visible(cell) { continue; }
            let radius = match party.order {
                sh_sim::PartyOrder::Defend(_) => self.world.defense_radius(),
                sh_sim::PartyOrder::Attack(_) => 3,
                sh_sim::PartyOrder::Move(_) | sh_sim::PartyOrder::Patrol(_) => 2,
                sh_sim::PartyOrder::Siege { .. } | sh_sim::PartyOrder::Hunt(_) | sh_sim::PartyOrder::None => continue,
            };
            let sel = highlighted(target);
            let color = if self.world.players.len() > 1 { player.color_rgb } else { party.color_rgb };
            let fill_a = if sel { 46 } else { 22 };
            let line_a = if sel { 245 } else { 175 };
            let c = IVec2::new(cell.x, cell.z);
            marks.ground(
                c - IVec2::splat(radius),
                c + IVec2::splat(radius),
                pos.y + 0.03,
                15,
                Paint::new(color, fill_a, line_a, if sel { 0.22 } else { 0.14 }),
            );
        }
        //点名敌人时隐藏地面旗帜和区域预览。
        if matches!(self.tool, ToolMode::PartyDefend | ToolMode::PartyAttack | ToolMode::PartyMove)
            && !(self.tool == ToolMode::PartyAttack && hovered.is_some())
            && let Some(hit) = self.hover_hit
        {
            let cell = self.world.terrain.water_stand(hit.cell + hit.normal);
            let c = IVec2::new(cell.x, cell.z);
            let rgb = self
                .world
                .town(self.world.viewer).parties
                .get(self.ui_state.selected_party_idx as usize)
                .map_or([240, 190, 80], |p| p.color_rgb);
            let radius = match self.tool {
                ToolMode::PartyDefend => self.world.defense_radius(),
                ToolMode::PartyAttack => 3,
                _ => 2,
            };
            marks.ground(
                c - IVec2::splat(radius),
                c + IVec2::splat(radius),
                cell.y as f32 + 0.04,
                15,
                Paint::new(rgb, 48, 255, 0.22),
            );
        }
        if !self.world_input_enabled() {
            return marks;
        }
        if self.tool == ToolMode::BuildRemove {
            self.preview_removal(&mut marks, assets);
            return marks;
        }
        if self.tool == ToolMode::BuildStairs {
            if self.pointer_in_world() && let Ok(shape) = self.stair_target() {
                shape.columns(|a,b| marks.draft_box(a, b, Paint::new([0,255,0], 60, 210, 0.055)));
            }
            return marks;
        }
        if matches!(self.tool, ToolMode::BuildPaint | ToolMode::BuildEraser) {
            self.preview_draft_edit(&mut marks);
            return marks;
        }
        let Some(area) = self.active_area() else {
            return marks;
        };
        let min = IVec2::new(area.min.x, area.min.z);
        let max = IVec2::new(area.max.x, area.max.z);
        match self.tool {
            ToolMode::MineTunnel | ToolMode::MineCustom => {
                map_marks::mining_preview(
                    &mut marks,
                    area.min,
                    area.max,
                    clip,
                    self.tool == ToolMode::MineCustom,
                    self.subtracting_mine(),
                );
            }
            ToolMode::LayGrass => {
                let y = area.min.y + 1;
                map_marks::zone_preview(&mut marks, min, max, Paint::designation([113, 209, 64], 255),
                    |x, z| self.world.can_lay_grass(self.world.viewer, IVec3::new(x, y, z)).then_some(y));
            }
            ToolMode::Stockpile => {
                map_marks::zone_preview(
                    &mut marks,
                    min,
                    max,
                    Paint::designation(map_marks::STOCK, 255),
                    |_, _| Some(area.min.y + 1),
                );
            }
            ToolMode::Farm => {
                map_marks::zone_preview(
                    &mut marks,
                    min,
                    max,
                    Paint::designation(map_marks::FARM, 255),
                    |_, _| Some(area.min.y + 1),
                );
                if self.drag_start_cell.is_some()
                    && let Some(shape) = self.world.crops.layouts.get(self.ui_state.farm_layout as usize)
                    && self.world.terrain.surface_y(min.x, min.y) == Some(area.min.y) {
                    let size = max - min + IVec2::ONE;
                    map_marks::zone_preview(&mut marks, min, max, Paint::new([196, 255, 116], 95, 218, 0.1),
                        |x, z| (shape.slot(x - min.x, z - min.y, size.x, size.y, self.ui_state.farm_rotated) == 2)
                            .then_some(area.min.y + 1));
                }
            }
            ToolMode::ZoneTrapping | ToolMode::ZonePasture => {
                let color = if self.world.animal_zone_center(min, max, self.tool == ToolMode::ZoneTrapping).is_none() {
                    [188, 52, 43]
                } else if self.tool == ToolMode::ZonePasture {
                    map_marks::PASTURE
                } else { map_marks::TRAP };
                map_marks::zone_preview(
                    &mut marks,
                    min,
                    max,
                    Paint::designation(color, 255),
                    |x, z| self.world.terrain.surface_y(x, z).map(|y| y + 1),
                );
            }
            ToolMode::Harvest
            | ToolMode::Forage
            | ToolMode::Hunt
            | ToolMode::ClearItem
            | ToolMode::LootItem
            | ToolMode::PackFurniture
            | ToolMode::Uproot
            | ToolMode::Cancel
            | ToolMode::BuildCustomRoom
            | ToolMode::BuildCustomWall
            | ToolMode::BuildCustomFloor
            | ToolMode::BuildBlocks
            | ToolMode::BuildRoad
            | ToolMode::BuildRoof => {
                let rgb = match self.tool {
                    ToolMode::Harvest => [0, 255, 0],
                    ToolMode::Forage => [224, 224, 0],
                    ToolMode::Hunt => [255, 114, 36],
                    ToolMode::ClearItem => [188, 52, 43],
                    ToolMode::LootItem => [255, 235, 0],
                    ToolMode::Cancel => [180, 180, 180],
                    _ => [82, 193, 255],
                };
                if matches!(self.tool, ToolMode::Harvest | ToolMode::Uproot) && self.drag_start_cell.is_some() {
                    let layer = self.world.harvest_layer(area.min.y + 1);
                    let top = (layer.end - 1).min(clip.unwrap_or(i32::MAX));
                    if top >= layer.start {
                        marks.draft_box(area.min.with_y(layer.start), area.max.with_y(top), Paint::new(rgb, 12, 185, 0.055));
                    }
                }
                marks.ground(
                    min,
                    max,
                    (area.max.y + 1) as f32 + 0.004,
                    15,
                    Paint::new(rgb, 32, 255, 0.2),
                );
            }
            _ => {}
        }
        marks
    }
}
