use sh_assets::i18n::ExpectText as _;
use crate::{GameWorld, HostileUnit, MonsterKind, ResourceId, buffs::BuffKind, mod_combat::Unit};
use glam::Vec3;
use sh_assets::vanilla::items::SiegeGizmoSpec;

impl GameWorld {
    //已命中排除状态的敌人不再占用机关的下一次瞄准。
    pub(super) fn gizmo_excludes(&self, m: &HostileUnit, kind: ResourceId, spec: &SiegeGizmoSpec) -> bool {
        spec.trap.as_ref().is_some_and(|slow| slow.avoid_refresh && m.buffs.has(BuffKind::TrapSlow(kind)))
            || spec.hit_statuses.iter().any(|s| s.avoid_refresh
                && self.mod_state.battle.status(Unit::hostile(m.id), s.slot, self.tick_count).1 > 0)
    }

    //命中点在主目标阵亡时仍可波及旁人。按距离和编号截取副目标，避免依赖空间网格顺序。
    pub(in crate::world_gameplay) fn gizmo_statuses(&mut self, j: usize, owner: u8, source: u32, kind: ResourceId) {
        let resources = self.resources.clone();
        let spec = resources.get(kind).meta.siege_gizmo.as_ref().expect_text("sim.world_gameplay.we_need_definition_weapon_body");
        if spec.trap.is_none() && spec.hit_statuses.is_empty() { return; }
        self.apply_gizmo_status(j, owner, source, kind, spec);
        let Some(area) = spec.status_area else { return };
        let center = Vec3::from_array(self.hostiles[j].pos);
        let mut nearby = Vec::new();
        self.spatial.hostiles.query_radius(center, area.radius, &mut nearby);
        let distance = |k: usize| Vec3::from_array(self.hostiles[k].pos).distance_squared(center);
        nearby.retain(|&k| k != j && distance(k) <= area.radius * area.radius && self.hostiles[k].hp > 0.0
            && self.hostiles[k].kind != MonsterKind::TitanGary && !self.hostile_at_truce(&self.hostiles[k]));
        nearby.sort_unstable_by(|&a, &b| distance(a).total_cmp(&distance(b))
            .then_with(|| self.hostiles[a].id.cmp(&self.hostiles[b].id)));
        let mut left = area.target_limit.unwrap_or(nearby.len());
        for k in nearby {
            if left == 0 { break; }
            if !super::super::combat_sight(&self.terrain, center, Vec3::from_array(self.hostiles[k].pos)) { continue; }
            self.apply_gizmo_status(k, owner, source, kind, spec);
            left -= 1;
        }
    }

    //每个受影响者独立抽取持续时间和成功率，范围命中不额外消耗弹药。
    fn apply_gizmo_status(&mut self, j: usize, owner: u8, source: u32, kind: ResourceId, spec: &SiegeGizmoSpec) {
        let m = &self.hostiles[j];
        if m.hp <= 0.0 || m.kind == MonsterKind::TitanGary || self.hostile_at_truce(m) { return; }
        let target = Unit::hostile(m.id);
        if let Some(slow) = &spec.trap && (slow.chance >= 1.0 || self.next_rand_f32() < slow.chance) {
            let [base, extra] = slow.hours;
            let hours = if extra > 0.0 { base + extra * self.next_rand_f32() } else { base };
            self.hostiles[j].buffs.apply_attribute(BuffKind::TrapSlow(kind),
                hours * crate::calendar::SIM_SECONDS_PER_HOUR, source, slow.taken);
        }
        for effect in &spec.hit_statuses {
            if effect.chance >= 1.0 || self.next_rand_f32() < effect.chance {
                self.set_mod_status(owner, source, target, effect.slot, false);
            }
        }
    }
}
