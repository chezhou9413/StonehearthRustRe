use std::collections::{HashMap, HashSet};

use glam::{IVec2, IVec3};
use sh_assets::{AssetDatabase, building_template::{BlueprintFixture, BuildVoxelKind as Kind, GridTransform}};

use super::BuildingDraft;

impl BuildingDraft {
    //共墙、转角柱和相邻房间的共用楼板边由两侧房间共同承托。
    pub(super) fn supporters_at(&self, p: IVec3) -> Vec<u32> {
        let Some(v) = self.voxels.get(&p) else { return Vec::new() };
        let mut owners = Vec::new();
        let mut push = |id: u32| {
            if !owners.contains(&id) { owners.push(id); }
        };
        match v.kind {
            Kind::Floor => {
                let y = p.y + 1;
                for d in [IVec3::ZERO, -IVec3::X, -IVec3::Z, -IVec3::X - IVec3::Z] {
                    if let Some(&id) = self.layout.tiles.get(&(IVec3::new(p.x, y, p.z) + d)) { push(id); }
                }
            }
            Kind::Wall | Kind::Column => {
                for w in &self.layout.walls {
                    if w.free || !w.contains(p) { continue; }
                    push(w.owner);
                    if let Some(peer) = w.peer {
                        let peer_height = w.peer_side.as_ref().map_or(w.height, |s| s.height);
                        if p.y < w.a.y + peer_height { push(peer); }
                    }
                }
            }
            _ => {}
        }
        if !owners.contains(&v.structure) { owners.push(v.structure); }
        owners
    }

    //按挂件朝向区分共墙两侧的归属，多段同向墙共用的转角柱归两侧共同承托。
    pub(super) fn wall_face_supporters(&self, backing: IVec3, normal: IVec3) -> Vec<u32> {
        let Some(v) = self.voxels.get(&backing).or_else(|| self.layout.portal_fill.get(&backing)) else { return Vec::new() };
        let mut owners = Vec::new();
        let mut push = |id: u32| {
            if !owners.contains(&id) { owners.push(id); }
        };
        if matches!(v.kind, Kind::Wall | Kind::Column)
            && self.layout.walls.iter().any(|w| !w.free && w.belongs(v.structure))
        {
            for w in &self.layout.walls {
                if w.free || !w.contains(backing) || w.normal.abs() != normal.abs() { continue; }
                if let Some(peer) = w.peer && normal.dot(w.normal) > 0 {
                    let peer_height = w.peer_side.as_ref().map_or(w.height, |s| s.height);
                    if backing.y < w.a.y + peer_height {
                        push(peer);
                        continue;
                    }
                }
                push(w.owner);
            }
        }
        if owners.is_empty() { owners.push(v.structure); }
        owners
    }

    //列出配件每个支撑点对应的草图承托集合，落在纯地形上的支撑点为空。
    pub(super) fn fixture_support_sets(&self, f: &BlueprintFixture, assets: &AssetDatabase) -> Option<Vec<Vec<u32>>> {
        let spec = assets.resources.find(&f.uri)
            .and_then(|id| assets.resources.get(id).meta.furniture.as_ref())?;
        if f.wall_mounted && spec.portal_cut.is_some() {
            let mut sets = Vec::new();
            for d in spec.fixture_cells(f.rotation_deg) {
                let Some(v) = self.layout.portal_fill.get(&(f.local_pos + d)) else { return None };
                sets.push(vec![v.structure]);
            }
            return Some(sets);
        }
        let normal = f.support_normal();
        let sets = spec.fixture_support(f.rotation_deg, normal).map(|d| {
            let p = f.local_pos + d;
            if f.wall_mounted { self.wall_face_supporters(p, normal) } else { self.supporters_at(p) }
        }).collect();
        Some(sets)
    }

    //所有支撑点共享同一变换且至少有一处完全随选区移动时，整件配件只应用一次变换。
    pub(super) fn fixture_transform(&self, f: &BlueprintFixture, transforms: &HashMap<u32, GridTransform>,
                                    assets: &AssetDatabase) -> Option<GridTransform> {
        let Some(sets) = self.fixture_support_sets(f, assets) else {
            return self.parent_of(f, assets).and_then(|id| transforms.get(&id).copied());
        };
        if sets.is_empty() || sets.iter().any(Vec::is_empty) { return None; }
        let t = sets.iter().find_map(|owners| {
            let first = *transforms.get(&owners[0])?;
            owners.iter().all(|id| transforms.get(id) == Some(&first)).then_some(first)
        })?;
        sets.iter().all(|owners| owners.iter().any(|id| transforms.get(id) == Some(&t))).then_some(t)
    }

    //任一草图支撑点的全部归属均被移除时一并取下配件，仍由邻室或地形承托则保留。
    pub(super) fn fixture_loses_support(&self, f: &BlueprintFixture, parts: &HashSet<u32>,
                                        assets: &AssetDatabase) -> bool {
        if let Some(sets) = self.fixture_support_sets(f, assets) {
            return sets.iter().any(|owners| !owners.is_empty() && owners.iter().all(|id| parts.contains(id)));
        }
        self.parent_of(f, assets).is_some_and(|id| parts.contains(&id))
    }


    //整体移动或连带拆除时，同一对构件只记一次承托关系。
    pub(super) fn extend_dependent(&self, parts: &mut HashSet<u32>, floors: &HashMap<u32, i32>, terrain: &sh_sim::VoxelWorld) {
        let mut grounded = HashSet::new();
        let mut below = HashMap::<u32, HashSet<u32>>::new();
        let mut sides = HashMap::<u32, HashSet<u32>>::new();
        let roofs: HashMap<_, _> = self.roofs.iter().map(|r| (r.structure, &r.cells)).collect();
        let link = |map: &mut HashMap<u32, HashSet<u32>>, id: u32, p: IVec3| {
            if self.voxels.get(&p).is_none_or(|v| v.structure == id) { return; }
            let owners = self.supporters_at(p);
            if owners.contains(&id) { return; }
            for owner in owners {
                if floors.contains_key(&id) && floors.get(&id) == floors.get(&owner) { continue; }
                map.entry(id).or_default().insert(owner);
            }
        };
        for (&p, v) in &self.voxels {
            let id = v.structure;
            if roofs.get(&id).is_some_and(|cells| !cells.contains(&IVec2::new(p.x, p.z))) { continue; }
            let foot = p - IVec3::Y;
            if terrain.fixture_support_at(foot) { grounded.insert(id); }
            link(&mut below, id, foot);
            if v.kind == Kind::Block {
                for dir in [IVec3::X, -IVec3::X, IVec3::Z, -IVec3::Z] {
                    link(&mut sides, id, p + dir);
                }
            }
        }
        //无山墙的坡顶仍由轮廓下方的墙线承托，伸出的挑檐不算支点。
        for r in &self.roofs {
            for p in &r.cells {
                link(&mut below, r.structure, IVec3::new(p.x, r.y - 1, p.y));
            }
        }
        for (id, lateral) in sides {
            if !grounded.contains(&id) { below.entry(id).or_insert(lateral); }
        }
        let mut above = HashMap::<u32, Vec<u32>>::new();
        for (&id, supports) in &below {
            for &owner in supports { above.entry(owner).or_default().push(id); }
        }
        //先找所有受影响的构件，再从保留的支点向上传播。互相贴靠的悬空方块不能彼此自撑。
        let mut affected = parts.clone();
        let mut pending: Vec<_> = parts.iter().copied().collect();
        while let Some(id) = pending.pop() {
            for &other in above.get(&id).into_iter().flatten() {
                if affected.insert(other) { pending.push(other); }
            }
        }
        for &id in &affected {
            if parts.contains(&id) { continue; }
            if grounded.contains(&id) || below.get(&id).is_some_and(|list| list.iter().any(|p| !affected.contains(p))) {
                pending.push(id);
            }
        }
        while let Some(id) = pending.pop() {
            if parts.contains(&id) || !affected.remove(&id) { continue; }
            pending.extend(above.get(&id).into_iter().flatten().copied());
        }
        parts.extend(affected);
    }
}
