use sh_assets::i18n as lang;
use std::collections::{HashMap, HashSet};
use glam::IVec3;
use sh_assets::{AssetDatabase, building_template::{BrushCache, BuildVoxelKind as Kind, GridTransform}};

use super::{BuildingDraft, draft::{DraftSnapshot, DraftVoxel}};

impl BuildingDraft {
    //整组选中的房间、楼梯和上层结构一次移出，再写入新位置，避免互相挡住。
    pub(super) fn translate_parts(&self, next: &mut DraftSnapshot, parts: &HashSet<u32>, delta: IVec3,
                                 assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let transforms = parts.iter().map(|&id| (id, GridTransform::new(0, delta))).collect();
        self.transform_parts(next, &transforms, assets, cache)
    }

    //各层以旧草图为坐标基准。被两个房间共同托住的结构也只搬一次。
    pub(super) fn move_structures(&self, next: &mut DraftSnapshot, shifts: &HashMap<u32, IVec3>,
                                  assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        let transforms = shifts.iter().map(|(&id, &delta)| (id, GridTransform::new(0, delta))).collect();
        self.transform_parts(next, &transforms, assets, cache)
    }

    //先处理房间拓扑，再按每件的原坐标找回材质、门窗和家具。
    pub(super) fn transform_parts(&self, next: &mut DraftSnapshot, transforms: &HashMap<u32, GridTransform>,
                                  assets: &AssetDatabase, cache: &mut BrushCache) -> Result<(), &'static str> {
        if transforms.is_empty() { return Ok(()); }
        let mut next_id = super::room_split::next_structure_id(self, next);
        let (levels, origins) = next.layout.transform(transforms, &mut next_id)?;
        let rooms: HashSet<_> = self.layout.tiles.iter().filter_map(|(p, &id)|
            levels.contains(&p.y).then_some(id)).collect();
        let roofs: HashSet<_> = next.roofs.iter().map(|r| r.structure).collect();
        //这些房间即将根据新轮廓重写，旧切口不能在房间被裁去的地方留下墙格。
        next.layout.portal_fill.retain(|_, v| !rooms.contains(&v.structure));
        next.voxels.retain(|_, v| !rooms.contains(&v.structure)
            && !transforms.contains_key(&v.structure) && !roofs.contains(&v.structure));
        for (&p, v) in &self.voxels {
            let Some(t) = transforms.get(&v.structure) else { continue };
            if rooms.contains(&v.structure) || roofs.contains(&v.structure) { continue; }
            let cell = DraftVoxel { wall: t.view(v.wall), ..v.clone() };
            if next.voxels.insert(t.point(p), cell).is_some() { return Err(lang::tr("client.build_editor.adjustment_will_intersect_other_floors")); }
        }
        for r in &mut next.roofs {
            if let Some(&t) = transforms.get(&r.structure) { r.transform(t); }
        }
        for (f, old) in next.fixtures.iter_mut().zip(&self.fixtures) {
            //前序局部推墙或调高已移动的配件不再叠加本次整件位移。
            if f.local_pos != old.local_pos || f.rotation_deg != old.rotation_deg { continue; }
            if let Some(t) = self.fixture_transform(old, transforms, assets) {
                t.fixture(f, &assets.resources);
            }
        }
        if levels.is_empty() { return Ok(()); }

        //四个方格共用的楼板顶点按新归属只生成一次。原本挖空的楼梯井继续留空。
        let orig = |id: u32| origins.get(&id).copied().unwrap_or(id);
        let transform = |id: u32| transforms.get(&orig(id)).copied().unwrap_or_default();
        let mut old = HashMap::new();
        let mut new = HashMap::new();
        for &y in &levels {
            for (p, id) in next.layout.floors(y) {
                let Some(v) = self.voxels.get(&transform(id).source(p)).filter(|v| v.kind == Kind::Floor) else { continue };
                if next.voxels.insert(p, DraftVoxel { structure: id, ..v.clone() }).is_some() {
                    return Err(lang::tr("client.build_editor.moving_floor_intersects_other_structures"));
                }
            }
            old.extend(self.layout.posts(y));
            new.extend(next.layout.posts(y).into_iter().filter(|(_, post)| !next.layout.walls[post.index].free));
        }
        for (foot, post) in new {
            let w = &next.layout.walls[post.index];
            //原共墙的门窗只归原墙主人。新相接的两面墙先取移动一侧的漆色和开孔。
            let previous = [Some(w.owner), w.peer].into_iter().flatten().filter_map(|side| {
                let base = orig(side);
                let t = transform(side);
                let src = t.source(foot);
                let before = old.get(&src)?;
                let edge = &self.layout.walls[before.index];
                if edge.free || before.pillar != post.pillar { return None; }
                if edge.peer == Some(orig(w.owner)) || w.peer.map(orig) == Some(edge.owner) { return None; }
                if post.pillar {
                    if !edge.belongs(base) { return None; }
                } else if edge.owner != base || t.direction(edge.step()).abs() != w.step() {
                    return None;
                }
                Some((src, edge))
            }).max_by_key(|(_, edge)| (transforms.contains_key(&edge.owner), edge.owner == orig(w.owner)));
            self.write_post(next, foot, post, previous, assets, cache)?;
        }
        Ok(())
    }
}
