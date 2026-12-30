mod work;

use glam::{IVec2, IVec3};

use crate::building::BuildWorkKind;
use crate::voxel_world::{NAV_LADDER, NAV_PORTAL, NAV_SCAFFOLD};
use crate::{GameWorld, StandaloneLadder};

//独立木梯单根的高度上限。
pub const MAX_LADDER_LENGTH: i32 = 40;

//检查指定格是否属于该独立木梯已建成的梯节
fn standalone_covers_built(ladder: &StandaloneLadder, cell: IVec3) -> bool {
    ladder.base.x == cell.x
        && ladder.base.z == cell.z
        && cell.y >= ladder.base.y
        && ladder.built.get((cell.y - ladder.base.y) as usize) == Some(&true)
}

impl GameWorld {
    //查询指定格（或梯顶正上方出口格）所在木梯朝向空地的外法线，供攀爬居民正对梯面
    pub fn ladder_normal_at(&self, cell: IVec3) -> Option<IVec2> {
        for ladder in &self.standalone_ladders {
            if standalone_covers_built(ladder, cell) || standalone_covers_built(ladder, cell - IVec3::Y) {
                return Some(ladder.normal_xz);
            }
        }
        for site in self.unfinished_buildings() {
            for lad in &site.ladders {
                if lad.built
                    && !lad.removed
                    && lad.cell.x == cell.x
                    && lad.cell.z == cell.z
                    && (lad.cell.y == cell.y || lad.cell.y + 1 == cell.y)
                {
                    return Some(lad.normal_xz);
                }
            }
        }
        for n in [IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y] {
            let wall = cell - IVec3::new(n.x, 0, n.y);
            if self.terrain.is_solid_support(wall.x, wall.y, wall.z)
                || self.terrain.is_solid_support(wall.x, wall.y - 1, wall.z)
            {
                return Some(n);
            }
        }
        None
    }

    //沿整列一次性检查临时梯架和预约，避免预览时为每一节重复遍历工地。
    fn building_uses_column(&self, base: IVec3, height: i32) -> bool {
        let inside = |p: IVec3| p.x == base.x && p.z == base.z && (base.y..base.y + height).contains(&p.y);
        self.unfinished_buildings().any(|site| {
            site.scaffolds.iter().any(|s| !s.removed && (s.built || s.reserved_by.is_some()) && inside(s.cell))
                || site.ladders.iter().any(|l| {
                    if l.removed || l.cell.x != base.x || l.cell.z != base.z { return false; }
                    if l.built { return inside(l.cell); }
                    //续梯工单会一直占用到目标高度，不能在下一轮落锤前插入独立梯。
                    l.reserved_by.is_some() && l.target_y.min(l.cell.y) < base.y + height && l.target_y.max(l.cell.y) >= base.y
                })
        })
    }

    //允许延长已经搭好的独立木梯，其他通道和实体不可覆盖。
    fn cell_obstructed_for_column(&self, cell: IVec3) -> bool {
        if self.terrain.is_blocked(cell.x, cell.y, cell.z) { return true; }
        let flags = self.terrain.nav_flags(cell.x, cell.y, cell.z);
        flags & (NAV_SCAFFOLD | NAV_PORTAL) != 0 || flags & NAV_LADDER != 0
            && !self.standalone_ladders.iter().any(|l| standalone_covers_built(l, cell))
    }

    //切换拆建命令时只撤销这根木梯的当前预约。
    fn interrupt_ladder_worker(&mut self, index: usize) {
        let ladder = &self.standalone_ladders[index];
        let Some(worker) = ladder.reserved_by else { return; };
        let id = ladder.id;
        let current = self.citizen_index_if(worker, |c| matches!(c.build_stand(),
            Some((BuildWorkKind::BuildStandaloneLadder { ladder_id, .. }
                | BuildWorkKind::TeardownStandaloneLadder { ladder_id, .. }, _)) if ladder_id == id));
        if let Some(i) = current { crate::scheduler::interrupt_citizen_task(self, i, false); }
        self.standalone_ladders[index].reserved_by = None;
    }

    //选中悬空的旧梯节时保留原梯顶，从现有梯脚向下补到永久支撑面。
    fn ladder_span(&self, owner: u8, wall: IVec3, normal: IVec2) -> Option<(IVec3, i32)> {
        if ![IVec2::X, IVec2::NEG_X, IVec2::Y, IVec2::NEG_Y].contains(&normal)
            || !self.terrain.in_bounds(wall.x, wall.y, wall.z) { return None; }
        let hit = wall + IVec3::new(normal.x, 0, normal.y);
        let top = if let Some(l) = self.standalone_ladders.iter().find(|l| l.owner == owner
            && l.normal_xz == normal && standalone_covers_built(l, hit)
            && !self.terrain.fixture_support_at(l.base - IVec3::Y)) {
            l.base + IVec3::Y * (l.height - 1)
        } else if self.terrain.fixture_support_at(wall) { hit } else { return None };
        if !self.terrain.in_bounds(top.x, top.y + 2, top.z) || self.terrain.is_blocked(top.x, top.y + 1, top.z)
            || self.cell_obstructed_for_column(top) {
            return None;
        }
        let mut base = top;
        while base.y > 0 && (top.y - base.y) < MAX_LADDER_LENGTH {
            if self.terrain.fixture_support_at(base - IVec3::Y) {
                let h = (top.y - base.y + 1).min(MAX_LADDER_LENGTH);
                return Some((base, h));
            }
            base.y -= 1;
            if self.cell_obstructed_for_column(base) {
                break;
            }
        }
        None
    }

    //预览与房主结算都按下单者校验重叠和工地占位。
    pub fn ladder_column(&self, wall: IVec3, normal: IVec2) -> Option<(IVec3, i32)> {
        self.ladder_plan(self.viewer, wall, normal).map(|(base, height, _)| (base, height))
    }

    //同墙同向且属于本城的木梯可沿原高度继续延长。
    fn ladder_plan(&self, owner: u8, wall: IVec3, normal: IVec2) -> Option<(IVec3, i32, Option<usize>)> {
        let (base, height) = self.ladder_span(owner, wall, normal)?;
        if self.building_uses_column(base, height) { return None; }
        let mut extend_idx = None;
        for (idx, ladder) in self.standalone_ladders.iter().enumerate() {
            if ladder.base.x != base.x
                || ladder.base.z != base.z
                || ladder.base.y >= base.y + height
                || base.y >= ladder.base.y + ladder.height
            {
                continue;
            }
            if extend_idx.is_some()
                || ladder.base.y < base.y || base.y + height < ladder.base.y + ladder.height
                || ladder.normal_xz != normal
                || ladder.owner != owner
                || height <= ladder.height
            {
                return None;
            }
            extend_idx = Some(idx);
        }
        Some((base, height, extend_idx))
    }

    //矿区没有可达工位时，只在可从地面开工的空列安排一架临时梯，保留玩家原有的木梯。
    pub(crate) fn plan_mining_ladder(&mut self, zi: usize, region: u32, retreat: Option<(IVec3, IVec3)>) {
        let zone = &self.mining_zones[zi];
        let (owner, id) = (zone.owner, zone.id);
        if region == 0 || !zone.active.is_empty() || self.standalone_ladders.iter().any(|l|
            l.mining_zone == Some(id) && !l.teardown && l.built.contains(&false)) { return; }
        let mut best = None;
        let targets = retreat.map(|(cell, _)| cell).into_iter().chain(zone.destinations().iter()
            .filter(|_| retreat.is_none()).map(|&idx| zone.cells[idx].cell));
        for cell in targets {
            if !crate::mining::can_dig(&self.terrain, cell) { continue; }
            for side in crate::mining::MINE_SIDES {
                let normal = IVec2::new(side.x, side.z);
                let Some((base, height, None)) = self.ladder_plan(owner, cell, normal) else { continue };
                if height <= 1 || self.topology.region_of(base) != region
                    || self.mining_zones.iter().any(|z| z.pending_at(base - IVec3::Y).is_some())
                    || self.farm_lookup.contains_key(&base) || self.stockpile_lookup.contains_key(&base)
                    || self.construction_at(base) { continue; }
                if let Some((_, exit)) = retreat
                    && crate::pathfinder::nearby_path(&self.terrain, exit, |_, p| p != cell + IVec3::Y,
                        |p| p == base).is_none() { continue; }
                if best.is_none_or(|(h, _, _)| height < h) { best = Some((height, cell, normal)); }
            }
        }
        if let Some((_, wall, normal)) = best
            && let Some(ladder) = self.place_standalone_ladder(owner, wall, normal)
            && let Some(l) = self.standalone_ladders.iter_mut().find(|l| l.id == ladder) {
            l.mining_zone = Some(id);
        }
    }

    //延长保留已有梯节，切换为搭建时中止正在执行的拆除动作。
    pub fn place_standalone_ladder(&mut self, owner: u8, wall: IVec3, normal: IVec2) -> Option<u32> {
        let (base, height, extend_idx) = self.ladder_plan(owner, wall, normal)?;
        self.labor_requests[owner as usize].ladder += 1;
        if let Some(idx) = extend_idx {
            self.interrupt_ladder_worker(idx);
            let ladder = &mut self.standalone_ladders[idx];
            ladder.teardown = false;
            ladder.height = height;
            ladder.built.resize(height as usize, false);
            ladder.built.rotate_right((ladder.base.y - base.y) as usize);
            ladder.base = base;
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            return Some(ladder.id);
        }
        let id = self.alloc_entity_id();
        let mining_zone = if self.ace_enabled() {
            self.mining_zones.iter().find(|zone| zone.owner == owner && !zone.paused
                && base.cmpge(zone.min).all() && base.cmple(zone.max).all()).map(|zone| zone.id)
        } else { None };
        self.standalone_ladders.push(StandaloneLadder {
            mining_zone,
            id,
            owner,
            base,
            height,
            normal_xz: normal,
            built: vec![false; height as usize],
            reserved_by: None,
            teardown: false,
        });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(id)
    }

    //完工时沿用逐节拆除指令。取消矿区或关闭选项时保留木梯。
    pub(crate) fn finish_mining_ladders(&mut self) {
        if self.standalone_ladders.is_empty() { return; }
        let mut dismantle = Vec::new();
        for ladder in &mut self.standalone_ladders {
            let Some(id) = ladder.mining_zone else { continue };
            let zone = self.mining_zones.iter().find(|zone| zone.id == id);
            if zone.is_some_and(|zone| zone.remaining_count() != 0) { continue; }
            ladder.mining_zone = None;
            if zone.is_some() && !ladder.teardown && self.towns[ladder.owner as usize].preferences.auto_remove_mining_zone_ladders {
                dismantle.push((ladder.owner, ladder.id));
            }
        }
        for (owner, id) in dismantle { self.request_ladder_teardown(owner, id); }
    }

    //标记独立木梯进入工人逐节拆除状态（若尚无已建成梯节则直接取消蓝图）
    pub fn request_ladder_teardown(&mut self, owner: u8, ladder_id: u32) -> bool {
        let Some(idx) = self.standalone_ladders.iter().position(|l| l.id == ladder_id && l.owner == owner) else {
            return false;
        };
        if self.standalone_ladders[idx].teardown { return true; }
        self.interrupt_ladder_worker(idx);
        if self.standalone_ladders[idx].built.iter().any(|&b| b) {
            self.standalone_ladders[idx].teardown = true;
            self.labor_requests[owner as usize].ladder += 1;
        } else {
            self.standalone_ladders.remove(idx);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }
}
