use super::{Citizen, CitizenTask, CombatTarget, GameWorld, Vec3, WildCritter, ranged, standing_cell};
use glam::IVec2;
use std::collections::HashSet;

//按动物当前所在格选中，离开框选区域后仍然跟随原来的猎物。
fn inside(w: &WildCritter, a: IVec2, b: IVec2) -> bool {
    let cell = IVec2::new(w.pos[0].floor() as i32, w.pos[2].floor() as i32);
    cell.cmpge(a.min(b)).all() && cell.cmple(a.max(b)).all()
}

impl GameWorld {
    //入口和房主校验共用王国阵营表，猎手未就职时也能先标记。
    pub fn can_mark_hunts(&self, owner: u8) -> bool {
        self.ace_enabled() && self.hostile_to_animals(owner)
    }

    //只接受当前可见的自由动物，重复框选不会产生重复任务。
    pub(crate) fn mark_hunt_rect(&mut self, owner: u8, a: IVec2, b: IVec2) {
        if !self.can_mark_hunts(owner) || a.x.abs_diff(b.x) >= 50 || a.y.abs_diff(b.y) >= 50 { return; }
        let ids: Vec<_> = self.wild_critters.iter().filter(|w| inside(w, a, b) && self.can_target_prey(w))
            .map(|w| w.id).collect();
        let marks = &mut self.town_mut(owner).orders.marked_prey;
        let before = marks.len();
        marks.extend(ids);
        if marks.len() != before { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
    }

    //取消工具只移除本城标记，不撤销其他玩家手动点名的攻击。
    pub(crate) fn cancel_hunt_rect(&mut self, owner: Option<u8>, a: IVec2, b: IVec2) -> usize {
        let mut count = 0;
        for town in &mut self.towns {
            if owner.is_some_and(|id| id != town.owner) || town.orders.marked_prey.is_empty() { continue; }
            for w in self.wild_critters.iter().filter(|w| inside(w, a, b)) {
                count += usize::from(town.orders.marked_prey.remove(&w.id));
            }
        }
        if count > 0 { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
        count
    }

    //捕获、领养和失去视野后不再追踪，也不把旧标记转给新动物。
    pub(super) fn prune_hunt_marks(&mut self) {
        for i in 0..self.towns.len() {
            if self.towns[i].orders.marked_prey.is_empty() { continue; }
            let mut marks = std::mem::take(&mut self.towns[i].orders.marked_prey);
            let before = marks.len();
            marks.retain(|&id| self.spatial.battle_wildlife.get(id).is_some_and(|j| self.can_target_prey(&self.wild_critters[j])));
            if marks.len() != before { self.rev_world_state = self.rev_world_state.wrapping_add(1); }
            self.towns[i].orders.marked_prey = marks;
        }
    }

    //在手动标记中先找无人追猎的目标，已在追击的猎手保持目标，避免反复转身。
    pub(in crate::world_gameplay) fn marked_hunt(&self, c: &Citizen, area: ranged::AttackArea, claimed: &mut Option<HashSet<u32>>)
        -> Option<(CombatTarget, Vec3, f32)> {
        let marks = &self.town(c.owner).orders.marked_prey;
        if marks.is_empty() || !self.can_join_party(c) { return None; }
        let region = self.topology.region_of(c.cell_pos());
        let target = |id| {
            let w = &self.wild_critters[self.spatial.battle_wildlife.get(id)?];
            if !self.can_target_prey(w) { return None; }
            let pos = Vec3::from_array(w.pos);
            if (region == 0 || self.topology.region_of(standing_cell(pos)) != region)
                && !area.can_attack(&self.terrain, c.pos, pos) { return None; }
            Some((CombatTarget::Wildlife { id, owner: c.owner }, pos, area.range))
        };
        if let CitizenTask::Fight { target: Some(CombatTarget::Wildlife { id, .. }), .. } = c.task
            && marks.contains(&id) && let Some(hit) = target(id) { return Some(hit); }
        let busy = claimed.get_or_insert_with(|| self.citizens.iter().filter_map(|worker| match worker.task {
            CitizenTask::Fight { target: Some(CombatTarget::Wildlife { id, .. }), .. } => Some(id),
            _ => None,
        }).collect());
        let (id, hit) = marks.iter().filter_map(|&id| Some((id, target(id)?)))
            .min_by_key(|(id, (_, at, _))| (busy.contains(id), c.pos.distance_squared(*at) as u32, *id))?;
        busy.insert(id);
        Some(hit)
    }
}
