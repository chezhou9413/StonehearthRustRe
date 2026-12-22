use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BlueprintFixture, BrushCache, BuildVoxelKind as Kind}};

use super::{BuildingDraft, draft::DraftSnapshot, roof::RoofConfig};

impl BuildingDraft {
    //只在选中参数化屋顶时打开屋面选项。
    pub fn selected_roof(&self) -> Option<(&RoofConfig, &str, i32)> {
        if self.selection_count() != 1 { return None; }
        let id = self.selected_structure?;
        let r = self.roofs.iter().find(|r| r.structure == id)?;
        let (lo, hi) = r.cells.iter().fold((IVec2::MAX, IVec2::MIN),
            |(lo, hi), &p| (lo.min(p), hi.max(p)));
        let mut limit = i32::MAX;
        if r.cfg.slope_left || r.cfg.slope_right { limit = (hi.x - lo.x + 2) / 2 + 1; }
        if r.cfg.slope_front || r.cfg.slope_back { limit = limit.min((hi.y - lo.y + 2) / 2 + 1); }
        Some((&r.cfg, &r.tiles, limit))
    }

    //推墙和拆除只需要这一个构件额外带动的部分。
    pub(super) fn supported_parts(&self, root: u32, on_root: impl Fn(IVec3) -> bool,
        carry_top: bool, terrain: Option<&sh_sim::VoxelWorld>) -> HashSet<u32> {
        let mut parts = HashSet::from([root]);
        self.extend_supported(&mut parts, |id, p| id != root || on_root(p), carry_top, terrain);
        parts.remove(&root);
        parts
    }

    //从所有已选构件同时查找上层。带地形时仅带动完全依赖选区的结构，保留共墙邻室、落地件和跨房承托件。
    fn extend_supported(&self, parts: &mut HashSet<u32>, allows: impl Fn(u32, IVec3) -> bool,
                        carry_top: bool, terrain: Option<&sh_sim::VoxelWorld>) {
        let floors: HashMap<_, _> = self.layout.tiles.iter().map(|(p, &id)| (id, p.y)).collect();
        if let Some(t) = terrain {
            self.extend_dependent(parts, &floors, t);
            return;
        }
        let mut edges: HashMap<u32, Vec<u32>> = HashMap::new();
        let mut link = |from, to| {
            if from != to && !(floors.contains_key(&from) && floors.get(&from) == floors.get(&to)) {
                edges.entry(from).or_default().push(to);
            }
        };
        for (&p, v) in &self.voxels {
            if !allows(v.structure, p) { continue; }
            if (carry_top || !parts.contains(&v.structure)) && let Some(upper) = self.voxels.get(&(p + IVec3::Y)) {
                link(v.structure, upper.structure);
            }
            for dir in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] {
                if let Some(block) = self.voxels.get(&(p + dir)).filter(|b| b.kind == Kind::Block) {
                    link(v.structure, block.structure);
                }
            }
        }
        //有挑檐且没有山墙的坡顶也由墙线承托。
        for r in &self.roofs {
            for cell in &r.cells {
                let p = IVec3::new(cell.x, r.y - 1, cell.y);
                if let Some(v) = self.voxels.get(&p) && allows(v.structure, p) && (carry_top || !parts.contains(&v.structure)) {
                    link(v.structure, r.structure);
                }
            }
        }
        let mut pending: Vec<_> = parts.iter().copied().collect();
        while let Some(id) = pending.pop() {
            for &other in edges.get(&id).into_iter().flatten() {
                if parts.insert(other) { pending.push(other); }
            }
        }
    }

    //门窗以洞口两侧的墙为准，地面家具随楼板，共墙挂件随对应侧房间，山墙窗口随屋顶。
    pub(super) fn parent_of(&self, f: &BlueprintFixture, assets: &AssetDatabase) -> Option<u32> {
        let p = f.local_pos;
        if f.wall_mounted && let Some(spec) = assets.resources.find(&f.uri)
            .and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
            && spec.portal_cut.is_some()
        {
            //相交的屋面可能在同一位置另有手工洞口，实际取下的墙格才是配件的归属。
            if let Some(v) = self.layout.portal_fill.get(&p) { return Some(v.structure); }
            if let Some(w) = self.layout.walls.iter().find(|w| w.contains(p)) { return Some(w.owner); }
            let t = if f.rotation_deg.rem_euclid(180) == 0 { IVec3::X } else { IVec3::Z };
            let (lo, hi) = spec.fixture_bounds(f.rotation_deg);
            for x in [lo.dot(t) - 1, hi.dot(t)] {
                if let Some(v) = self.voxels.get(&(p + t * x)).filter(|v| matches!(v.kind, Kind::Wall | Kind::Column)) {
                    return Some(v.structure);
                }
            }
        }
        if let Some(sets) = self.fixture_support_sets(f, assets) {
            if sets.is_empty() || sets.iter().any(Vec::is_empty) { return None; }
            let mut common = sets[0].clone();
            for owners in &sets[1..] {
                common.retain(|id| owners.contains(id));
            }
            return (common.len() == 1).then(|| common[0]);
        }
        let normal = f.support_normal();
        let owners = if f.wall_mounted {
            self.wall_face_supporters(p - normal, normal)
        } else {
            self.supporters_at(p - normal)
        };
        (owners.len() == 1).then(|| owners[0])
    }

    //完成遮挡计算后再核对地图边界和配件，失败时丢弃整次操作。
    pub(super) fn finish_part_edit(&mut self, mut next: DraftSnapshot, id: u32, terrain: &sh_sim::VoxelWorld,
                                   assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        next.reflow_fixtures(self, cache, assets, terrain)?;
        super::check_geometry(&next.voxels, &next.fixtures, terrain, &assets.resources)?;
        let removed = self.fixtures.len().saturating_sub(next.fixtures.len());
        self.commit_change(next, id);
        if removed > 0 { self.feedback = Some(lang::trf("client.build_editor.yes_parts_have_removed_sketch", &[format_args!("{removed}")])); }
        Ok(())
    }

    //整组选中的构件一起平移，按住 Shift 时不额外搬动上层。
    pub(super) fn move_part(&mut self, id: u32, shift: bool, delta: IVec3, terrain: &sh_sim::VoxelWorld,
                            assets: &AssetDatabase, cache: &mut BrushCache) -> Result<&'static str, &'static str> {
        let mut parts: HashSet<_> = self.whole_parts().collect();
        parts.insert(id);
        let count = parts.len();
        if !shift { self.extend_supported(&mut parts, |_, _| true, true, Some(terrain)); }
        let mut next = self.snapshot();
        self.translate_parts(&mut next, &parts, delta, assets, cache)?;
        let others = self.selected_others.clone();
        let mut faces = self.block_faces.clone();
        self.finish_part_edit(next, self.selected_structure.unwrap_or(id), terrain, assets, cache)?;
        self.selected_others = others;
        for face in faces.values_mut() {
            face.cells = face.cells.drain().map(|p| p + delta).collect();
        }
        self.block_faces = faces;
        self.merge_free_wall(assets, cache);
        Ok(if parts.len() > count { lang::tr("client.build_editor.moved_along_supported_floors_roofs") } else { lang::tr("client.build_editor.moved_selected_structures_accessories") })
    }

    //改已有屋顶时保留分段后的轮廓、涂色和开口，不要求重新拖出矩形。
    pub fn change_roof(&mut self, cfg: RoofConfig, terrain: &sh_sim::VoxelWorld, assets: &AssetDatabase,
                       cache: &mut BrushCache) -> Result<(), &'static str> {
        let id = self.selected_structure.ok_or(lang::tr("client.build_editor.please_choose_roof"))?;
        let mut next = self.snapshot();
        let r = next.roofs.iter_mut().find(|r| r.structure == id).ok_or(lang::tr("client.build_editor.please_choose_roof"))?;
        r.cfg = cfg.clone();
        self.finish_roof(next, id, terrain, assets, cache)?;
        self.roof_cfg = cfg;
        Ok(())
    }

    //单独编辑一片屋顶时也按实际接触高度调整楼层。
    pub(super) fn finish_roof(&mut self, next: DraftSnapshot, id: u32, terrain: &sh_sim::VoxelWorld,
                              assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        self.finish_roofs(next, id, &[id], terrain, assets, cache)
    }

    //一层被多片屋顶共同托起时只取最大位移。先从低处计算，再处理被托起的屋面。
    pub(super) fn finish_roofs(&mut self, mut next: DraftSnapshot, primary: u32, ids: &[u32],
                               terrain: &sh_sim::VoxelWorld, assets: &AssetDatabase, cache: &mut BrushCache)
        -> Result<(), &'static str>
    {
        let mut shifts: HashMap<u32, IVec3> = HashMap::new();
        let mut fixture_dy: HashMap<usize, i32> = HashMap::new();
        let selected: HashSet<_> = ids.iter().copied().collect();
        let mut roofs: Vec<_> = next.roofs.iter().filter(|r| selected.contains(&r.structure)).collect();
        roofs.sort_unstable_by_key(|r| (r.y, r.structure));
        for roof in roofs {
            let id = roof.structure;
            let mut heights = HashMap::new();
            //同一列可能有多格横梁和垛口，取最顶格。
            for (p, v) in roof.finish_details(roof.shape(cache, assets)) {
                if v.kind != Kind::Roof { continue; }
                let y = heights.entry(IVec2::new(p.x, p.z)).or_insert(p.y);
                *y = (*y).max(p.y);
            }
            let root = |p: IVec3| self.voxels.get(&p).is_some_and(|v| v.structure == id && v.kind == Kind::Roof);
            let dy = |p: IVec3| heights.get(&IVec2::new(p.x, p.z)).map(|&y| y - p.y);
            //遇到另一片待调整的屋顶就停下，由它按新瓦面继续传递高度变化。
            let mut parts = HashSet::from([id]);
            self.extend_supported(&mut parts, |owner, p| {
                if owner == id { root(p) } else { !selected.contains(&owner) }
            }, true, None);
            parts.remove(&id);
            let shift = self.voxels.iter().filter_map(|(&p, v)| {
                let below = p - IVec3::Y;
                if parts.contains(&v.structure) && root(below) { dy(below) } else { None }
            }).max().unwrap_or(0);
            let carried = shifts.get(&id).map_or(0, |d| d.y);
            for part in parts {
                let d = shifts.entry(part).or_insert(IVec3::Y * (carried + shift));
                d.y = d.y.max(carried + shift);
            }
            for (i, old) in self.fixtures.iter().enumerate() {
                let p = old.local_pos - IVec3::Y;
                if root(p) && self.parent_of(old, assets) == Some(id) {
                    let delta = dy(p).ok_or(lang::tr("client.build_editor.shortening_roof_will_deprive_parts"))?;
                    if delta != 0 {
                        let entry = fixture_dy.entry(i).or_insert(delta);
                        *entry = (*entry).max(delta);
                    }
                }
            }
        }
        shifts.retain(|_, d| *d != IVec3::ZERO);
        self.move_structures(&mut next, &shifts, assets, cache)?;
        for (i, delta) in fixture_dy {
            next.fixtures[i].local_pos.y += delta;
        }
        self.finish_part_edit(next, primary, terrain, assets, cache)
    }
}
