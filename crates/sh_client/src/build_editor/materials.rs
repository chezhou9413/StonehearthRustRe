use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};
use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind}};
use crate::ui_build::MaterialStructureTab as Tab;
use super::BuildingDraft;

//房间和屋顶有两种共用部位，其余可选组合要么互相包含，要么没有交集。
fn shared_tabs(a: &'static [Tab], b: &'static [Tab]) -> &'static [Tab] {
    if a.iter().all(|tab| b.contains(tab)) { return a; }
    if b.iter().all(|tab| a.contains(tab)) { return b; }
    if [Tab::Wall, Tab::Column].iter().all(|tab| a.contains(tab) && b.contains(tab)) {
        return &[Tab::Wall, Tab::Column];
    }
    &[]
}

impl BuildingDraft {
    //材质面板把局部选区按格计数，其他选区按构件计数。
    pub fn material_target_count(&self) -> usize {
        self.selection_count().max(self.block_cell_count())
    }

    //整间房、屋顶和自由方块按设计数据判断，不能由点中的某个墙格决定类型。
    fn part_tabs(&self, id: u32) -> &'static [Tab] {
        if self.roofs.iter().any(|r| r.structure == id) { return &[Tab::Roof, Tab::Wall, Tab::Column]; }
        if self.layout.stairs.contains_key(&id) { return &[Tab::Stairs]; }
        if let Some(wall) = self.layout.walls.iter().find(|w| w.belongs(id)) {
            return if wall.free { &[Tab::Wall, Tab::Column] } else { &[Tab::Floor, Tab::Wall, Tab::Column] };
        }
        if self.block_kind_for(id).is_some() { return &[Tab::Voxel]; }
        match self.voxels.values().find(|v| v.structure == id).map(|v| v.kind) {
            Some(Kind::Floor | Kind::Road) => &[Tab::Floor],
            Some(Kind::Roof) => &[Tab::Roof],
            Some(Kind::Wall) => &[Tab::Wall],
            Some(Kind::Column) => &[Tab::Column],
            Some(Kind::Stairs) => &[Tab::Stairs],
            _ => &[Tab::Voxel],
        }
    }

    //选中墙段时只允许改墙和柱，没有共同部位时收起色板。
    pub fn selected_material_tabs(&self) -> &'static [Tab] {
        if !self.selected_fixtures.is_empty() { return &[]; }
        let Some(id) = self.selected_structure else { return &Tab::ALL };
        let mut tabs = if self.selected_walls.is_empty() { self.part_tabs(id) } else { &[Tab::Wall, Tab::Column] };
        for &other in &self.selected_others {
            tabs = shared_tabs(tabs, self.part_tabs(other));
            if tabs.is_empty() { break; }
        }
        tabs
    }

    //整间房使用本侧材质，单独选墙时读取实际显示的墙面。
    fn part_brush(&self, id: u32, tab: Tab) -> Option<&str> {
        if let Some(face) = self.block_faces.get(&id) {
            let mut brushes = face.cells.iter().map(|p| self.voxels[p].brush.as_str());
            let first = brushes.next()?;
            return brushes.all(|s| s.eq_ignore_ascii_case(first)).then_some(first);
        }
        if let Some(roof) = self.roofs.iter().find(|r| r.structure == id) {
            return match tab {
                Tab::Roof => Some(&roof.tiles),
                Tab::Wall => Some(&roof.walls),
                Tab::Column => Some(&roof.columns),
                _ => None,
            };
        }
        if matches!(tab, Tab::Wall | Tab::Column) && let Some(w) = self.layout.walls.iter().find(|w| w.belongs(id)) {
            if w.peer == Some(id) && let Some(side) = &w.peer_side {
                return Some(if tab == Tab::Wall { &side.brush } else { &side.column });
            }
            return Some(if tab == Tab::Wall { &w.brush } else { &w.column });
        }
        if tab == Tab::Stairs && let Some(s) = self.layout.stairs.get(&id) { return Some(&s.brush); }
        //整片楼板或方块经过局部涂刷后，不能用角落一格的颜色代表整片。
        let mut cells = self.voxels.values().filter(|v| v.structure == id && (tab == Tab::Voxel || Tab::for_kind(v.kind) == tab));
        let first = cells.next()?;
        cells.all(|v| v.mat == first.mat && v.brush.eq_ignore_ascii_case(&first.brush)).then_some(first.brush.as_str())
    }

    //选区里的画刷不同就不高亮任意一种，点击色板后才统一。
    pub fn selected_brush(&self, tab: Tab) -> Option<&str> {
        let mut brushes = self.whole_parts().map(|id| self.part_brush(id, tab))
            .chain(self.selected_walls.iter().map(|&i| {
                let w = &self.layout.walls[i];
                Some(if tab == Tab::Wall { w.brush.as_str() } else { w.column.as_str() })
            }));
        let first = brushes.next()??;
        brushes.all(|other| other.is_some_and(|s| s.eq_ignore_ascii_case(first))).then_some(first)
    }

    //所有构件共用一份待提交草图。每件的纹理坐标仍从自己的起点计算。
    pub fn change_material(&mut self, tab: Tab, brush: &str, terrain: &sh_sim::VoxelWorld,
                           assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let id = self.selected_structure.ok_or(lang::tr("client.build_editor.please_select_structure_replace_material"))?;
        if !self.selected_material_tabs().contains(&tab) { return Err(lang::tr("client.build_editor.selected_component_does_share_area")); }
        let mut parts: HashSet<_> = self.whole_parts().collect();
        let mut next = self.snapshot();
        let mut roofs = Vec::new();
        let mut matched = false;
        let mut modified = false;
        for roof in &mut next.roofs {
            if !parts.remove(&roof.structure) { continue; }
            matched = true;
            match tab {
                Tab::Roof => {
                    let old_tiles = std::mem::replace(&mut roof.tiles, brush.into());
                    let old_flat = std::mem::replace(&mut roof.flat_brush, assets.brushes.is_flat_roof(brush));
                    let before_edits = roof.edits.len();
                    let before_wall_edits = roof.wall_edits.len();
                    //清除手涂瓦片和平顶垛口的旧漆，保留天窗与洞口记录。
                    roof.edits.retain(|_, v| v.is_none());
                    roof.wall_edits.retain(|_, v| !v.as_ref().is_some_and(|c| c.kind == Kind::Roof));
                    if old_tiles != brush || old_flat != roof.flat_brush
                        || roof.edits.len() != before_edits || roof.wall_edits.len() != before_wall_edits
                    {
                        roofs.push(roof.structure);
                        modified = true;
                    }
                }
                Tab::Wall | Tab::Column => {
                    let old_brush = if tab == Tab::Wall {
                        std::mem::replace(&mut roof.walls, brush.into())
                    } else {
                        std::mem::replace(&mut roof.columns, brush.into())
                    };
                    let target = tab.kind();
                    let before_wall_edits = roof.wall_edits.len();
                    //清除同部位山墙旧漆，保留门窗与手工挖空。
                    roof.wall_edits.retain(|_, v| !v.as_ref().is_some_and(|c| c.kind == target));
                    if old_brush != brush || roof.wall_edits.len() != before_wall_edits {
                        //把门窗背后旧漆的画刷改回旧默认画刷，重算屋顶时一并换为新材质。
                        for v in next.layout.portal_fill.values_mut() {
                            if v.structure == roof.structure && v.kind == target {
                                v.brush.clone_from(&old_brush);
                            }
                        }
                        roofs.push(roof.structure);
                        modified = true;
                    } else if next.layout.portal_fill.values().any(|v| {
                        v.structure == roof.structure && v.kind == target && v.brush != brush
                    }) {
                        let stamp = roof.shape(cache, assets);
                        for (p, v) in &mut next.layout.portal_fill {
                            if v.structure == roof.structure && v.kind == target && v.brush != brush
                                && let Some(fresh) = stamp.get(p)
                            {
                                *v = fresh.clone();
                                modified = true;
                            }
                        }
                    }
                }
                _ => return Err(lang::tr("client.build_editor.rooftops_replace_tiles_walls_pillars")),
            }
        }
        if tab == Tab::Stairs {
            for part in &parts {
                if let Some(s) = next.layout.stairs.get_mut(part) {
                    matched = true;
                    if s.brush != brush {
                        s.brush = brush.into();
                        modified = true;
                    }
                }
            }
        }
        if matches!(tab, Tab::Wall | Tab::Column) {
            for (i, w) in next.layout.walls.iter_mut().enumerate() {
                if w.peer.is_some_and(|peer| parts.contains(&peer)) && let Some(side) = &mut w.peer_side {
                    matched = true;
                    let slot = if tab == Tab::Wall { &mut side.brush } else { &mut side.column };
                    if *slot != brush {
                        *slot = brush.into();
                        modified = true;
                    }
                }
                if parts.contains(&w.owner) || self.selected_walls.contains(&i) {
                    matched = true;
                    let slot = if tab == Tab::Wall { &mut w.brush } else { &mut w.column };
                    if *slot != brush {
                        *slot = brush.into();
                        modified = true;
                    }
                }
            }
        }
        //按层缓存墙柱胜出归属，防止选单段墙时涂到异构件或半截高柱。
        let mut wall_posts = HashMap::new();
        let mut wall_owners = HashSet::new();
        if matches!(tab, Tab::Wall | Tab::Column) {
            for &i in &self.selected_walls {
                let w = &self.layout.walls[i];
                wall_owners.insert(w.owner);
                wall_posts.entry(w.a.y).or_insert_with(|| self.layout.posts(w.a.y));
            }
        }
        let mut origins = HashMap::new();
        for (&p, v) in next.voxels.iter().chain(next.layout.portal_fill.iter()) {
            if !parts.contains(&v.structure) && !wall_owners.contains(&v.structure) { continue; }
            let origin = origins.entry(v.structure).or_insert(p);
            *origin = (*origin).min(p);
        }
        let mat = assets.brushes.material_for_brush(brush, tab.kind());
        for (&p, v) in next.voxels.iter_mut().chain(next.layout.portal_fill.iter_mut()) {
            let Some(origin) = origins.get(&v.structure) else { continue };
            if self.block_faces.get(&v.structure).is_some_and(|face| !face.cells.contains(&p)) { continue; }
            let in_wall = !parts.contains(&v.structure) && self.selected_walls.iter().any(|&i| {
                let w = &self.layout.walls[i];
                if v.structure != w.owner || !w.contains(p) { return false; }
                if v.kind != Kind::Column { return true; }
                let foot = IVec3::new(p.x, w.a.y, p.z);
                wall_posts.get(&w.a.y).and_then(|posts| posts.get(&foot)).is_some_and(|post| {
                    let top = &self.layout.walls[post.index];
                    top.owner == w.owner && top.height == w.height
                })
            });
            if !parts.contains(&v.structure) && !in_wall { continue; }
            let kind = if tab == Tab::Voxel { Kind::Block } else { v.kind };
            if Tab::for_kind(kind) != tab { continue; }
            matched = true;
            let local = p - *origin;
            let color = match kind {
                Kind::Roof => cache.sample_roof_color(&assets.vfs, &assets.registry, brush, local.x, local.z, v.color)
                    .ok_or(lang::tr("client.build_editor.could_read_selected_house_brush"))?,
                Kind::Wall => cache.sample_color(&assets.vfs, &assets.registry, brush, local.x + local.z, local.y, 0, v.color),
                _ => cache.sample_color(&assets.vfs, &assets.registry, brush, local.x, local.y, local.z, v.color),
            };
            if v.color != color || v.brush != brush || v.mat != mat {
                v.color = color;
                v.brush = brush.into();
                v.mat = mat;
                modified = true;
            }
        }
        if !matched { return Err(lang::tr("client.build_editor.selected_structure_does_have_widget")); }
        if !modified { return Ok(()); }
        let walls = self.selected_walls.clone();
        let others = self.selected_others.clone();
        let faces = self.block_faces.clone();
        if roofs.is_empty() {
            self.commit_change(next, id);
        } else if tab == Tab::Roof {
            self.finish_roofs(next, id, &roofs, terrain, assets, cache)?;
        } else {
            self.finish_part_edit(next, id, terrain, assets, cache)?;
        }
        self.selected_walls = walls;
        self.selected_others = others;
        self.block_faces = faces;
        Ok(())
    }
}
