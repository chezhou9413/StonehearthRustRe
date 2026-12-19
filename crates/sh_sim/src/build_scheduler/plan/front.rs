use glam::IVec3;

use super::{ConstructionSite, Front, NONE, Plan};
use crate::GameWorld;

//同一轮派工不改变地形，工序与支点只检查一次。每领一份工单就更新名额和工位。
pub(in crate::build_scheduler) struct WorkFront {
    candidates: Vec<(usize, Front, Front)>,
    available: Vec<usize>,
    claims: Vec<(usize, IVec3)>,
}

impl WorkFront {
    //只登记已具备永久支撑的砌块。脚手架可以提供工位，不能代替承重墙。
    pub(in crate::build_scheduler) fn collect(world: &GameWorld, site: &ConstructionSite) -> Self {
        let plan = &site.plan;
        let rules = world.resources.construction_rules();
        let height = rules.height[world.city_tier(site.owner).clamp(1, 3) as usize - 1];
        let ready = |idx: usize| {
            let v = &site.voxels[idx];
            v.reserved_by.is_none() && v.skip_until <= world.sim_time && plan.can_close(idx)
                && super::super::structural_support(&world.terrain, v.world_cell, v.kind)
        };
        let mut available = vec![0; plan.pieces.len()];
        let mut candidates = Vec::new();
        for &i in &plan.active {
            let piece = &plan.pieces[i];
            let (top, n) = Plan::band(piece, height);
            let mut slots = n.div_ceil(rules.permits.voxels_per_worker);
            for &idx in &piece.remaining {
                let v = &site.voxels[idx];
                if v.reserved_by.is_some() {
                    slots = slots.saturating_sub(1);
                } else if ready(idx) {
                    let p = v.world_cell;
                    let primary = if p.y > top { Front::Reserve } else { Front::Primary };
                    let above = plan.neighbor(idx, p - IVec3::Y).is_some_and(|j| !site.voxels[j].placed);
                    let extra = if above || p.y > top { Front::Reserve } else { Front::Extra };
                    candidates.push((idx, primary, extra));
                }
            }
            available[i] = slots;
        }
        for &idx in &plan.exposed {
            if !ready(idx) { continue; }
            let p = site.voxels[idx].world_cell;
            let below = (1..=3).find_map(|dy| plan.cells.get(&(p - IVec3::Y * dy)).copied().filter(|&j| j != NONE));
            let reserve = p.y > plan.work_band(idx, height).0 || below.is_some_and(|j| !site.voxels[j].placed);
            let priority = if reserve { Front::Reserve } else { Front::Extra };
            candidates.push((idx, priority, priority));
        }
        let claims = site.claims(world).collect();
        Self { candidates, available, claims }
    }

    //用当前预约数决定补位顺序，保留各工人的材料、距离和通行条件。
    pub(in crate::build_scheduler) fn candidates<'a>(&'a self, site: &'a ConstructionSite)
        -> impl Iterator<Item = (usize, Front)> + 'a {
        self.candidates.iter().filter_map(move |&(idx, primary, extra)| {
            if site.voxels[idx].reserved_by.is_some() { return None; }
            let tier = if self.available[site.plan.group[idx]] == 0 { extra } else { primary };
            Some((idx, tier))
        })
    }

    //批量寻路前先留出一处工位，最终落脚点由寻路结果确定。
    pub(in crate::build_scheduler) fn claim(&mut self, world: &GameWorld, site: &ConstructionSite, idx: usize,
        start: IVec3, goals: &mut Vec<IVec3>) -> bool {
        site.exclude_claims(world, idx, goals, self.claims.iter().copied());
        super::super::stations::prefer_clear(site, goals);
        let Some(stand) = goals.iter().copied().min_by_key(|p| (*p - start).length_squared()) else { return false; };
        self.claims.push((idx, stand));
        let capacity = &mut self.available[site.plan.group[idx]];
        *capacity = capacity.saturating_sub(1);
        true
    }
}
