use sh_assets::i18n as lang;
use super::{
    CitizenTask, GameWorld, IVec3, PetAction, PetState, Vec3, adjacent_preferred_cells,
    citizen_stand_cell, find_path_to_any, pet_cell,
};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::world_gameplay::social::{available, interruptible};

impl GameWorld {
    //优先认主人的专属床，无专属床时按所属城镇的旗帜定位。
    fn pet_home(&self, owner: u8, who: u32) -> Option<IVec3> {
        self.furniture.iter().find(|f| f.built && f.owner == owner && f.is_bed && f.owner_citizen == Some(who))
            .map(|f| f.cell).or_else(|| self.players.iter().find(|p| p.player_id == owner && p.is_camp_placed)
            .map(|p| Vec3::from_array(p.camp_center).floor().as_ivec3()))
    }

    //警报打断进食、交谈和跟随。抵达安全点两格以内后原地等待解除。
    pub(super) fn pet_alert(&mut self, wi: usize, owner: u8, who: u32, at: IVec3, pet: &mut PetState) -> bool {
        if !self.town(owner).town_alert {
            if matches!(pet.action, PetAction::Safety { .. }) {
                self.wild_critters[wi].path.clear();
                pet.action = PetAction::Follow;
                pet.next_search = 0.0;
                pet.next_visit = 0.0;
            }
            return false;
        }
        self.cancel_pet_chat(self.wild_critters[wi].id, pet.action);
        if let PetAction::Safety { cell } = pet.action {
            if (cell - at).length_squared() <= 4 { self.wild_critters[wi].path.clear(); }
            if pet.next_search > 0.0 { return true; }
        }
        pet.next_search = 0.25;
        let Some(cell) = self.pet_home(owner, who) else {
            self.wild_critters[wi].path.clear();
            pet.action = PetAction::Safety { cell: at };
            return true;
        };
        let w = &mut self.wild_critters[wi];
        if !matches!(pet.action, PetAction::Safety { cell: old } if cell == old) { w.path.clear(); }
        pet.action = PetAction::Safety { cell };
        if (cell - at).length_squared() > 4 && w.path.is_empty() {
            let goals = adjacent_preferred_cells(&self.terrain, cell);
            if let Some(path) = find_path_to_any(&self.terrain, at, &goals) { w.path = path.into(); }
        }
        true
    }

    //正式交谈先从本城抽取十人，日常拜访可以选择其他合作城镇的朋友。
    pub(crate) fn animal_friend(&mut self, raw_pos: [f32; 3], owner: u8, who: Option<u32>, talk: bool) -> Option<usize> {
        let p = Vec3::from_array(raw_pos);
        let start = pet_cell(raw_pos);
        let mut sample = [0usize; 10];
        let mut nearby = Vec::new();
        let pool = if talk {
            //等概率无放回抽样，十人以上也只为十个候选检查视线与通路。
            let mut seen = 0;
            for i in 0..self.citizens.len() {
                if self.citizens[i].owner != owner { continue; }
                seen += 1;
                let slot = if seen <= sample.len() { seen - 1 }
                    else { (self.next_rand_f32() * seen as f32) as usize };
                if slot < sample.len() { sample[slot] = i; }
            }
            &mut sample[..seen.min(10)]
        } else {
            nearby.extend(0..self.citizens.len());
            nearby.as_mut_slice()
        };
        let n = pool.len();
        let social = *self.resources.social_rules();
        let mut count = 0;
        for j in 0..n {
            let i = pool[j];
            let c = &self.citizens[i];
            if c.pos.distance_squared(p) <= social.friend_distance.powi(2) && !c.is_incapacitated()
                && c.race != crate::CitizenRace::Construct
                && !self.town(c.owner).town_alert && !self.campaigns.titan.snared(c.id)
                && !matches!(c.task, CitizenTask::DepartTown { .. })
                && (!talk || (interruptible(self, c) && self.terrain.has_line_of_sight(p + Vec3::Y * 0.5, c.pos + Vec3::Y)))
                && self.topology.are_connected(start, citizen_stand_cell(c)) {
                pool[count] = i;
                count += 1;
            }
        }
        let pool = &pool[..count];
        if pool.is_empty() { return None; }
        //正式交谈按抽样人数计算主人的权重，筛掉无路可达的朋友后不改变该权重。
        let other = if talk { u64::from(social.citizen_weight) } else { 1 };
        let owner = if talk { n as u64 * u64::from(social.owner_weight) } else { pool.len() as u64 * 10 };
        let weight = |id| if Some(id) == who { owner } else { other };
        let total: u64 = pool.iter().map(|&i| weight(self.citizens[i].id)).sum();
        let mut roll = u64::from(self.next_rand_u32() >> 8) % total;
        for &i in pool {
            let id = self.citizens[i].id;
            if roll < weight(id) { return Some(i); }
            roll -= weight(id);
        }
        unreachable!("{}", lang::tr("sim.pets.extraction_value_conversation_should_fall"))
    }

    //跟随和拜访只去能从当前楼层走到的邻格。目标没离开原落点时沿用当前路线。
    fn approach_resident(&mut self, wi: usize, target: IVec3) -> bool {
        let w = &self.wild_critters[wi];
        let start = pet_cell(w.pos);
        let mut goals = adjacent_preferred_cells(&self.terrain, target);
        goals.retain(|&p| self.topology.are_connected(start, p)
            && crate::nav::topology::can_step_between(&self.terrain, p, target)
            && !self.terrain.is_ladder(p.x, p.y, p.z));
        if goals.is_empty() && self.topology.are_connected(start, target) {
            goals.push(target);
        }
        if w.path.back().is_some_and(|end| goals.contains(end)) { return true; }
        //远途沿连通分块寻路，矿道和上下楼不能按地表高度选路标。
        if !goals.is_empty() && let Some(path) = crate::pathfinder::work_path(self, start, &goals)
            && path.last() != Some(&start) {
            self.wild_critters[wi].path = path.into();
            return true;
        }
        self.wild_critters[wi].path.clear();
        false
    }

    //正式问候在移动之前发起，单纯陪伴时宠物自行接近，不占用居民任务。
    fn visit_friend(&mut self, wi: usize, friend: u32, talk: bool, pet: &mut PetState) {
        if talk {
            self.begin_pet_chat(wi, friend, pet);
            return;
        }
        let raw_pos = self.wild_critters[wi].pos;
        let p = Vec3::from_array(raw_pos);
        let Some(ci) = self.citizens.iter().position(|c| c.id == friend && !c.is_incapacitated()) else {
            self.wild_critters[wi].path.clear();
            pet.action = PetAction::Follow;
            return;
        };
        let c = &self.citizens[ci];
        if self.town(c.owner).town_alert || self.campaigns.titan.snared(friend)
            || matches!(c.task, CitizenTask::DepartTown { .. })
        {
            self.wild_critters[wi].path.clear();
            pet.action = PetAction::Follow;
            return;
        }
        let c_pos = c.pos;
        let target_cell = citizen_stand_cell(c);
        let d = c_pos - p;
        if d.length_squared() <= 9.0 && self.terrain.has_line_of_sight(p + Vec3::Y * 0.5, c_pos + Vec3::Y) {
            let w = &mut self.wild_critters[wi];
            w.path.clear();
            w.yaw = d.x.atan2(d.z);
            w.anim_time = 0.0;
            pet.action = PetAction::Chat { friend, stage: super::ChatStage::Company, left: 3.0 };
        } else if pet.next_visit <= 0.0 {
            self.wild_critters[wi].path.clear();
            pet.action = PetAction::Follow;
        } else if self.wild_critters[wi].path.is_empty() || self.wild_critters[wi].idle_timer <= 0.0 {
            if self.approach_resident(wi, target_cell) {
                self.wild_critters[wi].idle_timer = 1.5;
            } else {
                pet.action = PetAction::Follow;
            }
        }
    }

    //召唤物只在脱战时使用动物交谈流程，不占用居民的宠物名额。
    pub(crate) fn summon_chat(&mut self, wi: usize, owner: u8, dt: f32) {
        let w = &mut self.wild_critters[wi];
        w.idle_timer -= dt;
        if let Some(mut pet) = w.pet.take() {
            if let PetAction::Chat { friend, stage, left } = pet.action {
                self.advance_pet_chat(wi, &mut pet, friend, stage, left - dt);
                if matches!(pet.action, PetAction::Chat { .. }) {
                    self.wild_critters[wi].pet = Some(pet);
                } else {
                    self.wild_critters[wi].idle_timer = SIM_SECONDS_PER_HOUR;
                }
            }
        } else if w.idle_timer <= 0.0 {
            let (pos, id) = (w.pos, w.id);
            w.idle_timer = SIM_SECONDS_PER_HOUR / 12.0;
            if let Some(i) = self.animal_friend(pos, owner, None, true) {
                let mut pet = PetState::new(&self.resources, id, false);
                self.begin_pet_chat(wi, self.citizens[i].id, &mut pet);
                if matches!(pet.action, PetAction::Chat { .. }) { self.wild_critters[wi].pet = Some(pet); }
            }
        }
    }

    //重新加入战斗或退场时解除正在听它说话的居民。
    pub(crate) fn stop_summon_chat(&mut self, wi: usize) {
        let w = &mut self.wild_critters[wi];
        if let Some(pet) = w.pet.take() {
            let id = w.id;
            w.path.clear();
            self.cancel_pet_chat(id, pet.action);
        }
    }

    //科达主动拜访正在休息的本城居民，只有实际结束的对话才消耗次数。
    pub(crate) fn step_koda_chat(&mut self, owner: u8, wi: usize, dt: f32) {
        let mut pet = self.wild_critters[wi].pet.unwrap();
        let pet_id = self.wild_critters[wi].id;
        self.wild_critters[wi].idle_timer -= dt;
        pet.next_visit -= dt / SIM_SECONDS_PER_HOUR;
        if self.town(owner).town_alert {
            self.cancel_pet_chat(pet_id, pet.action);
            self.wild_critters[wi].path.clear();
            pet.action = PetAction::Follow;
        } else {
            match pet.action {
                PetAction::Chat { friend, stage, left } => self.advance_pet_chat(wi, &mut pet, friend, stage, left - dt),
                PetAction::Visit { friend, .. } => self.visit_friend(wi, friend, true, &mut pet),
                _ if self.wild_critters[wi].idle_timer <= 0.0 => {
                    let raw_pos = self.wild_critters[wi].pos;
                    let pos = Vec3::from_array(raw_pos);
                    let start = pet_cell(raw_pos);
                    //排除本次来访已获得科达想法的居民，避免对同一人重复结算。
                    let friend = self.citizens.iter().filter(|c| c.owner == owner && available(self, c)
                        && c.conversation.is_none() && c.path.is_empty()
                        && !c.thoughts.iter().any(|t| t.key == "stonehearth:thoughts:kitties:koda")
                        && c.pos.distance_squared(pos) <= self.resources.social_rules().friend_distance.powi(2)
                        && self.topology.are_connected(start, citizen_stand_cell(c))
                        && self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, c.pos + Vec3::Y))
                        .min_by(|a, b| a.social_satisfaction.total_cmp(&b.social_satisfaction)).map(|c| c.id);
                    if let Some(friend) = friend {
                        pet.action = PetAction::Visit { friend, talk: true };
                        pet.next_visit = 1.0;
                        self.visit_friend(wi, friend, true, &mut pet);
                        if matches!(pet.action, PetAction::Follow) {
                            self.wild_critters[wi].idle_timer = 1.0;
                        }
                    } else {
                        self.wild_critters[wi].idle_timer = 1.0;
                    }
                }
                _ => {}
            }
        }
        self.wild_critters[wi].pet = Some(pet);
    }

    //先看是否需要跟上主人，再根据社交需要选择玩耍或陪伴。
    pub(super) fn step_pet_social(&mut self, wi: usize, ci: Option<usize>, owner: u8, who: u32,
                                  pet: &mut PetState, hours: f32) {
        let w = &mut self.wild_critters[wi];
        w.idle_timer -= hours * SIM_SECONDS_PER_HOUR;
        if !matches!(pet.action, PetAction::Chat { .. })
            && crate::world_gameplay::resume_step(&self.terrain, Vec3::from_array(w.pos), &mut w.path) {
            return;
        }
        match pet.action {
            PetAction::Chat { friend, stage, left } => {
                self.advance_pet_chat(wi, pet, friend, stage, left - hours * SIM_SECONDS_PER_HOUR);
                return;
            }
            PetAction::Visit { friend, talk } => {
                self.visit_friend(wi, friend, talk, pet);
                return;
            }
            _ => {}
        }
        let raw_pos = self.wild_critters[wi].pos;
        let p = Vec3::from_array(raw_pos);
        let resident = ci.map(|i| &self.citizens[i]).filter(|c| !matches!(c.task, CitizenTask::DepartTown { .. }));
        let following = matches!(pet.action, PetAction::SeekingOwner);
        //隔着楼板或还在梯子上时不能仅凭直线距离判定已追上主人。主人入座后检查座位旁的落脚点。
        if following && resident.is_none_or(|c| {
            let at = pet_cell(raw_pos);
            let target = citizen_stand_cell(c);
            let stand = target.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            p.distance_squared(stand) <= 64.0 && (at.y - target.y).abs() <= 1
                && !self.terrain.is_ladder(at.x, at.y, at.z)
                && self.terrain.has_line_of_sight(p + Vec3::Y * 0.5, stand + Vec3::Y)
        }) {
            pet.action = PetAction::Follow;
            self.wild_critters[wi].path.clear();
            return;
        }
        if following && self.wild_critters[wi].idle_timer > 0.0 { return; }
        if !following && pet.next_visit > 0.0 { return; }
        //主人外派时不追赶离场位置，仍可在本城与其他居民互动。
        let seek = !following && resident.is_some_and(|c| p.distance_squared(c.pos) > 16.0 * 16.0
            && self.pet_home(owner, who).is_some_and(|home| {
                p.distance_squared(home.as_vec3()) >= 64.0 * 64.0
                    || (pet.social.value < self.resources.social_rules().follow && c.pos.distance_squared(home.as_vec3()) < 64.0 * 64.0)
            }));
        if let Some(c) = resident && (following || seek) {
            //主人跨层或通道临时堵塞时保留跟随意图，按寻路间隔重新取主人的站位。
            pet.action = PetAction::SeekingOwner;
            self.approach_resident(wi, citizen_stand_cell(c));
            self.wild_critters[wi].idle_timer = 1.5;
        } else {
            let talk = pet.social.value < self.resources.social_rules().pet_talk;
            pet.next_visit = 1.0;
            if let Some(i) = self.animal_friend(raw_pos, owner, Some(who), talk) {
                let friend = self.citizens[i].id;
                pet.action = PetAction::Visit { friend, talk };
                self.wild_critters[wi].idle_timer = 0.0;
            }
        }
    }
}
