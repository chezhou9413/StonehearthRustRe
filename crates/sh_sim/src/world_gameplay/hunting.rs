use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use crate::buffs::BuffKind;
use crate::combat::CombatTarget;
use crate::ecology::HuntState;
use crate::{Citizen, CitizenTask, CombatEffect, GameWorld, SimEvent, WildCritter};
use super::{archer, awareness, panic, ranged, standing_cell};

mod marks;

//命中先按同一时刻的动物位置采样，再依接触顺序分配掉落。
pub(super) struct HuntHit {
    pub id: u32,
    pub owner: u8,
    pub shooter: u32,
    pub power: Option<(f32, Option<BuffKind>)>,
    pub feet: Vec3,
    pub at: f32,
    pub left: f32,
}

impl WildCritter {
    //捕兽、领养和牧场任务优先于自由狩猎。
    pub(crate) fn available_to_hunt(&self) -> bool {
        self.summon.is_none() && self.pet_of.is_none() && self.pet.is_none() && self.handler.is_none()
            && self.lure.is_none() && self.poultry.is_none() && self.pasture_visit.is_none()
    }
}

impl GameWorld {
    //受击后不必等下一次观察。正在逃跑的动物先走完本段，避免来回掉头。
    fn flee_wildlife(&mut self, i: usize, threat: Vec3) {
        let w = &self.wild_critters[i];
        if w.escaping && !w.path.is_empty() { return; }
        let rules = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.animals_need_rules_escape").constants.battle.panic;
        let start = standing_cell(Vec3::from_array(w.pos));
        if let Some(path) = self.escape_route(start, threat, rules) {
            let w = &mut self.wild_critters[i];
            w.path = path;
            w.flee_bait();
            w.escaping = true;
        }
    }

    //按编号分批观察。交战后数组可能已重排，只为有观察需求的批次重建一次附近索引。
    pub(super) fn avoid_wildlife_threats(&mut self) {
        if self.tick_count % 5 != 0 || self.wild_critters.is_empty() { return; }
        let mut residents_indexed = false;
        let mut hostiles_indexed = false;
        let mut hunters = [false; crate::MAX_TOWNS];
        for player in &self.players {
            hunters[player.player_id as usize] = self.hostile_to_animals(player.player_id);
        }
        let may_hunt = hunters.contains(&true);
        let mut nearby = Vec::new();
        for i in 0..self.wild_critters.len() {
            let w = &self.wild_critters[i];
            //赴饵的猎物不接受射击指令，但仍按自己的观察范围和勇气躲避威胁。
            if (self.tick_count / 5 + u64::from(w.id)) % 3 != 0
                || w.escaping && !w.path.is_empty() || w.lure.is_none() && !w.available_to_hunt() { continue; }
            let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.animal_safety_requires_species_catalogue");
            let Some(rules) = w.kind.hunt_species(&data.animal_products).and_then(|s| s.avoidance) else { continue };
            let pos = Vec3::from_array(w.pos);
            //不躲避中立居民的物种只检查有狩猎行为的王国。没有威胁的一方不重建索引。
            let watch_towns = (rules.avoid_neutral || may_hunt) && !self.citizens.is_empty();
            if !watch_towns && self.hostiles.is_empty() { continue; }
            if watch_towns && !residents_indexed {
                self.index_active_citizens();
                residents_indexed = true;
            }
            if !hostiles_indexed && !self.hostiles.is_empty() {
                self.spatial.hostiles.reset(self.terrain.size_x(), self.terrain.size_z());
                for (j, h) in self.hostiles.iter().enumerate() {
                    if h.hp > 0.0 { self.spatial.hostiles.insert(j, h.pos[0] as i32, h.pos[2] as i32); }
                }
                hostiles_indexed = true;
            }
            let radius = rules.max_distance.min(rules.sight);
            let mut best = 0.0;
            let mut threat = None;
            let mut consider = |at: Vec3, menace: f32| {
                let score = panic::threat_score(menace, rules.courage, pos.distance_squared(at),
                    rules.min_distance, rules.max_distance);
                if score > best && self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, at + Vec3::Y) {
                    best = score;
                    threat = Some(at);
                }
            };
            if watch_towns {
                self.spatial.citizens.query_radius(pos, radius, &mut nearby);
                for &j in &nearby {
                    let c = &self.citizens[j];
                    if pos.distance_squared(c.pos) > radius * radius || self.on_expedition(c)
                        || !(rules.avoid_neutral || hunters[c.owner as usize]) { continue; }
                    consider(c.pos, self.citizen_menace(c));
                }
            }
            if hostiles_indexed {
                self.spatial.hostiles.query_radius(pos, radius, &mut nearby);
                for &j in &nearby {
                    let h = &self.hostiles[j];
                    let at = Vec3::from_array(h.pos);
                    if pos.distance_squared(at) <= radius * radius { consider(at, self.hostile_menace(h)); }
                }
            }
            if let Some(at) = threat { self.flee_wildlife(i, at); }
        }
    }

    //猎物敌对关系取决于开局王国的阵营表。
    pub fn hostile_to_animals(&self, owner: u8) -> bool {
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_definition_kingdom");
        data.ecology.kingdoms[self.player_kingdom(owner) as usize].hostile_to_animals
    }

    //动物的生命上限来自合并后的实体定义，未受伤时不在存档中重复保存。
    pub fn hunt_health(&self, w: &WildCritter) -> Option<(f32, f32)> {
        if !w.available_to_hunt() { return None; }
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_definition_species");
        let species = w.kind.hunt_species(&data.animal_products)?;
        Some((w.hunt.as_ref().map_or(species.max_health, |s| s.hp), species.max_health))
    }

    //地图瞄准和房主收令只接受视野内仍可自由狩猎的动物。
    pub fn can_target_prey(&self, w: &WildCritter) -> bool {
        self.terrain_visible(w.pos.into()) && self.hunt_health(w).is_some()
    }

    //职业面板和实际派工共用王国与猎手角色的判定。
    pub fn is_hunter(&self, c: &Citizen) -> bool {
        let job = self.job_work(c);
        job.hunter && job.is_combat && self.hostile_to_animals(c.owner)
    }

    //点名和自主狩猎都服从本职开关和城镇警戒。
    fn hunter_on_duty(&self, c: &Citizen) -> bool {
        self.is_hunter(c) && c.work_orders.job && self.town(c.owner).work_enabled.job
            && !self.town(c.owner).town_alert && !c.is_incapacitated()
            && !c.buffs.has(BuffKind::Lightning)
    }

    //只有能接受战术命令且能远射的猎手才参与点名追猎。
    pub fn can_direct_hunter(&self, c: &Citizen) -> bool {
        self.hunter_on_duty(c) && self.can_join_party(c) && self.attack_reach(c).launch.is_some()
    }

    //单兵只检查本人，混编小队中至少要有一名当值猎手。
    pub fn can_order_hunt(&self, owner: u8, party: u8, citizen: Option<u32>) -> bool {
        if let Some(id) = citizen {
            return self.citizens.index_of(id).is_some_and(|i| {
                let c = &self.citizens[i];
                c.owner == owner && self.can_direct_hunter(c)
            });
        }
        self.citizens.iter().any(|c| c.owner == owner && c.party == Some(party) && self.can_direct_hunter(c))
    }

    //框选标记和飞行中的箭矢复用同一份编号索引。
    pub(super) fn index_hunts(&mut self) {
        let marked = self.towns.iter().any(|t| !t.orders.marked_prey.is_empty());
        if (marked && (self.tick_count % 10 == 0 || self.citizens.iter().any(|c| self.hunt_due(c))))
            || self.projectiles.iter().any(|p| matches!(p.target, CombatTarget::Wildlife { .. }))
            || self.citizens.iter().any(|c| matches!(c.task, CitizenTask::Fight {
                target: Some(CombatTarget::Wildlife { .. }), ..
            }))
        {
            self.spatial.battle_wildlife.rebuild(&self.wild_critters, |w| w.id);
            if marked && self.tick_count % 10 == 0 { self.prune_hunt_marks(); }
        }
    }

    //飞行过程中被领养、被捕获或离场的目标不能再受击。
    pub(super) fn hunt_position(&self, id: u32) -> Option<Vec3> {
        let w = &self.wild_critters[self.spatial.battle_wildlife.get(id)?];
        self.hunt_health(w)?;
        Some(Vec3::from_array(w.pos))
    }

    //空闲猎人轮流观察，已在追踪时每步复核目标。警戒和强制行军不能被狩猎打断。
    pub(super) fn hunt_due(&self, c: &Citizen) -> bool {
        match c.task {
            CitizenTask::Idle | CitizenTask::PatrolDuty { .. }
                if (self.tick_count + u64::from(c.id)) % 10 == 0 => {}
            CitizenTask::Fight { target: Some(CombatTarget::Wildlife { .. }), .. } => {}
            _ => return false,
        }
        c.conversation.is_none() && c.carrying.is_none() && self.hunter_on_duty(c)
    }

    //只有实战和拦截均无目标时才主动狩猎。按威胁、伤势和换人阈值选择，可从视野边缘走近射程。
    pub(super) fn choose_hunt(&mut self, i: usize, area: ranged::AttackArea, indexed: &mut bool,
        nearby: &mut Vec<usize>) -> Option<(CombatTarget, Vec3, f32)> {
        let data = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_definition_species");
        if !*indexed {
            self.spatial.wild_critters.reset(self.terrain.size_x(), self.terrain.size_z());
            for (j, w) in self.wild_critters.iter().enumerate() {
                if w.available_to_hunt() && w.kind.hunt_species(&data.animal_products).is_some() {
                    self.spatial.wild_critters.insert(j, w.pos[0] as i32, w.pos[2] as i32);
                }
            }
            *indexed = true;
        }
        let c = &self.citizens[i];
        let rules = &data.constants;
        let sight = rules.battle.sight_sq;
        let region = self.topology.region_of(c.cell_pos());
        self.spatial.wild_critters.query_radius(c.pos.floor(), sight.sqrt(), nearby);
        let mut rank = (f32::INFINITY, u32::MAX);
        let mut selected = None;
        for &j in nearby.iter() {
            let w = &self.wild_critters[j];
            let at = Vec3::from_array(w.pos);
            if c.pos.floor().distance_squared(at.floor()) > sight || !self.terrain_visible(at) { continue; }
            let species = w.kind.hunt_species(&data.animal_products).expect_text("sim.world_gameplay.only_animals_hunting_definition_indexed");
            let mut threat = species.menace;
            if let Some((center, radius, defend)) = area.leash {
                if defend {
                    let Some(cost) = Self::defense_penalty(center, radius, at, area.range, rules.healing.outside_penalty)
                        else { continue };
                    threat -= cost;
                } else if !super::in_order_area(center, radius, false, at, 0.0) { continue; }
            }
            if threat <= 0.0 { continue; }
            let hp = w.hunt.as_ref().map_or(species.max_health, |s| s.hp);
            let mut score = awareness::target_score(threat, c.pos.distance_squared(at.floor()), hp,
                species.max_health, rules.melee.focus_max);
            let target = CombatTarget::Wildlife { id: w.id, owner: c.owner };
            let current = matches!(c.task, CitizenTask::Fight { target: Some(t), .. } if t == target);
            if current { score *= rules.melee.player_threshold; }
            if (-score, w.id) >= rank { continue; }
            let connected = region != 0 && self.topology.region_of(standing_cell(at)) == region;
            if !connected && !area.can_attack(&self.terrain, c.pos, at) { continue; }
            if !current && !self.sees_opponent(c, at) { continue; }
            rank = (-score, w.id);
            selected = Some((target, at, area.range));
        }
        selected
    }

    //先扣除本次接触前的灼烧。首次受击只从命中时刻计时，首个致命事件移除编号。
    pub(super) fn hit_wildlife(&mut self, hit: HuntHit) {
        let Some(i) = self.spatial.battle_wildlife.get(hit.id) else { return };
        let Some((hp, _)) = self.hunt_health(&self.wild_critters[i]) else { return };
        let hunt = &mut self.wild_critters[i].hunt;
        if hit.power.is_some() && hunt.is_none() {
            *hunt = Some(Box::new(HuntState { hp, buffs: Default::default(), burn_owner: hit.owner }));
        }
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_career_schedule").constants.archery.arrows;
        if let Some(state) = hunt.as_mut()
            && let Some(left) = state.buffs.advance_arrows(&mut state.hp, hit.left, rules)
        {
            let owner = state.burn_owner;
            let w = self.spatial.battle_wildlife.swap_remove_at(&mut self.wild_critters, i, |w| w.id);
            self.finish_hunt(w, owner, self.sim_time - left);
            return;
        }
        let Some((power, status)) = hit.power else {
            self.events.push(SimEvent::FlightImpact { at: hit.at, effect: CombatEffect::body_impact(hit.feet) });
            return;
        };
        let damage = self.damage_after_armor(power, 0.0, None);
        let applied = self.roll_arrow_status(status);
        let state = self.wild_critters[i].hunt.as_mut().expect_text("sim.world_gameplay.hunting_status_established");
        state.hp -= damage;
        if applied == Some(BuffKind::FireArrowDot) { state.burn_owner = hit.owner; }
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hunting_requires_career_schedule").constants.archery.arrows;
        let effect = archer::impact(&mut state.buffs, applied.filter(|_| state.hp > 0.0), hit.shooter, hit.feet, hit.at, rules);
        self.events.push(SimEvent::FlightImpact { at: hit.at, effect });
        if state.hp <= 0.0 {
            let w = self.spatial.battle_wildlife.swap_remove_at(&mut self.wild_critters, i, |w| w.id);
            self.finish_hunt(w, hit.owner, hit.at);
        } else if let Some(shooter) = self.citizens.index_of(hit.shooter)
            && self.wild_critters[i].kind.hunt_species(&self.resources.vanilla.as_ref()
                .expect_text("sim.world_gameplay.hunting_requires_definition_species").animal_products).is_some_and(|s| s.avoidance.is_some())
        {
            self.flee_wildlife(i, self.citizens[shooter].pos);
        }
    }

    //同一发炮弹先采样全部目标，命中后复用狩猎的生命、移除与掉落处理。
    pub(crate) fn orbital_wildlife(&mut self, owner: u8, hits: Vec<(u32, Vec3, f32)>) {
        if hits.is_empty() { return; }
        self.spatial.battle_wildlife.rebuild(&self.wild_critters, |w| w.id);
        for (id, feet, damage) in hits {
            self.hit_wildlife(HuntHit { id, owner, shooter: 0, power: Some((damage, None)),
                feet, at: self.sim_time, left: 0.0 });
        }
    }

    //直接命中和后续灼烧都在动物实际倒下的位置按所属城镇结算一次。
    pub(super) fn finish_hunt(&mut self, animal: WildCritter, owner: u8, at: f32) {
        for town in &mut self.towns { town.orders.marked_prey.remove(&animal.id); }
        let data = self.resources.vanilla.clone().expect_text("sim.world_gameplay.hunting_requires_definition_species");
        let species = animal.kind.hunt_species(&data.animal_products).expect_text("sim.world_gameplay.hunting_species_need_fall");
        let pos = Vec3::from_array(animal.pos);
        self.events.push(SimEvent::FlightImpact { at, effect: CombatEffect::Defeat { pos, actor: Some(animal.id) } });
        self.flight_removals.wildlife.push((animal, at));
        self.drop_animal_loot(Some(owner), pos.floor().as_ivec3(), &species.loot);
    }
}
