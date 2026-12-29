use glam::{IVec3, Vec3};
use super::{GameWorld, HerdAction, dispatch::incoming_stock, find_path_to_any};
use crate::world_gameplay::step_along_voxel_path;

impl GameWorld {
    //撤栏时按距离和编号选取仍有空位的同类牧场。在途的领养也占一个名额。
    pub(crate) fn rehome_livestock(&mut self, owner: u8, source: u32) {
        let Some(kind) = self.pasture_zones.iter().find(|p| p.id == source).and_then(|p| p.animal_kind) else { return };
        let mut targets: Vec<_> = self.pasture_zones.iter().enumerate()
            .filter(|(_, p)| p.owner == owner && p.id != source && p.animal_kind == Some(kind))
            .filter_map(|(pi, p)| {
                let count = self.livestock.iter().filter(|a| a.pasture_id == p.id && a.hp > 0).count()
                    + incoming_stock(self, p, kind);
                let free = (p.max_animals as usize).saturating_sub(count);
                (free > 0).then_some((pi, free))
            }).collect();
        if targets.is_empty() { return; }
        self.topology.ensure_fresh(&mut self.terrain);
        for i in 0..self.livestock.len() {
            let a = &self.livestock[i];
            if a.pasture_id != source || a.kind != kind || a.hp == 0 || a.is_egg(&self.resources) { continue; }
            let start = Vec3::from_array(a.pos).floor().as_ivec3();
            targets.sort_unstable_by_key(|&(pi, _)| {
                let p = &self.pasture_zones[pi];
                (start.distance_squared(p.center), p.id)
            });
            for (pi, free) in &mut targets {
                if *free == 0 { continue; }
                let p = &self.pasture_zones[*pi];
                let Some(route) = self.relocation_path(start, *pi) else { continue };
                let a = &mut self.livestock[i];
                a.pasture_id = p.id;
                a.stray = false;
                a.stop_for(HerdAction::Relocating);
                a.path = route.into();
                *free -= 1;
                break;
            }
        }
        self.request_job(owner, crate::JobId::Shepherd);
    }

    //用可达的栏内落脚点寻路，避免牧场中心被新建的墙柱堵住。
    fn relocation_path(&self, start: IVec3, pi: usize) -> Option<Vec<IVec3>> {
        let p = &self.pasture_zones[pi];
        if p.contains(start) { return Some(Vec::new()); }
        let goals = p.reachable_cells_for(&self.terrain, &self.topology, start, None, None);
        if goals.is_empty() { return None; }
        find_path_to_any(&self.terrain, start, &goals)
    }

    //读档或途中道路变化后续走。彻底封路时保留新栏归属，交由牧人寻回。
    pub(super) fn step_relocation(&mut self, i: usize, pi: usize, dt: f32) {
        let start = Vec3::from_array(self.livestock[i].pos).floor().as_ivec3();
        let p = &self.pasture_zones[pi];
        if p.contains(start) {
            self.livestock[i].leave_group(Some(p));
            return;
        }
        if self.livestock[i].path.is_empty() {
            let Some(route) = self.relocation_path(start, pi) else {
                self.livestock[i].leave_group(Some(p));
                return;
            };
            self.livestock[i].path = route.into();
        }
        let a = &mut self.livestock[i];
        let speed = a.movement_speed(&self.resources, 0.0);
        a.moving = step_along_voxel_path(&self.terrain, &mut a.pos, &mut a.yaw, &mut a.path, speed, dt);
    }
}
