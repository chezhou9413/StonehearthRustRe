use std::collections::{HashMap, HashSet};
use glam::IVec3;
use sh_assets::AssetDatabase;
use sh_assets::building_template::{BlueprintFixture, BrushCache, BuildVoxelKind};
use sh_assets::defs::ResourceCatalog;
use sh_sim::VoxelRayHit;

use super::{BuildingDraft, draft::{DraftSnapshot, DraftVoxel}, roof};

//门窗可以同时嵌在普通墙、转角柱、山墙和手绘方块中。
fn supports_portal(kind: BuildVoxelKind) -> bool {
    matches!(kind, BuildVoxelKind::Wall | BuildVoxelKind::Column | BuildVoxelKind::Block)
}

//切口及其相连的已有开口必须仍接触剩余实体，避免整块结构被切空后残留悬空门窗。
fn portal_anchored(voxels: &HashMap<IVec3, DraftVoxel>, fill: &HashMap<IVec3, DraftVoxel>, cuts: &HashSet<IVec3>) -> bool {
    let mut visited = HashSet::new();
    let mut pending = Vec::new();
    for &start in cuts {
        if !visited.insert(start) { continue; }
        pending.push(start);
        let mut anchored = false;
        while let Some(p) = pending.pop() {
            for dir in super::blocks::NEIGHBORS {
                let q = p + dir;
                if cuts.contains(&q) || fill.contains_key(&q) {
                    if visited.insert(q) { pending.push(q); }
                } else if voxels.contains_key(&q) {
                    anchored = true;
                }
            }
        }
        if !anchored { return false; }
    }
    true
}

//从剩余实体沿相邻开口扩展，筛出仍然附着在建筑结构上的门窗格。
fn anchored_portal_cells(voxels: &HashMap<IVec3, DraftVoxel>, fill: &HashMap<IVec3, DraftVoxel>) -> HashSet<IVec3> {
    let mut anchored = HashSet::new();
    let mut pending = Vec::new();
    for &p in fill.keys() {
        if super::blocks::NEIGHBORS.iter().any(|&dir| voxels.contains_key(&(p + dir))) {
            anchored.insert(p);
            pending.push(p);
        }
    }
    while let Some(p) = pending.pop() {
        for dir in super::blocks::NEIGHBORS {
            let q = p + dir;
            if fill.contains_key(&q) && anchored.insert(q) { pending.push(q); }
        }
    }
    anchored
}

impl DraftSnapshot {
    //回填不再被门窗占用的原墙格，并同步恢复山墙画刷记录。
    fn restore_portal_cell(&mut self, p: IVec3, v: DraftVoxel, before: &BuildingDraft) {
        if let Some(r) = self.roofs.iter_mut().find(|r| r.structure == v.structure)
            && let Some(old) = before.roofs.iter().find(|old| old.structure == v.structure) {
            r.uncover_wall(p, &v, Some(old));
        }
        self.voxels.insert(p, v);
    }

    //同一个切口可以跨越不同结构。等整座建筑重排完成，再按旋转后的切口一次性决定去留。
    pub(super) fn reflow_fixtures(&mut self, before: &BuildingDraft, brushes: &mut BrushCache,
        assets: &AssetDatabase, terrain: &sh_sim::VoxelWorld) -> Result<(), &'static str> {
        //已移除的屋顶或墙体不能继续承托门窗，也不能把旧墙格错误回填进草图。
        self.layout.portal_fill.retain(|_, v| {
            let live_roof = !before.roofs.iter().any(|r| r.structure == v.structure)
                || self.roofs.iter().any(|r| r.structure == v.structure);
            let live_wall = !before.layout.walls.iter().any(|w| w.belongs(v.structure))
                || self.layout.walls.iter().any(|w| w.belongs(v.structure));
            live_roof && live_wall
        });
        roof::compose(before, self, brushes, assets);
        let mut cuts = HashSet::new();
        let mut overlap = false;
        self.fixtures.retain(|f| {
            if !f.wall_mounted { return true; }
            let Some(spec) = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                .filter(|s| s.portal_cut.is_some()) else { return true };
            //先按实际切口去重，避免多方盒重叠格被误判为门窗互叠。
            let cells: HashSet<_> = spec.fixture_cells(f.rotation_deg).map(|d| f.local_pos + d).collect();
            if !cells.iter().all(|p| self.voxels.get(p).or_else(|| self.layout.portal_fill.get(p))
                .is_some_and(|v| supports_portal(v.kind))) {
                return false;
            }
            for p in cells { overlap |= !cuts.insert(p); }
            true
        });
        if overlap { return Err("两扇门窗的开口会重叠，请先移开其中一件"); }

        //未重建的另一半墙面也要回填。只有本次仍被门窗占用的格子继续隐藏。
        for (p, v) in std::mem::take(&mut self.layout.portal_fill) {
            if self.voxels.contains_key(&p) { return Err("移动后门窗背面的墙体和其他结构相交"); }
            if cuts.remove(&p) {
                self.layout.portal_fill.insert(p, v);
                continue;
            }
            self.restore_portal_cell(p, v, before);
        }
        for p in cuts {
            let v = self.voxels.remove(&p).unwrap();
            if let Some(r) = self.roofs.iter_mut().find(|r| r.structure == v.structure) {
                r.record_edit(p, &v, false);
            }
            self.layout.portal_fill.insert(p, v);
        }

        //整块独立结构被挖空后，不与剩余实体相邻的悬空门窗需移除并回填其墙格。
        if !self.layout.portal_fill.is_empty() {
            let anchored = anchored_portal_cells(&self.voxels, &self.layout.portal_fill);
            if anchored.len() < self.layout.portal_fill.len() {
                let mut kept = HashSet::new();
                self.fixtures.retain(|f| {
                    if !f.wall_mounted { return true; }
                    let Some(spec) = assets.resources.find(&f.uri)
                        .and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                        .filter(|s| s.portal_cut.is_some()) else { return true };
                    let ok = spec.fixture_cells(f.rotation_deg).all(|d| anchored.contains(&(f.local_pos + d)));
                    if ok {
                        kept.extend(spec.fixture_cells(f.rotation_deg).map(|d| f.local_pos + d));
                    }
                    ok
                });
                for (p, v) in std::mem::take(&mut self.layout.portal_fill) {
                    if kept.contains(&p) {
                        self.layout.portal_fill.insert(p, v);
                    } else {
                        self.restore_portal_cell(p, v, before);
                    }
                }
            }
        }

        //挤在一起的两件配件须由玩家处理，不能因其中一件失去承托就把它静默移除。
        let mut occupied = HashMap::new();
        for (i, f) in self.fixtures.iter().enumerate() {
            let Some(spec) = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                else { continue };
            for d in spec.fixture_cells(f.rotation_deg) {
                if occupied.insert(f.local_pos + d, i).is_some_and(|other| other != i) {
                    return Err("配件与已有门窗或家具重叠");
                }
            }
        }

        //只保留仍由墙面或有效窗框承托的挂件。
        let windows: Vec<_> = self.fixtures.iter().filter_map(|f| f.window_frame(&assets.resources)).collect();
        self.fixtures.retain(|f| {
            let Some(spec) = assets.resources.find(&f.uri).and_then(|id| assets.resources.get(id).meta.furniture.as_ref())
                else { return true };
            if f.wall_mounted && spec.portal_cut.is_some() { return true; }
            if spec.fixture_cells(f.rotation_deg).any(|d| self.voxels.contains_key(&(f.local_pos + d))) {
                return true;
            }
            spec.fixture_support(f.rotation_deg, f.support_normal())
                .all(|d| super::fixtures::supported(&self.voxels, terrain, f.local_pos + d, f.support_normal(), spec, &windows))
        });
        Ok(())
    }
}

impl BuildingDraft {
    //自由落笔和挖孔已经在预览副本中完成，无屋顶时也要同步核对门窗与配件承托。
    pub(crate) fn reflow_preview(&mut self, before: &BuildingDraft, brushes: &mut BrushCache,
        assets: &AssetDatabase, terrain: &sh_sim::VoxelWorld) -> Result<(), &'static str> {
        if self.roofs.is_empty() && self.fixtures.is_empty() && self.layout.portal_fill.is_empty() { return Ok(()); }
        let count = self.fixtures.len();
        let mut next = DraftSnapshot {
            layout: std::mem::take(&mut self.layout),
            base_ground_y: self.base_ground_y,
            floor_offset: self.floor_offset,
            voxels: std::mem::take(&mut self.voxels),
            roofs: std::mem::take(&mut self.roofs),
            fixtures: std::mem::take(&mut self.fixtures),
        };
        let result = next.reflow_fixtures(before, brushes, assets, terrain);
        self.layout = next.layout;
        self.voxels = next.voxels;
        self.roofs = next.roofs;
        self.fixtures = next.fixtures;
        result?;
        let removed = count - self.fixtures.len();
        if removed > 0 {
            self.selected_fixtures.clear();
            self.feedback = Some(format!("有 {removed} 件配件失去承托，已从草图移除，可撤销"));
        }
        Ok(())
    }

    //按命中的侧面旋转切口，手绘方块和交点柱也能承托门窗。
    pub(super) fn portal_at(&self, hit: VoxelRayHit, uri: &str, spec: &sh_assets::vanilla::items::FurnitureSpec,
        resources: &ResourceCatalog) -> Result<BlueprintFixture, &'static str> {
        let normal = hit.normal;
        let rotation_deg = sh_assets::vanilla::fixtures::wall_rotation(normal)
            .ok_or("请从侧面点选要安装门窗的墙面")?;
        //只检查实际切口格与其他配件占地及支撑格的冲突。
        let cuts: HashSet<_> = spec.fixture_cells(rotation_deg).map(|d| hit.cell + d).collect();
        if cuts.is_empty() {
            return Err("缺少门窗的有效切口范围");
        }
        for f in &self.fixtures {
            let Some(other) = resources.find(&f.uri).and_then(|id| resources.get(id).meta.furniture.as_ref())
                else { return Err("已有配件缺少摆放数据") };
            if other.fixture_cells(f.rotation_deg).any(|d| cuts.contains(&(f.local_pos + d))) {
                return Err("门窗位置已有配件");
            }
            if !(f.wall_mounted && other.portal_cut.is_some())
                && !(spec.is_window && other.placeable_on_windows && f.support_normal().abs() == normal.abs())
                && other.fixture_support(f.rotation_deg, f.support_normal()).any(|d| cuts.contains(&(f.local_pos + d)))
            {
                return Err("开洞会让已有配件失去支撑，请先移开配件");
            }
        }
        for &p in &cuts {
            let wall = self.voxels.get(&p).ok_or("切口超出墙面或与现有开口重叠")?;
            if !supports_portal(wall.kind) {
                return Err("请在墙面、立柱或方块上安装门窗");
            }
        }
        //按整扇门窗的正面检查净空，旋转宽窗时两侧也不能埋进相邻墙体。
        if cuts.iter().any(|&p| !cuts.contains(&(p + normal)) && self.voxels.contains_key(&(p + normal))) {
            return Err("门窗正面被其他构件挡住，请移到开阔的墙面");
        }
        if !portal_anchored(&self.voxels, &self.layout.portal_fill, &cuts) {
            return Err("开洞后需要保留支撑门窗的建筑结构");
        }
        Ok(BlueprintFixture {
            quality: self.fixture_quality,
            wall_mounted: true,
            uri: uri.into(),
            local_pos: hit.cell,
            rotation_deg,
        })
    }

    //只有嵌入墙体的门窗才开孔。落地的门窗和普通家具保留原结构。
    pub(super) fn insert_fixture(&mut self, f: BlueprintFixture, catalog: &ResourceCatalog) -> bool {
        let portal = catalog.find(&f.uri).and_then(|id| catalog.get(id).meta.furniture.as_ref())
            .filter(|spec| spec.portal_cut.is_some());
        if let Some(spec) = portal.filter(|_| f.wall_mounted) {
            let cells: HashSet<_> = spec.fixture_cells(f.rotation_deg).map(|d| f.local_pos + d).collect();
            for p in cells {
                self.layout.portal_fill.insert(p, self.voxels[&p].clone());
                self.cut_voxel(p);
            }
        }
        self.fixtures.push(f);
        self.feedback = None;
        self.mesh_dirty = true;
        portal.is_some()
    }
}
