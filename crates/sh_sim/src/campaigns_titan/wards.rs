use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use sh_assets::vanilla::items::TitanWardSpec;
use crate::{CampKind, GameWorld, SimEvent};
use super::HOUR;

impl GameWorld {
    //首次放置只登记计时，后续脉冲从上次到期时刻接续，避免长时间累计步长误差。
    pub(crate) fn step_titan_ward(&mut self, index: usize, spec: &TitanWardSpec) {
        let jitter = if spec.jitter_hours > 0.0 { spec.jitter_hours * self.next_rand_f32() } else { 0.0 };
        let f = &mut self.furniture[index];
        let ward = f.titan_ward.as_mut().expect_text("sim.campaigns_titan.halometers_must_associated_installed_boundaries");
        let due = ward.next_pulse;
        ward.next_pulse = Some(due.unwrap_or(self.sim_time) + HOUR * (spec.interval_hours + jitter));
        if due.is_none() { return; }
        let (kind, origin) = (ward.kind, f.pos);
        let in_range = |pos: Vec3| origin.distance_squared(pos) <= spec.radius * spec.radius;
        if spec.area_effect.is_some() {
            self.events.push(SimEvent::TitanWardPulse { pos: origin, kind, hit: false });
        }
        //同一步有多座结界时，每座只命中仍有生命的泰坦阵营实体。
        let mut strike = |pos: Vec3, hp: &mut f32| {
            if *hp <= 0.0 || !in_range(pos) { return; }
            *hp = (*hp - spec.damage).max(0.0);
            if spec.target_effect.is_some() {
                self.events.push(SimEvent::TitanWardPulse { pos, kind, hit: true });
            }
        };
        for h in &mut self.hostiles {
            if h.kind.is_titan_minion() { strike(h.pos.into(), &mut h.hp); }
        }
        for camp in self.enemy_camps.iter_mut().filter(|c| c.kind == CampKind::TitanRift) {
            for part in 0..camp.props.len() {
                let pos = camp.prop_world_pos(&self.terrain, part);
                strike(pos, &mut camp.props[part].hp);
            }
        }
        let mut destroyed = std::collections::BTreeSet::new();
        for root in &mut self.campaigns.titan.roots {
            let Some(i) = self.harvest_index.ids.get(root.id) else { continue };
            strike(self.harvest_nodes[i].pos, &mut root.hp);
            if root.hp <= 0.0 { destroyed.insert(root.id); }
        }
        self.finish_harvest_removals(&destroyed);
    }
}
