use super::{AssetDatabase, BrushCache, BuildVoxelKind, BuildingDraft, DraftVoxel, HashMap, HashSet, IVec2, IVec3, Roof};
use super::super::draft::DraftSnapshot;

impl Roof {
    //只在同高楼板部分盖住屋面时重算挑檐范围。
    fn exposed_eaves(&self, voxels: &HashMap<IVec3, DraftVoxel>) -> Option<HashSet<IVec2>> {
        if !self.cells.iter().any(|&p| floor_at(voxels, p, self.y)) { return None; }
        let exposed: HashSet<_> = self.cells.iter().copied()
            .filter(|&p| !floor_at(voxels, p, self.y)).collect();
        Some(self.cfg.footprint(&exposed).collect())
    }
}

//判断指定列在给定高度是否存在楼板。
fn floor_at(voxels: &HashMap<IVec3, DraftVoxel>, p: IVec2, y: i32) -> bool {
    voxels.get(&IVec3::new(p.x, y, p.y)).is_some_and(|v| v.kind == BuildVoxelKind::Floor)
}

//记录单列内屋面占据的高度区间，区分轮廓主体、挑檐以及内部区域。
#[derive(Clone, Copy)]
struct ColumnSpan {
    roof: u32,
    low: i32,
    high: i32,
    in_cells: bool,
    interior: bool,
}

//只重排发生变化的列，避免推拉一面墙时把模板其他屋面的瓦色、遮挡和开口一并重算。
pub(in super::super) fn compose(before: &BuildingDraft, next: &mut DraftSnapshot, brushes: &mut BrushCache, assets: &AssetDatabase) {
    let DraftSnapshot { voxels, roofs, layout, .. } = next;
    let Some(base) = roofs.iter().map(|r| r.y + r.cfg.y_offset.min(0)).min() else { return };
    let xz = |p: IVec3| IVec2::new(p.x, p.z);
    let ids: HashSet<_> = roofs.iter().map(|r| r.structure).collect();
    voxels.retain(|_, v| !ids.contains(&v.structure));
    let same: HashSet<_> = roofs.iter().filter(|r| before.roofs.contains(r)).map(|r| r.structure).collect();
    let mut changed = HashSet::new();
    for (&p, v) in &before.voxels {
        if p.y >= base && !same.contains(&v.structure) && !voxels.get(&p).is_some_and(|n| n.kind == v.kind) {
            changed.insert(xz(p));
        }
    }
    for (&p, v) in voxels.iter() {
        if p.y >= base && !before.voxels.get(&p).is_some_and(|old| old.kind == v.kind && !same.contains(&old.structure)) {
            changed.insert(xz(p));
        }
    }
    //门窗切口增删或移动时也重排对应列，避免原窗口位残留空洞或屋面穿入新窗口。
    for &p in before.layout.portal_fill.keys().chain(layout.portal_fill.keys()) {
        if p.y < base { continue; }
        let owner = |v: &DraftVoxel| (v.structure, v.kind);
        if before.layout.portal_fill.get(&p).map(owner) != layout.portal_fill.get(&p).map(owner) {
            changed.insert(xz(p));
        }
    }
    //变动和移除屋面的新旧占地都纳入重排，让原先被遮住或切出天窗的邻屋面恢复。
    for roof in before.roofs.iter().chain(roofs.iter()).filter(|r| !same.contains(&r.structure)) {
        changed.extend(roof.footprint());
    }
    //同高楼板局部盖住或露出轮廓格时，同步重排对应的挑檐范围。
    for roof in roofs.iter().filter(|r| same.contains(&r.structure)) {
        let toggled: HashSet<_> = roof.cells.iter().copied()
            .filter(|&p| floor_at(&before.voxels, p, roof.y) != floor_at(voxels, p, roof.y))
            .collect();
        if !toggled.is_empty() {
            changed.extend(roof.cfg.footprint(&toggled));
        }
    }
    //受影响的山墙先恢复完整形状。旧窗口所在列即使已离开屋面，也不能保留原来的填充格。
    layout.portal_fill.retain(|&p, v| {
        if !ids.contains(&v.structure) || (same.contains(&v.structure) && !changed.contains(&xz(p))) {
            return true;
        }
        let roof = roofs.iter_mut().find(|r| r.structure == v.structure).unwrap();
        if let Some(old) = before.roofs.iter().find(|r| r.structure == v.structure) {
            roof.uncover_wall(p, v, Some(old));
        }
        false
    });
    for (&p, v) in &before.voxels {
        if same.contains(&v.structure) && !changed.contains(&xz(p)) { voxels.insert(p, v.clone()); }
    }
    if changed.is_empty() { return; }
    //保留原始瓦顶高度，即使手工开了天窗也不让下层瓦片堵住开口。
    let mut spans: HashMap<IVec2, Vec<ColumnSpan>> = HashMap::new();
    let mut pending = Vec::new();
    for roof in roofs {
        let unchanged = same.contains(&roof.structure);
        if unchanged && !roof.footprint().any(|p| changed.contains(&p)) { continue; }
        let exposed = roof.exposed_eaves(voxels);
        if exposed.as_ref().is_some_and(HashSet::is_empty) { continue; }
        let visible = |col: &IVec2| changed.contains(col) && exposed.as_ref().is_none_or(|cols| cols.contains(col));
        let (stamp, tops) = roof.shape_with_tops(brushes, assets);
        if !unchanged {
            roof.wall_edits.retain(|p, _| stamp.get(p)
                .is_some_and(|v| matches!(v.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column)
                    || roof.flat_brush && p.y > roof.y && v.kind == BuildVoxelKind::Roof));
        }
        let finished = roof.finish_details(stamp);
        if finished.is_empty() { continue; }
        let bottom = roof.y + roof.cfg.y_offset.min(0);
        let blocked = |col, top| (bottom..=top).any(|y| floor_at(voxels, col, y));
        for (&col, &top) in &tops {
            if !visible(&col) || blocked(col, top) { continue; }
            let in_cells = roof.cells.contains(&col);
            let low = if in_cells || roof.flat_brush { bottom } else { top };
            spans.entry(col).or_default().push(ColumnSpan {
                roof: roof.structure,
                low,
                high: top,
                in_cells,
                interior: in_cells && top > bottom && roof.gable_normal(col) == IVec2::ZERO,
            });
        }
        for (p, tile) in finished {
            let col = xz(p);
            if !visible(&col) || voxels.contains_key(&p) || layout.portal_fill.contains_key(&p)
                || blocked(col, p.y) { continue; }
            let my_top = tops.get(&col).copied().unwrap_or(p.y);
            pending.push((p, tile, my_top, roof.cells.contains(&col)));
        }
    }
    //主体遮住低处屋面、同高挑檐和内侧山墙。挑檐下方仍能容纳相邻建筑的墙和瓦片。
    for (p, tile, my_top, in_cells) in pending {
        let is_gable = in_cells && p.y < my_top
            && matches!(tile.kind, BuildVoxelKind::Wall | BuildVoxelKind::Column);
        let covered = spans.get(&xz(p)).is_some_and(|column| column.iter().any(|other| {
            if other.roof == tile.structure { return false; }
            if other.in_cells {
                if my_top < other.high {
                    other.low <= p.y && p.y <= other.high
                } else if my_top == other.high {
                    (!in_cells && other.low <= p.y)
                        || (is_gable && other.interior && other.low <= p.y && p.y < other.high)
                } else {
                    false
                }
            } else {
                !in_cells && my_top < other.high && other.low - 1 <= p.y && p.y <= other.high
            }
        }));
        if covered { continue; }
        voxels.insert(p, tile);
    }
}
