use glam::Vec3;
use crate::{CampKind, GameWorld, MonsterKind};
use super::HOUR;

impl GameWorld {
    //按事件半径在主城居民可到达的陆地抽样，同时避开已有据点与水面。
    pub(super) fn titan_ground(&mut self, min: f32, max: f32) -> Option<[f32; 3]> {
        self.topology.ensure_fresh(&mut self.terrain);
        let home = self.camp_center;
        let edge = Vec3::new(home.x.max(self.terrain.size_x() as f32 - home.x), 0.0,
            home.z.max(self.terrain.size_z() as f32 - home.z)).length();
        let max = max.min(edge);
        if min > max { return None; }
        for _ in 0..100 {
            let theta = self.next_rand_f32() * std::f32::consts::TAU;
            let distance = min + self.next_rand_f32() * (max - min);
            let x = (home.x + theta.cos() * distance).floor() as i32;
            let z = (home.z + theta.sin() * distance).floor() as i32;
            let Some((pos, region)) = self.encounter_ground(x, z) else { continue };
            let p = Vec3::from_array(pos);
            if self.enemy_camps.iter().any(|c| p.distance_squared(Vec3::from_array(c.center)) < 30.0 * 30.0)
                || self.furniture.iter().any(|f| f.pos.distance_squared(p) < 3.0 * 3.0)
                || self.players.iter().any(|town| town.is_camp_placed && p.distance_squared(Vec3::from_array(town.camp_center)) < min * min)
            { continue; }
            if self.citizens.iter().any(|c| c.owner == 0 && !c.is_incapacitated() && self.topology.region_of(c.cell_pos()) == region) {
                return Some(pos);
            }
        }
        None
    }

    //首次施法同时触发常规生成器和三至四座初始营地，此后每十二至二十四小时再施法。
    pub(super) fn step_titan_portals(&mut self, dt: f32) {
        let crisis = &self.campaigns.titan;
        if self.sim_time >= crisis.next_portal {
            let first = crisis.first_portal;
            let initial = crisis.initial_portals > 0;
            if first || !initial {
                self.campaigns.titan.first_portal = false;
                self.show_titan_cast();
                self.create_titan_portal(false, first);
            }
            if initial {
                self.create_titan_portal(true, first);
                let c = &mut self.campaigns.titan;
                c.initial_portals -= 1;
                c.next_portal = if c.initial_portals == 0 { c.more_portals_at } else { c.next_portal + HOUR / 60.0 };
            } else {
                self.campaigns.titan.next_portal = self.sim_time + HOUR * (12.0 + self.next_rand_f32() * 12.0);
            }
        }

        //原版每座营火独立产生盗虫，首小时抑制刷新，先核实营火是否尚存。
        self.recall_titan_thieves();
        for i in 0..self.enemy_camps.len() {
            let camp = &mut self.enemy_camps[i];
            if camp.kind != CampKind::TitanRift || camp.alive_props() == 0 { continue; }
            camp.raid_timer += dt;
            if camp.raid_timer < camp.raid_interval { continue; }
            camp.raid_timer -= camp.raid_interval;
            let (id, center) = (camp.id, camp.center);
            self.enemy_camps[i].raid_interval = HOUR * (6.0 + self.next_rand_f32() * 4.0);
            if self.sim_time < self.campaigns.titan.regular_portals_at || self.campaigns.titan.thieves.len() > 5 { continue; }
            let count = 2 + (self.next_rand_u32() % 3) as usize;
            let wave = self.spawn_town_squad(Some(0), center, &[MonsterKind::CorruptBeetle], count);
            let until = self.sim_time + HOUR * (5.0 + self.next_rand_f32());
            for h in self.hostiles.iter_mut().filter(|h| h.wave_id == wave) {
                h.camp_id = Some(id);
                self.campaigns.titan.thieves.push((h.id, until));
            }
            if self.sim_time >= self.campaigns.titan.next_bug_alert {
                self.campaigns.titan.next_bug_alert = self.sim_time + 12.0 * HOUR;
                self.titan_alert("腐化盗虫出现".into(), "它们正前往堆场偷取物资。摧毁营火就能阻止下一批盗虫。".into(), center.into());
            }
        }
    }

    //四种守卫配置分别使用居民、狼、巨蜥和混编队。初始营地不单独抽出双巨蜥。
    fn create_titan_portal(&mut self, initial: bool, first: bool) {
        use MonsterKind::{CorruptHearthling as Human, CorruptWolf as Wolf, CorruptZilla as Zilla};
        let group: &[MonsterKind] = match self.next_rand_u32() % if initial { 3 } else { 4 } {
            0 => &[Human, Human, Human, Human, Wolf],
            1 => &[Human, Human, Wolf, Wolf, Wolf],
            2 => &[Human, Human, Wolf, Wolf, Zilla],
            _ => &[Zilla, Zilla],
        };
        let area = if group.len() == 2 { (200.0, 600.0) } else { (100.0, 500.0) };
        let Some(center) = self.titan_ground(area.0, area.1) else { return };
        let name = CampKind::TitanRift.label();
        let existing = self.enemy_camps.iter().any(|c| c.kind == CampKind::TitanRift);
        self.place_enemy_camp(CampKind::TitanRift, name, center, group.iter().map(|&k| (k, None)).collect());
        if !existing || !initial && !first {
            self.titan_alert("外围出现腐化营地".into(), "击败守卫并摧毁传送营火。每座营火可削弱泰坦 8 点生命。".into(), center.into());
        }
    }

    //清理阵亡编号。任务到期时归还仍在路上的实物，撤走的盗虫不计算击杀。
    fn recall_titan_thieves(&mut self) {
        let now = self.sim_time;
        let mut loot = Vec::new();
        self.campaigns.titan.thieves.retain(|&(id, at)| {
            let Some(i) = self.hostiles.iter().position(|h| h.id == id) else { return false };
            if at > now || self.hostiles[i].hp <= 0.0 { return true; }
            let h = self.hostiles.swap_remove(i);
            if let Some(kind) = h.carried_loot { loot.push((h.pos, kind)); }
            false
        });
        for (pos, item) in loot {
            crate::scheduler::drop_carried(self, Vec3::from_array(pos).floor().as_ivec3(), item);
        }
    }
}
