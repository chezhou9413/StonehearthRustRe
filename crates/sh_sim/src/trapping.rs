use sh_assets::i18n::ExpectText as _;
mod patrol;
mod placement;
mod visits;
pub(crate) use visits::Visit;
pub use patrol::PatrolAccess;

use crate::mining::TrapperTrap;
use crate::nav::FailureCooldowns;
use crate::{CitizenTask, GameWorld, JobId, SimEvent, TrappingZone};
use sh_assets::vanilla::trapping::{Catalog, SpawnTable, TrappingConfigDef};
use glam::{IVec3, Vec3};

//狩猎区的选择决定后续诱饵吸引的物种。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum TrapTarget {
    Critters = 0,
    Bugs = 1,
    Medium = 2,
    BigGame = 3,
    Exotic = 4,
}

impl TrapTarget {
    pub const ALL: [Self; 5] = [Self::Critters, Self::Bugs, Self::Medium, Self::BigGame, Self::Exotic];

    //面板和模拟按当前群系选择同一组候选。
    pub fn table(self, rules: &TrappingConfigDef) -> &SpawnTable {
        &rules.tables[self as usize]
    }
}

impl TrappingZone {
    //同一区域的其他位置不受单格寻路失败影响。
    pub(crate) fn patrol_key(cell: IVec3) -> u64 {
        FailureCooldowns::pack_cell(12, cell)
    }

    //勘察、布设和定时收夹只允许一项进入派工。
    pub(crate) fn needs_patrol(&self) -> bool {
        self.target.is_some() && (!self.surveyed || self.pending_trap.is_some()
            || self.trap_timer <= 0.0 && !self.traps.is_empty())
    }
}

impl GameWorld {
    //拆除区域时清空占地、撤走在途动物，释放工人正在执行的巡查。
    pub(crate) fn remove_trapping_zone(&mut self, index: usize) {
        let zone = self.trapping_zones.remove(index);
        let zone_id = zone.id;
        for trap in &zone.traps {
            trap.sync_occupancy(&mut self.terrain, &self.resources, false);
        }
        self.wild_critters.retain(|w| w.lure.is_none_or(|v| v.zone_id != zone_id));
        for i in 0..self.citizens.len() {
            if matches!(self.citizens[i].task, CitizenTask::TrapPatrol { zone_id: id, .. } if id == zone_id) {
                crate::scheduler::interrupt_citizen_task(self, i, false);
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //伴宠与野生动物共用收获目录中的物种。
    pub(crate) fn trapping_catalog(&self) -> &Catalog {
        &self.resources.vanilla.as_ref().expect_text("sim.trapping.hunting_area_needs_ecological_catalogue").animal_products.trapping
    }

    //客户端提示和房主派工读取同一份已校验的区域定义。
    pub fn trapping_rules(&self) -> &TrappingConfigDef {
        self.trapping_catalog().rules(self.biome)
    }

    //猎场选项按本城王国的猎场索引判断，与群系的出没表分开。
    pub fn trapping_options(&self, owner: u8) -> &[sh_assets::vanilla::crops_ecology::TrappingOption] {
        let ecology = &self.resources.vanilla.as_ref().expect_text("sim.trapping.hunting_grounds_need_royal_definition").ecology;
        &ecology.kingdoms[self.player_kingdom(owner) as usize].trapping_options
    }

    //使用默认和已触发的两种外观。
    pub fn trapping_model(&self, armed: bool) -> &str {
        &self.trapping_catalog().models[usize::from(!armed)]
    }

    //选目标看在职最高等级，勘察、布设和收取由任意当班捕兽者执行。
    pub fn trapping_level(&self, owner: u8) -> u8 {
        self.job_staff_stats(owner, JobId::Trapper).1
    }

    //先收夹，再布饵，最后勘察新猎场。同类任务选最近的可达位置。
    pub(crate) fn trap_patrol_goal(&mut self, citizen: usize, reserved: impl Fn(u32) -> bool) -> Option<(u32, IVec3, bool, f32)> {
        let c = &self.citizens[citizen];
        let owner = c.owner;
        let start = c.cell_pos();
        if c.job != JobId::Trapper { return None; }
        let mut best = None;
        for i in 0..self.trapping_zones.len() {
            let zone = &self.trapping_zones[i];
            if !zone.needs_patrol() || zone.owner != owner || reserved(zone.id)
                || self.citizens.iter().any(|other| matches!(other.task, CitizenTask::TrapPatrol { zone_id, .. } if zone.id == zone_id))
            {
                continue;
            }
            if zone.pending_trap.is_some_and(|p| !self.snare_site_free(p)) {
                self.plan_next_snare(i);
            }
            let zone = &self.trapping_zones[i];
            let Ok((tier, cell)) = zone.next_patrol(self, start, |p| self.topology.are_connected(start, p))
                else { continue };
            let priority = (tier, (start - cell).length_squared());
            if best.is_none_or(|(_, _, _, key)| priority < key) {
                best = Some((zone.id, cell, !zone.surveyed, priority));
            }
        }
        best.map(|(zone, cell, survey, (tier, _))| (zone, cell, survey, 1.0 - f32::from(tier) * 0.5))
    }

    //只在检查旧夹子时按收获结算，放下新夹子没有奖励。
    pub(crate) fn finish_trap_patrol(&mut self, citizen: usize, zone_id: u32, cell: IVec3, survey: bool) {
        let c = &self.citizens[citizen];
        let perks = self.job_benefits(c);
        if (cell - c.cell_pos()).length_squared() > 2 { return; }
        let (who, town) = (c.id, c.owner);
        let Some(zi) = self.trapping_zones.iter().position(|z| z.owner == town && z.id == zone_id) else {
            return;
        };
        let zone = &self.trapping_zones[zi];
        if c.job != JobId::Trapper || zone.surveyed == survey || zone.target.is_none() || cell.y != zone.floor_y
            || cell.x < zone.min_xz.x || cell.x > zone.max_xz.x || cell.z < zone.min_xz.y || cell.z > zone.max_xz.y
        {
            return;
        }
        if survey {
            self.trapping_zones[zi].surveyed = true;
            self.plan_next_snare(zi);
            return;
        }
        if zone.pending_trap == Some(cell) {
            //临时路过的居民或动物只推迟落夹，避免把站在目标格的单位封住。
            if self.citizens.iter().any(|c| c.cell_pos() == cell)
                || self.travelers.iter().any(|t| t.pos.floor().as_ivec3() == cell)
                || self.livestock.iter().any(|a| Vec3::from_array(a.pos).floor().as_ivec3() == cell)
                || self.wild_critters.iter().any(|w| Vec3::from_array(w.pos).floor().as_ivec3() == cell)
                || self.hostiles.iter().any(|h| h.hp > 0.0 && Vec3::from_array(h.pos).floor().as_ivec3() == cell) {
                return;
            }
            //赶路期间可能有家具或相邻猎场先占了这块地。
            if self.snare_site_free(cell) {
                let first = zone.traps.is_empty();
                if first {
                    let rocky = zone.rocky;
                    self.trapping_zones[zi].trap_timer = self.trapping_rules().check_interval_hours;
                    self.trapping_zones[zi].spawn_hours = self.next_lure_interval(rocky);
                }
                let trap = TrapperTrap { cell, armed: true, caught: None, enhanced: perks.enhanced };
                trap.sync_occupancy(&mut self.terrain, &self.resources, true);
                let zone = &mut self.trapping_zones[zi];
                zone.traps.push(trap);
                zone.armed_traps += 1;
                let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
                self.events.push(SimEvent::TrapperWork { pos, armed: true });
            }
            self.plan_next_snare(zi);
            return;
        }
        if zone.trap_timer > 0.0 || self.town(town).inventory_full() { return; }
        let Some(idx) = zone.traps.iter().position(|t| t.cell == cell) else { return };
        let trap = self.take_snare(zi, idx);
        if let Some(animal) = trap.caught {
            let limit = 1 + usize::from(self.citizens[citizen].compassion(self) >= self.resources.animal_care().extra_pet_compassion);
            if perks.tame_chance > 0.0 && !self.citizens[citizen].avoid_taming
                && self.trapping_rules().allowed_pets.as_ref().is_none_or(|pets|
                    animal.kind.species().is_some_and(|kind| pets.contains(&kind)))
                && self.wild_critters.iter().filter(|w| w.pet_of == Some(who)).count() < limit
                && self.next_rand_f32() < perks.tame_chance {
                let nearby = crate::scheduler::adjacent_preferred_cells(&self.terrain, cell);
                let release = self.closest_exit(citizen, cell, nearby).unwrap_or(cell);
                self.adopt_pet(animal.id, animal.kind, release, who);
                self.award_job_action(citizen, "befriend_pet");
            } else {
                let rolls = if perks.extra_loot { self.resources.careers.trapper_loot_rolls } else { 1 };
                self.events.push(SimEvent::TrapHarvest { pos: cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5) });
                self.collect_wild_products(animal.kind, cell, town, rolls);
            }
            //驯服会先获得交友经验，随后的收夹仍按成功捕获结算。
            self.award_job_action(citizen, "successful_trap");
        } else {
            self.award_job_action(citizen, "unsuccessful_trap");
        }
    }
}
