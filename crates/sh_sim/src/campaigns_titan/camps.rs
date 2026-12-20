use glam::Vec3;
use crate::{CampKind, GameWorld, MonsterKind};
use super::HOUR;

impl GameWorld {
    //腐化军团和裂隙沿城外地面部署，避开其他据点。
    pub(super) fn titan_ground(&mut self, owner: u8, min: f32, max: f32) -> Option<[f32; 3]> {
        self.sync_appeal_index();
        let cell = self.outside_town(owner, [min as i32, max as i32], 4, |world, cell, _| {
            let p = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            let center = glam::IVec2::new(cell.x, cell.z);
            world.enemy_camps.iter().all(|c| p.distance_squared(Vec3::from_array(c.center)) >= 30.0 * 30.0)
                && world.spatial.furniture.in_rect(center - 3, center + 3).iter()
                    .all(|&i| world.furniture[i].pos.distance_squared(p) >= 3.0 * 3.0)
        })?;
        Some((cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5)).to_array())
    }

    //首次施法同时触发常规生成器和三至四座初始营地，此后每十二至二十四小时再施法。
    pub(super) fn step_titan_portals(&mut self, owner: u8, dt: f32) {
        let crisis = &self.campaigns.titan;
        if self.sim_time >= crisis.next_portal {
            let first = crisis.first_portal;
            let initial = crisis.initial_portals > 0;
            if first || !initial {
                self.campaigns.titan.first_portal = false;
                self.show_titan_cast();
                self.create_titan_portal(owner, false, first);
            }
            if initial {
                self.create_titan_portal(owner, true, first);
                let c = &mut self.campaigns.titan;
                c.initial_portals -= 1;
                c.next_portal = if c.initial_portals == 0 { c.more_portals_at } else { c.next_portal + HOUR / 60.0 };
            } else {
                self.campaigns.titan.next_portal = self.sim_time + HOUR * (12.0 + self.next_rand_f32() * 12.0);
            }
        }

        //每座营火独立产生盗虫，首小时抑制刷新，先核实营火是否尚存。
        self.recall_titan_thieves();
        for i in 0..self.enemy_camps.len() {
            let camp = &mut self.enemy_camps[i];
            if camp.owner != owner || camp.kind != CampKind::TitanRift || camp.alive_props() == 0 { continue; }
            camp.raid_timer += dt;
            if camp.raid_timer < camp.raid_interval { continue; }
            camp.raid_timer -= camp.raid_interval;
            let (id, center) = (camp.id, camp.center);
            self.enemy_camps[i].raid_interval = HOUR * (6.0 + self.next_rand_f32() * 4.0);
            if self.sim_time < self.campaigns.titan.regular_portals_at || self.campaigns.titan.thieves.len() > 5 { continue; }
            let count = 2 + (self.next_rand_u32() % 3) as usize;
            let wave = self.spawn_town_squad(Some(owner), center, &[MonsterKind::CorruptBeetle], count);
            let until = self.sim_time + HOUR * (5.0 + self.next_rand_f32());
            for h in self.hostiles.iter_mut().filter(|h| h.wave_id == wave) {
                h.camp_id = Some(id);
                self.campaigns.titan.thieves.push((h.id, until));
            }
            if self.sim_time >= self.campaigns.titan.next_bug_alert {
                self.campaigns.titan.next_bug_alert = self.sim_time + 12.0 * HOUR;
                self.titan_alert(Some(owner), "i18n(sim.campaigns_titan.s_rotting_vermin)".into(), "i18n(sim.campaigns_titan.they_re_heading_dump_steal)".into(), center.into());
            }
        }
    }

    //四种守卫配置分别使用居民、狼、巨蜥和混编队。初始营地不单独抽出双巨蜥。
    fn create_titan_portal(&mut self, owner: u8, initial: bool, first: bool) {
        use MonsterKind::{CorruptHearthling as Human, CorruptWolf as Wolf, CorruptZilla as Zilla};
        let group: &[MonsterKind] = match self.next_rand_u32() % if initial { 3 } else { 4 } {
            0 => &[Human, Human, Human, Human, Wolf],
            1 => &[Human, Human, Wolf, Wolf, Wolf],
            2 => &[Human, Human, Wolf, Wolf, Zilla],
            _ => &[Zilla, Zilla],
        };
        let area = if group.len() == 2 { (200.0, 600.0) } else { (100.0, 500.0) };
        let Some(center) = self.titan_ground(owner, area.0, area.1) else { return };
        let name = CampKind::TitanRift.label();
        let existing = self.enemy_camps.iter().any(|c| c.kind == CampKind::TitanRift);
        let id = self.place_enemy_camp(owner, CampKind::TitanRift, name, center, group.iter().map(|&k| (k, None)).collect());
        self.scout_camp(id);
        if !existing || !initial && !first {
            self.titan_alert(None, "i18n(sim.campaigns_titan.corrupt_camps_outskirts)".into(), "i18n(sim.campaigns_titan.defeat_guard_destroy_transmission_fire)".into(), center.into());
        }
    }

    //清理阵亡编号。任务到期时归还仍在路上的实物，撤走的盗虫不计算击杀。
    fn recall_titan_thieves(&mut self) {
        let now = self.sim_time;
        let mut loot = Vec::new();
        let mut thieves = std::mem::take(&mut self.campaigns.titan.thieves);
        thieves.retain(|&(id, at)| {
            let Some(i) = self.hostiles.iter().position(|h| h.id == id) else { return false };
            if at > now || self.awaiting_departure(i, self.hostiles[i].target_town.unwrap()) { return true; }
            let h = self.hostiles.swap_remove(i);
            self.enemy_memory.remove(&h.id);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            if let Some(kind) = h.carried_loot { loot.push((h.pos, kind, h.target_town)); }
            false
        });
        self.campaigns.titan.thieves = thieves;
        for (pos, item, owner) in loot {
            crate::scheduler::drop_carried_for(self, Vec3::from_array(pos).floor().as_ivec3(), item, owner);
        }
    }
}
