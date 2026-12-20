use sh_assets::i18n::ExpectText as _;
use glam::{IVec2, IVec3};

use crate::{GameWorld, JobId, VoxelWorld, mining::TrapperTrap};

impl TrapperTrap {
    //猎夹触发后仍占据原地，直到被收走或失去支撑。
    pub(crate) fn sync_occupancy(&self, terrain: &mut VoxelWorld, resources: &sh_assets::defs::ResourceCatalog, present: bool) {
        let catalog = &resources.vanilla.as_ref().expect_text("sim.trapping.trap_needs_ecological_catalogue").animal_products.trapping;
        for &(lo, hi) in &catalog.snare_regions {
            terrain.update_collision(self.cell + lo, self.cell + hi, present, false);
        }
    }
}

impl GameWorld {
    //收取最后一处猎夹后重新勘察。地形破坏走同一条释放路径，不发放收获。
    pub(super) fn take_snare(&mut self, zi: usize, index: usize) -> TrapperTrap {
        let zone = &mut self.trapping_zones[zi];
        let trap = zone.traps.swap_remove(index);
        trap.sync_occupancy(&mut self.terrain, &self.resources, false);
        zone.armed_traps -= u8::from(trap.armed);
        if zone.traps.is_empty() {
            zone.surveyed = false;
            zone.pending_trap = None;
            zone.spawn_hours = 0.0;
            zone.trap_timer = 0.0;
        }
        self.job_requests[zone.owner as usize].insert(JobId::Trapper);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        trap
    }

    //只处理本步失去支撑的猎夹，其他楼层和同区其余猎夹保持原状。
    pub(crate) fn remove_unsupported_snares(&mut self, opened: &std::collections::HashSet<IVec3>) {
        for zi in 0..self.trapping_zones.len() {
            for i in (0..self.trapping_zones[zi].traps.len()).rev() {
                let cell = self.trapping_zones[zi].traps[i].cell;
                if opened.contains(&cell) && !self.terrain.fixture_support_at(cell - IVec3::Y) {
                    self.take_snare(zi, i);
                }
            }
        }
    }

    //同层猎夹按方形范围排斥，另一块相邻猎场里的猎夹也会占用间距。
    pub(super) fn snare_site_free(&self, p: IVec3) -> bool {
        let rules = self.trapping_rules();
        let radius = rules.clearance_radius;
        let distance = |q: IVec3| (p.x - q.x).abs().max((p.z - q.z).abs());
        if self.trapping_zones.iter().flat_map(|z| &z.traps)
            .any(|t| t.cell.y == p.y && distance(t.cell) < rules.min_distance_between_traps) {
            return false;
        }
        //预留操作空间。过路的居民和动物不会永久占用候选格。
        for z in p.z - radius..=p.z + radius {
            for x in p.x - radius..=p.x + radius {
                let cell = IVec3::new(x, p.y, z);
                if self.terrain.surface_y(x, z) != Some(p.y - 1) || !self.terrain.is_dry_ground(x, z)
                    || self.terrain.is_blocked(x, p.y, z) || self.terrain.is_portal(x, p.y, z)
                    || self.terrain.is_ladder(x, p.y, z) || self.is_plot_blocked_by_obstacle(cell)
                    || self.construction_at(cell) { return false; }
            }
        }
        if !self.terrain.is_walkable(p.x, p.y, p.z)
            || self.dropped_items.iter().any(|d| d.cell.y == p.y && distance(d.cell) <= radius) {
            return false;
        }
        let extent = IVec3::new(radius, 0, radius);
        let (lo, hi) = (p - extent, p + extent + IVec3::ONE);
        !self.furniture.iter().any(|f| {
            if !f.built { return false; }
            let Some(spec) = f.shape(&self.resources) else {
                return f.cell.y == p.y && distance(f.cell) <= radius;
            };
            let angle = (f.yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            spec.rotated_regions(angle).any(|(a, b)| (f.cell + a).cmplt(hi).all() && (f.cell + b).cmpgt(lo).all())
        })
    }

    //房主只在布设任务生成时抽取位置，换人、读档和面板查询沿用同一处落点。
    pub(super) fn plan_next_snare(&mut self, index: usize) {
        let zone = &self.trapping_zones[index];
        let rules = self.trapping_rules();
        let margin = IVec2::splat(rules.clearance_radius);
        let lo = zone.min_xz + margin;
        let size = zone.max_xz - margin - lo + IVec2::ONE;
        let (owner, y, interval) = (zone.owner, zone.floor_y, rules.check_interval_hours);
        let mut selected = None;
        if size.min_element() > 0 && zone.traps.len() < rules.max_traps {
            for _ in 0..rules.placement_attempts {
                let mut draw = |width: i32| ((u64::from(self.next_rand_u32()) * width as u64) >> 32) as i32;
                let cell = IVec3::new(lo.x + draw(size.x), y, lo.y + draw(size.y));
                if self.snare_site_free(cell) {
                    selected = Some(cell);
                    break;
                }
            }
        }
        let zone = &mut self.trapping_zones[index];
        zone.pending_trap = selected;
        if selected.is_some() {
            self.request_job(owner, JobId::Trapper);
        } else if zone.traps.is_empty() {
            //第一处就没有空位时，等一个巡查周期再看场地是否已经腾出。
            zone.trap_timer = interval;
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
