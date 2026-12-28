use sh_assets::i18n as lang;
use std::collections::{BTreeSet, HashMap, HashSet};

use glam::IVec3;
use sh_assets::building_template::{
    BlueprintFixture, BlueprintVoxel, BrushCatalog, BuildVoxelKind, design::{Design, DraftVoxel, Part, RoofPlan},
};
use sh_sim::{ConstructionPhase, ConstructionSite};

use super::{BuildingDraft, layout::Layout, roof::Roof};

impl BuildingDraft {
    //分段后的施工格只保存一次。单独刷过的格子另外记下画刷，重复换色时仍能取回原图案。
    pub(super) fn compile_design(&self, origin: IVec3, voxels: &[BlueprintVoxel]) -> Design {
        let mut plan = Design {
            ground: self.base_ground_y.unwrap_or(origin.y),
            tiles: self.layout.tiles.iter().map(|(&p, &owner)| (p, owner)).collect(),
            walls: self.layout.walls.clone(),
            stairs: self.layout.stairs.iter().map(|(&id, f)| (id, f.clone())).collect(),
            portal_fill: self.layout.portal_fill.iter().map(|(&p, v)| (p, v.clone())).collect(),
            roofs: self.roofs.iter().map(|r| RoofPlan {
                structure: r.structure, y: r.y, cfg: r.cfg.clone(), brush_turns: r.brush_turns,
                cells: r.cells.iter().copied().collect(),
                walls: r.walls.clone(), columns: r.columns.clone(), tiles: r.tiles.clone(),
                edits: r.edits.iter().map(|(&p, v)| (p, v.clone())).collect(),
                wall_edits: r.wall_edits.iter().map(|(&p, v)| (p, v.clone())).collect(),
            }).collect(),
            ..Design::default()
        };
        //草图中的格子来自散列表，保存与联机发送时按坐标排列，保留墙段和屋面的绘制次序。
        plan.tiles.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
        plan.portal_fill.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
        for roof in &mut plan.roofs {
            roof.cells.sort_unstable_by_key(|p| (p.y, p.x));
            roof.edits.sort_unstable_by_key(|(p, _)| (p.y, p.x));
            roof.wall_edits.sort_unstable_by_key(|(p, _)| (p.y, p.z, p.x));
        }
        for cell in voxels {
            let p = origin + cell.local;
            let source = &self.voxels[&p];
            let part = plan.parts.entry(cell.structure).or_insert_with(|| Part {
                owner: source.structure, brush: String::new(), column: String::new(),
            });
            let brush = if cell.kind == BuildVoxelKind::Column { &mut part.column } else { &mut part.brush };
            if brush.is_empty() { brush.clone_from(&source.brush); }
            if *brush != source.brush { plan.brush_edits.push((p, source.brush.clone())); }
        }
        plan.transform(0, -origin);
        plan
    }

    //把已落地的设计还原为手绘草图，保留房间归属、开孔、屋面参数和配件品质。
    pub fn from_site(world: &sh_sim::GameWorld, site: &ConstructionSite, brushes: &BrushCatalog) -> Result<Self, &'static str> {
        if !site.editable() { return Err(lang::tr("client.build_editor.only_edit_blueprints_have_yet")); }
        let mut plan = site.design.clone().ok_or(lang::tr("client.build_editor.blueprint_does_have_editable_component"))?;
        plan.transform(0, site.origin);
        let mut draft = Self::default();
        draft.template_name.clone_from(&site.name);
        //模板可能在房间下铺了地基或台阶，剖视从实际首层楼板开始。
        draft.base_ground_y = (!site.voxels.is_empty()).then(|| site.voxels.iter()
            .filter(|v| matches!(v.kind, BuildVoxelKind::Floor | BuildVoxelKind::Road) && v.world_cell.y >= plan.ground)
            .map(|v| v.world_cell.y).min().unwrap_or(plan.ground));
        draft.layout = Layout {
            tiles: plan.tiles.into_iter().collect(),
            walls: plan.walls,
            stairs: plan.stairs.into_iter().collect(),
            portal_fill: plan.portal_fill.into_iter().collect(),
        };
        draft.roofs = plan.roofs.into_iter().map(|r| Roof {
            structure: r.structure, y: r.y, cfg: r.cfg, cells: r.cells.into_iter().collect(),
            brush_turns: r.brush_turns, flat_brush: brushes.is_flat_roof(&r.tiles),
            walls: r.walls, columns: r.columns, tiles: r.tiles,
            edits: r.edits.into_iter().collect(), wall_edits: r.wall_edits.into_iter().collect(),
        }).collect();
        let overrides: HashMap<_, _> = plan.brush_edits.into_iter().collect();
        for v in &site.voxels {
            let part = plan.parts.get(&v.structure).ok_or(lang::tr("client.build_editor.blueprint_missing_corresponding_component_number"))?;
            let brush = overrides.get(&v.world_cell).map_or_else(|| part.brush_for(v.kind), String::as_str);
            draft.voxels.insert(v.world_cell, DraftVoxel {
                structure: part.owner, color: v.color, kind: v.kind, mat: v.mat, wall: v.wall,
                brush: brush.to_owned(),
            });
        }
        draft.assign_shared_cells();
        let mut fixtures = world.installed_fixtures(site);
        if site.phase != ConstructionPhase::Completed {
            fixtures.extend(site.fixtures.iter().filter(|f| !f.placed));
        }
        draft.fixtures = fixtures.into_iter().map(|f| BlueprintFixture {
            uri: f.uri.clone(), local_pos: f.cell, rotation_deg: (f.yaw.to_degrees().round() as i32).rem_euclid(360),
            wall_mounted: f.wall_mounted, quality: f.quality.map(|q| q as u8),
        }).collect();
        draft.mesh_dirty = true;
        Ok(draft)
    }

    //模板中的共用格可能由任一侧写入。改图前按编辑器的楼板、墙柱归属统一编号，保留实际颜色。
    fn assign_shared_cells(&mut self) {
        use BuildVoxelKind::{Column, Floor, Wall};
        let levels: BTreeSet<_> = self.layout.tiles.keys().map(|p| p.y).collect();
        for y in levels {
            let rooms: HashSet<_> = self.layout.tiles.iter().filter_map(|(p, &id)| (p.y == y).then_some(id)).collect();
            if rooms.len() < 2 { continue; }
            for (p, id) in self.layout.floors(y) {
                if let Some(v) = self.voxels.get_mut(&p)
                    && v.kind == Floor && rooms.contains(&v.structure) {
                    v.structure = id;
                }
            }
            for (foot, post) in self.layout.posts(y) {
                let edge = &self.layout.walls[post.index];
                if edge.free { continue; }
                for dy in 0..edge.height {
                    let p = foot + IVec3::Y * dy;
                    if let Some(v) = self.voxels.get_mut(&p).or_else(|| self.layout.portal_fill.get_mut(&p))
                        && matches!(v.kind, Wall | Column) && rooms.contains(&v.structure) {
                        v.structure = edge.owner;
                    }
                }
            }
        }
    }
}
