use sh_assets::i18n as lang;
use std::collections::HashMap;

use super::{GameWorld, HerdAction, JobId, LivestockAnimal};
use crate::SimEvent;
use glam::{IVec3, Vec3};

//按牧场串起本步的牲畜下标，复用分组空间，不移动存档和网络使用的动物数组。
#[derive(Default)]
pub(crate) struct HerdRows {
    first: HashMap<u32, usize>,
    next: Vec<Option<usize>>,
}

impl HerdRows {
    //倒序连接后从前往后访问，保留同栏的进食顺序与随机数顺序。
    fn group(&mut self, herd: &[LivestockAnimal]) {
        self.first.clear();
        self.next.resize(herd.len(), None);
        for (i, a) in herd.iter().enumerate().rev() {
            self.next[i] = self.first.insert(a.pasture_id, i);
        }
    }

    //出生与死亡不会改变本步的遍历范围。
    fn members(&self, pasture: u32) -> impl Iterator<Item = usize> + Clone + '_ {
        std::iter::successors(self.first.get(&pasture).copied(), |&i| self.next[i])
    }
}

impl GameWorld {
    //按牧场和原有动物顺序结算，刚出生的幼畜从下一步开始生长。
    pub(crate) fn step_herds(&mut self, dt: f32, hours: f32) {
        self.reconcile_animal_work();
        if self.pasture_zones.is_empty() { return; }
        let resources = self.resources.clone();
        let mut deaths = Vec::new();
        let mut rows = std::mem::take(&mut self.herd_rows);
        rows.group(&self.livestock);
        for pi in 0..self.pasture_zones.len() {
            let p = &mut self.pasture_zones[pi];
            let Some(def) = p.definition(&resources) else { continue };
            p.stray_timer -= hours;
            let check = p.stray_timer <= 0.0;
            if check { p.stray_timer += resources.herding.stray_check_hours; }
            let pasture_id = p.id;
            let owner = p.owner;
            let piles = p.feed_piles.len();
            if self.tick_count % 10 == u64::from(pasture_id % 10) {
                self.assign_pasture_beds(pi, rows.members(pasture_id));
            }
            let mut notify = false;
            let mut count = 0;
            for i in rows.members(pasture_id) {
                let a = &mut self.livestock[i];
                //交谈、跟随或就寝时不能接手剪毛，恢复自由活动时重新通知牧羊人。
                let ready = a.activity == HerdAction::Roam && (a.wool_ready(&resources) || a.slaughter_marked);
                let hungry = a.hungry(&resources);
                let stray = a.stray;
                a.grow(hours, &mut self.events, &resources, self.world_seed);
                if !a.is_egg(&resources) { self.step_livestock(i, pi, dt, hours, check, def); }
                let a = &self.livestock[i];
                if a.hp == 0 {
                    deaths.push((owner, a.kind.label(), a.pos));
                    notify = true;
                    continue;
                }
                count += 1;
                if (!ready && a.activity == HerdAction::Roam && (a.wool_ready(&resources) || a.slaughter_marked))
                    || (!stray && a.stray) || (!hungry && a.hungry(&resources)) {
                    notify = true;
                }
            }
            let zone = &mut self.pasture_zones[pi];
            let due = zone.birth_due(self.tick_count, count);
            if notify || zone.feed_piles.len() < piles {
                self.request_job(owner, JobId::Shepherd);
            }
            let newborn = if due { self.pasture_birth(pi) } else { None };
            if newborn.is_some() { count += 1; }
            let zone = &mut self.pasture_zones[pi];
            if zone.breeding.is_none() && zone.can_breed(count) {
                //新生个体尚未加入本步的分组，但已经参与下一轮繁育计时。
                let herd = rows.members(pasture_id).chain(newborn).map(|i| &self.livestock[i]);
                let rate = resources.habitats.pastures[self.biome.slot as usize][zone.animal_kind.unwrap().index()].breeding;
                zone.start_breeding(self.tick_count, count, herd, def, &resources, rate);
            }
        }
        self.herd_rows = rows;
        if self.tick_count.is_multiple_of(10) { self.open_pasture_feed(); }
        //所有栏位都已推进后再压缩数组，避免本轮后续栏位的下标失效。
        if !deaths.is_empty() {
            self.livestock.retain(|a| a.hp > 0);
            self.reconcile_animal_work();
        }
        for (owner, kind, pos) in deaths {
            let id = self.push_bulletin(crate::BulletinKind::Alert, lang::message("sim.animal_work.one_i_m_starving", &[format_args!("{kind}")]),
                "i18n(sim.animal_work.please_check_shepherds_access_pastures)".into(), None, Vec::new());
            if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                b.recipient = Some(owner);
                b.focus_pos = Some(pos);
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //优先在中心两格内出生，返回新生个体下标。全栏受阻时保留本轮计时。
    fn pasture_birth(&mut self, pi: usize) -> Option<usize> {
        let p = &self.pasture_zones[pi];
        let kind = p.animal_kind?;
        let (mut cells, mut count) = ([IVec3::ZERO; 13], 0);
        for dz in -2..=2 {
            for dx in -2..=2 {
                let cell = p.center + IVec3::new(dx, 0, dz);
                if dx * dx + dz * dz <= 4 && p.contains(cell) && self.terrain.is_walkable(cell.x, cell.y, cell.z) {
                    cells[count] = cell;
                    count += 1;
                }
            }
        }
        let cell = if count > 0 { cells[(self.next_rand_u32() >> 8) as usize % count] }
            else { self.pasture_zones[pi].destination(&self.terrain)? };
        let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let id = self.alloc_entity_id();
        let p = &mut self.pasture_zones[pi];
        p.breeding = None;
        let growth = kind.pasture_definition(&self.resources).stages.growth_hours();
        self.livestock.push(LivestockAnimal::new(id, p.id, kind, pos.to_array(), growth, &self.resources, self.world_seed));
        self.events.push(SimEvent::AnimalRenewed { pos });
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        Some(self.livestock.len() - 1)
    }
}
