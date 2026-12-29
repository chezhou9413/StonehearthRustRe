use sh_assets::i18n as lang;
use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind, WallView}};
use std::collections::{HashMap, HashSet};

use super::draft::{BuildingDraft, DraftSnapshot, DraftVoxel};
use super::layout::Wall;

impl BuildingDraft {
    //给同层的房间重新分配楼板。保留原有的涂色和楼梯井，新增位置从本房间的地板取样。
    pub(super) fn rebuild_floors(&self, next: &mut DraftSnapshot, y: i32, floor: &str,
                                assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        self.rebuild_floors_with_origins(next, y, floor, &HashMap::new(), assets, cache)
    }

    //房间拆分后按原结构号保留原有地板漆色、楼梯井与贯穿楼梯，新增位置从原房间地板取样。
    pub(super) fn rebuild_floors_with_origins(
        &self,
        next: &mut DraftSnapshot,
        y: i32,
        floor: &str,
        origins: &HashMap<u32, u32>,
        assets: &AssetDatabase,
        cache: &mut BrushCache,
    ) -> Result<(), &'static str> {
        self.rebuild_floors_with_maps(next, y, floor, origins, &HashMap::new(), assets, cache)
    }

    //只有归属延续自同一房间的楼板格才继承旧材质与开孔，避免移除邻室后串用邻室楼板。
    #[allow(clippy::too_many_arguments)]
    fn rebuild_floors_with_maps(
        &self,
        next: &mut DraftSnapshot,
        y: i32,
        floor: &str,
        origins: &HashMap<u32, u32>,
        merged: &HashMap<u32, u32>,
        assets: &AssetDatabase,
        cache: &mut BrushCache,
    ) -> Result<(), &'static str> {
        let old = self.layout.floors(y);
        let new = next.layout.floors(y);
        for (p, id) in &old {
            if !new.contains_key(p) && next.voxels.get(p).is_some_and(|v| v.structure == *id && v.kind == Kind::Floor) {
                next.voxels.remove(p);
            }
        }
        let mut bounds = HashMap::<u32, IVec3>::new();
        for (&p, &id) in &new {
            let origin = bounds.entry(id).or_insert(p);
            *origin = (*origin).min(p);
        }
        let mut cells: Vec<_> = new.into_iter().collect();
        cells.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
        let mut floors = HashMap::new();
        for (p, id) in cells {
            let origin = bounds[&id];
            if old.get(&p) == Some(&id) { continue; }
            let base = origins.get(&id).copied().unwrap_or(id);
            let same_origin = old.get(&p).is_some_and(|&prev| merged.get(&prev).copied().unwrap_or(prev) == base);
            if let Some(voxel) = next.voxels.get_mut(&p) {
                if voxel.kind == Kind::Floor && old.contains_key(&p) {
                    if same_origin {
                        voxel.structure = id;
                        continue;
                    }
                } else if same_origin {
                    continue;
                } else if !next.roofs.iter().any(|r| r.structure == voxel.structure) {
                    return Err(lang::tr("client.build_editor.floor_intersects_existing_walls_stairs"));
                }
            } else if same_origin {
                continue;
            }
            let (brush, mat) = *floors.entry(id).or_insert_with(|| {
                let brush = self.voxels.iter().filter(|(_, v)| v.structure == base && v.kind == Kind::Floor)
                    .min_by_key(|(p, _)| (p.y, p.z, p.x)).map_or(floor, |(_, v)| v.brush.as_str());
                (brush, assets.brushes.material_for_brush(brush, Kind::Floor))
            });
            let local = p - origin;
            let color = cache.sample_color(&assets.vfs, &assets.registry, brush, local.x, 0, local.z, [0.24, 0.16, 0.10]);
            next.voxels.insert(p, DraftVoxel {
                structure: id, color, kind: Kind::Floor, mat,
                wall: WallView::default(), brush: brush.to_owned(),
            });
        }
        Ok(())
    }
}

//房间边界与内部一起提交。普通绘制划出新房间，扩建则消除和原房间之间的隔墙。
#[allow(clippy::too_many_arguments)]
pub fn apply_room_stroke(
    draft: &mut BuildingDraft, cache: &mut BrushCache, assets: &AssetDatabase, min: IVec2, max: IVec2,
    base_y: i32, height: i32, wall: &str, column: &str, floor: &str, with_door: bool, door_uri: &str,
    fuse: bool, terrain: &sh_sim::VoxelWorld,
) -> Result<(), &'static str> {
    if min.x >= max.x || min.y >= max.y { return Err(lang::tr("client.build_editor.room_must_wide_deep")); }
    let y = base_y + 1;
    let a = IVec3::new(min.x, y, min.y);
    let b = IVec3::new(max.x, y, max.y);
    let mut next = draft.snapshot();
    let mut joined = HashSet::new();
    if fuse {
        for (&p, &id) in &next.layout.tiles {
            if p.y != y { continue; }
            let overlap_x = (min.x..max.x).contains(&p.x);
            let overlap_z = (min.y..max.y).contains(&p.z);
            if overlap_x && (min.y - 1..=max.y).contains(&p.z)
                || overlap_z && (min.x - 1..=max.x).contains(&p.x)
            {
                joined.insert(id);
            }
        }
    }
    let owner = joined.iter().copied().min().unwrap_or_else(|| draft.next_structure());
    let mut merged = HashMap::new();
    if joined.len() > 1 {
        for &id in &joined {
            if id != owner { merged.insert(id, owner); }
        }
        for id in next.layout.tiles.values_mut() {
            if joined.contains(id) { *id = owner; }
        }
        //原有外墙一并改属合并后的房间，保留两间房不同的外墙材质。
        for edge in &mut next.layout.walls {
            if joined.contains(&edge.owner) { edge.owner = owner; }
            if edge.peer.is_some_and(|id| joined.contains(&id)) { edge.peer = Some(owner); }
        }
    }
    for z in min.y..max.y {
        for x in min.x..max.x { next.layout.tiles.insert(IVec3::new(x, y, z), owner); }
    }
    let mut next_id = super::room_split::next_structure_id(draft, &next);
    let mut origins = HashMap::new();
    next.layout.split_disconnected(y, &mut next_id, &mut origins);
    let hint = Wall {
        a, b: IVec3::new(b.x, y, a.z), owner, peer: None, peer_side: None, free: false, normal: -IVec3::Z,
        view_normal: None,
        height, brush: wall.into(), column: column.into(),
    };
    next.layout.outline_with_origins(y, &hint, &origins);
    next.layout.merge_room_splits(y, |id| id == owner);
    draft.rebuild_floors_with_maps(&mut next, y, floor, &origins, &merged, assets, cache)?;
    draft.rebuild_walls_with_maps(&mut next, y, None, &origins, &merged, assets, cache)?;
    if with_door && let Some(spec) = assets.resources.find(door_uri)
        .and_then(|id| assets.resources.get(id).meta.furniture.as_ref()).filter(|s| s.portal_cut.is_some())
    {
        let center = IVec3::new((a.x + b.x) / 2, y, b.z);
        let cut: Vec<_> = spec.fixture_cells(180).map(|d| center + d).collect();
        if !cut.is_empty() && cut.iter().all(|p| !draft.layout.portal_fill.contains_key(p) && next.voxels.get(p).is_some_and(|v|
            v.structure == owner && v.kind == Kind::Wall && v.wall.normal == [0, 1]))
        {
            next.fixtures.push(sh_assets::building_template::BlueprintFixture {
                wall_mounted: true,
                uri: door_uri.into(), local_pos: center, rotation_deg: 180, quality: None,
            });
        }
    }
    draft.finish_part_edit(next, owner, terrain, assets, cache)?;
    draft.select_part(None);
    Ok(())
}
