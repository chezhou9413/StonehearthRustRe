use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::Vec3;
use super::tentacle::{Target, Tentacle};
use super::HOUR;
use crate::building::ConstructionPhase;
use crate::resources::SimEvent;
use crate::{CitizenRace, CombatEffect, FarmPlotState, GameWorld, HostileUnit, MonsterKind};

impl GameWorld {
    //高频事件每次四选一，前一轮的触手不会挡住新一轮。
    pub(super) fn spawn_titan_incident(&mut self, owner: u8) {
        let choice = self.next_rand_u32() % 4;
        self.show_titan_cast();
        match choice {
            0 => self.snare_citizen(owner),
            1 => self.blight_crops(owner),
            2 => self.threaten_building(owner),
            _ => {
                let Some(pos) = self.titan_ground(owner, [60, 180], 4) else { return };
                let count = 2 + (self.next_rand_u32() % 2) as usize;
                self.spawn_town_squad(Some(owner), pos, &[MonsterKind::CorruptHearthling, MonsterKind::CorruptWolf], count);
                self.titan_alert(Some(owner), "i18n(sim.campaigns_titan.corps_decays)".into(), "i18n(sim.campaigns_titan.corruption_population_wolf_approaching_they)".into(), Vec3::from_array(pos));
            }
        }
    }

    //触手可被常规作战命令选中，但不会离开目标追击居民。
    fn spawn_tentacle(&mut self, owner: u8, kind: MonsterKind, pos: Vec3, yaw: f32, target: Target, target_name: String) {
        let unit = self.alloc_entity_id();
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_titan.touching_requires_battle_data").tentacles;
        let health = match target {
            Target::Citizen(_) => rules.trap.health,
            Target::Building(_) | Target::LostBuilding => rules.siege.health,
        };
        self.hostiles.push(HostileUnit {
            id: unit, kind, pos: pos.to_array(), yaw, hp: health, max_hp: health, stats: Default::default(),
            attack_cd: 0.0, target_citizen: None, siege_aim: None, raiding: false, spawn_pos: pos.to_array(),
            wave_id: 0, target_town: Some(owner), camp_id: None, healing_target: None, custom_name: Some(kind.label().into()),
            anim_time: 0.0, moving: false, attack_anim_timer: 0.0, melee_pose: None, melee_sound: None, panic: None, gear_pulse: Default::default(), template: None, guard: None, armor: 0.0,
            buffs: Default::default(), carried_loot: None, defeated_by: None, swing_count: 0, patrol_timer: 0.0,
            retreat_goal: None, repath_timer: 0.0, path: Default::default(),
        });
        self.campaigns.titan.tentacles.push(Tentacle {
            unit, pos, yaw, target_name, target, started: self.sim_time,
            next_tick: self.sim_time + rules.tick_hours * HOUR, resolved: false, closing: false, dying_at: None,
        });
        self.events.push(SimEvent::Combat(CombatEffect::MonsterAttack { from: pos, to: pos, kind }));
    }

    //按到营火距离的平方抽选非战斗居民，先释放手上的物料和任务锁。
    fn snare_citizen(&mut self, owner: u8) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_titan.entangled_tentacles_require_battle_data");
        let rules = &data.tentacles;
        let home = self.player_camp(owner);
        let mut weight = 0.0;
        let mut candidates = Vec::new();
        for (i, c) in self.citizens.iter().enumerate() {
            if c.owner != owner || c.is_incapacitated() || (rules.exclude_combat && c.job.is_combat())
                || c.race == CitizenRace::Construct || self.on_expedition(c)
                || self.campaigns.titan.snared(c.id) { continue; }
            weight += c.pos.distance_squared(home);
            candidates.push((i, weight));
        }
        let roll = self.next_rand_f32() * weight;
        let Some((ci, _)) = candidates.into_iter().find(|&(_, w)| w > roll) else { return };
        let id = self.citizens[ci].id;
        crate::scheduler::interrupt_citizen_task(self, ci, false);
        crate::survival_tasks::release_citizen_personal_locks(self, id);
        crate::survival_tasks::drop_held_item_now(self, ci);
        self.citizens[ci].conversation = None;
        let pos = self.citizens[ci].pos;
        let name = self.citizens[ci].name.clone();
        self.citizens[ci].set_anim(crate::AnimState::Idle, true);
        let yaw = (self.next_rand_u32() % 4) as f32 * std::f32::consts::FRAC_PI_2;
        self.spawn_tentacle(owner, MonsterKind::SnaringTentacle, pos, yaw, Target::Citizen(id), name.clone());
        self.titan_alert(Some(owner), lang::message("sim.campaigns_titan.s_tangled_tentacle", &[format_args!("{name}")]), lang::message("sim.campaigns_titan.every_game_minutes_lost_give", &[format_args!("{:.0}", rules.tick_hours * 60.0), format_args!("{}", rules.damage)]), pos);
    }

    //逐株判定枯死，保留耕地、作物选择和未受害植株，取消失效的收获任务。
    fn blight_crops(&mut self, owner: u8) {
        let mut count = 0;
        let mut last = None;
        for i in 0..self.farm_plots.len() {
            let plot = &self.farm_plots[i];
            if !matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. } | FarmPlotState::Renewing { .. })
                || plot.owner != owner
                || self.next_rand_f32() > 0.25 { continue; }
            self.clear_field_crop(i);
            count += 1;
            last = Some(self.farm_plots[i].world_center());
        }
        if let Some(pos) = last {
            self.titan_alert(Some(owner), lang::message("sim.campaigns_titan.titan_s_disease_crop_dead", &[format_args!("{count}")]), "i18n(sim.campaigns_titan.farmers_will_able_replant_their)".into(), pos);
        }
    }

    //只攻击本城已竣工的建筑，落点沿四面外墙抽取。
    fn threaten_building(&mut self, owner: u8) {
        let candidates: Vec<_> = self.buildings.iter().filter(|b| b.owner == owner && b.phase == ConstructionPhase::Completed
            && !self.campaigns.titan.tentacles.iter().any(|t| !t.resolved && t.dying_at.is_none() && matches!(t.target, Target::Building(id) if id == b.id)))
            .map(|b| (b.id, b.name.clone(), b.origin, b.size)).collect();
        if candidates.is_empty() { return; }
        self.topology.ensure_fresh(&mut self.terrain);
        let (id, name, origin, size) = candidates[(self.next_rand_u32() as usize) % candidates.len()].clone();
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_titan.we_need_battle_data_attack");
        let rules = &data.tentacles;
        let regions: std::collections::HashSet<_> = self.citizens.iter().filter(|c| {
            c.owner == owner && !c.is_incapacitated() && !self.on_expedition(c)
        }).map(|c| self.topology.region_of(c.cell_pos())).collect();
        let max = origin + size;
        for _ in 0..rules.tries {
            let d = 1 + (self.next_rand_u32() % rules.distance) as i32;
            let u = self.next_rand_f32();
            let x = origin.x + (u * size.x as f32) as i32;
            let z = origin.z + (u * size.z as f32) as i32;
            let (x, z) = match self.next_rand_u32() % 4 {
                0 => (origin.x - d, z),
                1 => (origin.x + size.x - 1 + d, z),
                2 => (x, origin.z - d),
                _ => (x, origin.z + size.z - 1 + d),
            };
            //抽中的格子不可站立时只向周围搜索，不把触手放到建筑内部或屋顶。
            for r in 0..=rules.radius {
                for dx in -r..=r {
                    for dz in -r..=r {
                        if dx.abs().max(dz.abs()) != r { continue; }
                        let (x, z) = (x + dx, z + dz);
                        if (origin.x..max.x).contains(&x) && (origin.z..max.z).contains(&z) { continue; }
                        let Some((p, _)) = self.camp_ground(x, z, origin.y, |id| regions.contains(&id)) else { continue };
                        let pos = Vec3::from_array(p);
                        let wall = pos.clamp(origin.as_vec3(), max.as_vec3());
                        let yaw = (wall.x - pos.x).atan2(wall.z - pos.z);
                        self.spawn_tentacle(owner, MonsterKind::BuildingTentacle, pos, yaw, Target::Building(id), name.clone());
                        self.titan_alert(Some(owner), lang::message("sim.campaigns_titan.we_ve_got_target_our", &[format_args!("{name}")]), lang::message("sim.campaigns_titan.game_starts_hour_destroys_tentacle", &[format_args!("{}", rules.delay_hours)]), pos);
                        return;
                    }
                }
            }
        }
    }
}
