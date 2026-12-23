use super::*;
use crate::building::{ConstructionPhase, LadderCell, ScaffoldCell, SiteFixture, SiteVoxel};
use crate::mining::MiningCell;

//矿区边界和格子顺序不变时，仅传开挖结果、预约和暂停状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct MiningProgress {
    index: usize,
    id: u32,
    paused: bool,
    cells: Vec<(usize, bool, Option<u32>)>,
}

impl MiningProgress {
    //选区合并、裁剪和交换删除均走整区替换。
    pub(super) fn collect(index: usize, old: &mut MiningZone, zone: &MiningZone, out: &mut Vec<Self>) -> bool {
        if old.id != zone.id || old.owner != zone.owner || old.is_tunnel != zone.is_tunnel
            || old.min != zone.min || old.max != zone.max || old.cells.len() != zone.cells.len() {
            return false;
        }
        let mut cells = Vec::new();
        for (i, (a, b)) in old.cells.iter_mut().zip(&zone.cells).enumerate() {
            if a.cell != b.cell { return false; }
            if a.done != b.done || a.reserved_by != b.reserved_by {
                cells.push((i, b.done, b.reserved_by));
                a.clone_from(b);
            }
        }
        if !cells.is_empty() || old.paused != zone.paused {
            old.paused = zone.paused;
            out.push(Self { index, id: zone.id, paused: zone.paused, cells });
        }
        true
    }

    //先收到地形，再用模拟端相同的六邻域更新维护剩余数量和工作面。
    pub(super) fn apply(self, world: &mut GameWorld) -> Result<(), String> {
        let invalid = || lang::tr("sim.save_types.mining_progress_mismatch");
        let zone = world.mining_zones.get_mut(self.index).filter(|z| z.id == self.id).ok_or_else(invalid)?;
        zone.paused = self.paused;
        for (i, done, worker) in self.cells {
            let cell = zone.cells.get(i).ok_or_else(invalid)?;
            if cell.done != done {
                let p = cell.cell;
                zone.terrain_changed(&world.terrain, p, world.terrain.get(p.x, p.y, p.z));
                if zone.cells[i].done != done { return Err(invalid().into()); }
            }
            if zone.cells[i].reserved_by != worker {
                if zone.cells[i].reserved_by.is_some() { zone.release(i); }
                if let Some(id) = worker { zone.reserve(i, id); }
            }
        }
        Ok(())
    }
}

//蓝图和施工阶段相同时，砌块、脚手架、梯子和配件各自只传变化行。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct SiteProgress {
    index: usize,
    id: u32,
    voxels: Option<ListChanges<SiteVoxel>>,
    scaffolds: Option<ListChanges<ScaffoldCell>>,
    ladders: Option<ListChanges<LadderCell>>,
    fixtures: Option<ListChanges<SiteFixture>>,
    excavation: Option<ListChanges<MiningCell>>,
    original_ground: Option<ListChanges<(IVec3, u8)>>,
    clear_nodes: Option<ListChanges<u32>>,
    unreachable_cells: Option<ListChanges<IVec3>>,
    missing_reason: Option<String>,
    demolition_time: f32,
    unveil: Option<crate::build_scheduler::completion::Unveil>,
}

impl SiteProgress {
    //跳过只存在于模拟端的施工计划、估值缓存和渲染脏标记。
    pub(super) fn collect(index: usize, old: &mut ConstructionSite, site: &ConstructionSite, out: &mut Vec<Self>) -> bool {
        if old.id != site.id || old.owner != site.owner || old.phase != site.phase || old.name != site.name
            || old.remodels != site.remodels {
            return false;
        }
        if site.phase == ConstructionPhase::Completed { return true; }
        if old.origin != site.origin || old.size != site.size || old.design != site.design
            || old.sunk_floor != site.sunk_floor || old.free_build != site.free_build
            || old.started_at != site.started_at || old.plan_steps != site.plan_steps
            || old.paused_resume_phase != site.paused_resume_phase {
            return false;
        }
        let voxels = ListChanges::collect(&mut old.voxels, &site.voxels, Clone::clone);
        let scaffolds = ListChanges::collect(&mut old.scaffolds, &site.scaffolds, Clone::clone);
        let ladders = ListChanges::collect(&mut old.ladders, &site.ladders, Clone::clone);
        let fixtures = ListChanges::collect(&mut old.fixtures, &site.fixtures, Clone::clone);
        let excavation = ListChanges::collect(&mut old.excavation, &site.excavation, Clone::clone);
        let original_ground = ListChanges::collect(&mut old.original_ground, &site.original_ground, Clone::clone);
        let clear_nodes = ListChanges::collect(&mut old.clear_nodes, &site.clear_nodes, Clone::clone);
        let unreachable_cells = ListChanges::collect(&mut old.unreachable_cells, &site.unreachable_cells, Clone::clone);
        if voxels.is_some() || scaffolds.is_some() || ladders.is_some() || fixtures.is_some()
            || excavation.is_some() || original_ground.is_some() || clear_nodes.is_some() || unreachable_cells.is_some()
            || old.missing_reason != site.missing_reason || old.unveil != site.unveil
            || old.demolition_time != site.demolition_time {
            old.missing_reason.clone_from(&site.missing_reason);
            old.unveil = site.unveil;
            old.demolition_time = site.demolition_time;
            out.push(Self {
                index, id: site.id, voxels, scaffolds, ladders, fixtures, excavation, original_ground, clear_nodes, unreachable_cells,
                missing_reason: site.missing_reason.clone(), demolition_time: site.demolition_time, unveil: site.unveil,
            });
        }
        true
    }

    //砌筑、拆架和搭梯分别按变化行更新通行格，忽略工人的预约。
    pub(super) fn sync_occupancy(&self, sites: &[ConstructionSite], terrain: &mut crate::VoxelWorld, present: bool) -> Result<(), String> {
        let site = sites.get(self.index).filter(|s| s.id == self.id)
            .ok_or_else(|| lang::tr("sim.save_types.site_progress_mismatch"))?;
        if let Some(d) = &self.voxels {
            d.visit(&site.voxels, present, |a, b| a.placed == b.placed && a.world_cell == b.world_cell && a.kind == b.kind,
                |_, v| occupancy::voxel(terrain, v, present));
        }
        if let Some(d) = &self.scaffolds {
            d.visit(&site.scaffolds, present, |a, b| a.cell == b.cell && a.built == b.built && a.removed == b.removed,
                |_, s| occupancy::scaffold(terrain, s, present));
        }
        if let Some(d) = &self.ladders {
            d.visit(&site.ladders, present, |a, b| a.cell == b.cell && a.built == b.built && a.removed == b.removed,
                |_, l| occupancy::ladder(terrain, l, present));
        }
        Ok(())
    }

    //只在实体落地或拆走时更新估值，普通砌筑只重绘对应楼层。
    pub(super) fn apply(self, world: &mut GameWorld) -> Result<(), String> {
        let site = world.buildings.get_mut(self.index).filter(|s| s.id == self.id)
            .ok_or_else(|| lang::tr("sim.save_types.site_progress_mismatch"))?;
        let mut geometry = false;
        if let Some(d) = self.voxels {
            let reshape = d.changes_cells(&site.voxels, |v| (v.world_cell, v.structure, v.kind, v.color, v.mat, v.wall));
            if reshape {
                site.mesh_dirty = true;
                geometry = true;
            } else {
                for (i, v) in &d.rows {
                    if site.voxels[*i].placed != v.placed {
                        site.changed_rows.push(v.world_cell.y);
                        geometry = true;
                    }
                }
            }
            d.apply(&mut site.voxels)?;
            if reshape { site.refresh_territory(); }
        }
        if let Some(d) = self.scaffolds {
            d.apply(&mut site.scaffolds)?;
        }
        if let Some(d) = self.ladders {
            d.apply(&mut site.ladders)?;
        }
        let clearing = site.work_phase() == ConstructionPhase::Clearing
            && (self.excavation.is_some() || self.fixtures.is_some() || geometry);
        if let Some(d) = self.fixtures { d.apply(&mut site.fixtures)?; }
        if let Some(d) = self.excavation { d.apply(&mut site.excavation)?; }
        if let Some(d) = self.original_ground { d.apply(&mut site.original_ground)?; }
        if let Some(d) = self.clear_nodes { d.apply(&mut site.clear_nodes)?; }
        if let Some(d) = self.unreachable_cells { d.apply(&mut site.unreachable_cells)?; }
        site.missing_reason = self.missing_reason;
        site.unveil = self.unveil;
        site.demolition_time = self.demolition_time;
        if clearing { site.reserve_clearing_cells(&world.resources); }
        if geometry { world.recount_building(self.index); }
        Ok(())
    }
}
