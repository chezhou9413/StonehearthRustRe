use glam::{IVec3, Vec3};
use sh_assets::native::abi;
use crate::{GameWorld, pathfinder::find_path_to_any, scheduler::adjacent_preferred_cells,
    world_gameplay::{combat_sight, standing_cell, step_along_voxel_path}};
use sh_assets::modifiers::companion::{Companion, Element, Motion};
use crate::{AnimState, PetCombat};

//选择对应的骨架动作，时长和命中点由配置指定。
pub fn attack_pose(motion: Motion) -> AnimState {
    match motion {
        Motion::Melee => AnimState::MeleeSwing,
        Motion::Bite => AnimState::Bite,
        Motion::Claws => AnimState::Claws,
        Motion::ChromaticBreath => AnimState::DragonChromaticBreath,
        Motion::FireBreath => AnimState::DragonFireBreath,
        Motion::IceBreath => AnimState::DragonIceBreath,
        Motion::NatureBreath => AnimState::DragonNatureBreath,
    }
}

impl crate::WildCritter {
    //内置生物使用普通单体近战，自定义单位读取注册表中的动作。
    pub fn companion_rules<'a>(&self, resources: &'a sh_assets::defs::ResourceCatalog) -> &'a Companion {
        static BASIC: std::sync::LazyLock<Companion> = std::sync::LazyLock::new(Companion::default);
        self.mod_critter(resources).map_or(&BASIC, |def| &def.profile)
    }
}

//绕目标外圈挑选落脚格：只留离目标够远、能站人的格子，避免体型大的龙和敌人模型重叠。
fn pet_ring_cells(terrain: &crate::VoxelWorld, enemy: Vec3, min_dist: f32, max_dist: f32) -> Vec<IVec3> {
    let center = standing_cell(enemy);
    let span = max_dist.min(16.0).ceil() as i32;
    let mut out = Vec::new();
    for dz in -span..=span {
        for dx in -span..=span {
            let d = ((dx as f32) * (dx as f32) + (dz as f32) * (dz as f32)).sqrt();
            if d < min_dist || d > max_dist { continue; }
            for y in [center.y, center.y + 1, center.y - 1] {
                let x = center.x + dx;
                let z = center.z + dz;
                if terrain.is_walkable(x, y, z) {
                    out.push(IVec3::new(x, y, z));
                    break;
                }
            }
        }
    }
    out
}

impl GameWorld {
    //只给最后一击的施加者记一次经验，持续伤害保留相同来源。
    pub(crate) fn reward_companion(&mut self, actor: u32) -> Option<u8> {
        if self.citizens.index_of(actor).is_some() { return None; }
        let w = self.wild_critters.iter_mut().find(|w| w.id == actor)?;
        let profile = w.companion_rules(&self.resources);
        let pet = w.pet_combat.as_mut()?;
        if pet.hp > 0.0 { pet.gain_exp(profile, profile.xp_per_kill); }
        Some(pet.owner)
    }

    //范围技锁定出手时的地面点，原目标死亡或离开后仍可波及附近敌人。
    fn resolve_pet_strike(&mut self, wi: usize, target: u32, center: [f32; 3], pet: &PetCombat, cfg: &Companion) {
        let source = self.wild_critters[wi].id;
        let mut hits = Vec::new();
        let point = Vec3::from_array(center);
        if cfg.radius > 0.0 {
            for (j, h) in self.hostiles.iter().enumerate() {
                if h.hp <= 0.0 || self.hostile_at_truce(h) { continue; }
                let dist = Vec3::from_array(h.pos).distance_squared(point);
                if dist <= cfg.radius * cfg.radius { hits.push((j, dist, h.id)); }
            }
            hits.sort_unstable_by(|a, b| (a.2 != target).cmp(&(b.2 != target))
                .then(a.1.total_cmp(&b.1)).then(a.2.cmp(&b.2)));
        } else if let Some(j) = self.hostiles.index_of(target) {
            let h = &self.hostiles[j];
            let origin = Vec3::from_array(self.wild_critters[wi].pos);
            let pos = Vec3::from_array(h.pos);
            if h.hp > 0.0 && !self.hostile_at_truce(h) && origin.distance(pos) <= cfg.reach.max(cfg.body_radius + 1.2)
                && combat_sight(&self.terrain, origin, pos) { hits.push((j, 0.0, h.id)); }
        }
        for (j, _, id) in hits.into_iter().take(cfg.targets) {
            let damage = self.damage_after_armor(pet.power, self.hostiles[j].armor * (1.0 - cfg.pierce), Some(0.0));
            if let Some(effect) = cfg.effect {
                let value = (effect.base + f32::from(pet.level - 1) * effect.growth).min(effect.cap);
                let time = u64::from(effect.seconds);
                let a = &mut self.hostiles[j].ailments;
                match effect.kind {
                    Element::Poison => a.apply_poison(self.tick_count, time, value, source),
                    Element::Burn => a.apply_burn(self.tick_count, time, value, source),
                    Element::Slow => a.apply_slow(self.tick_count, time, value),
                    Element::Vulnerable => a.apply_vuln(self.tick_count, time, value),
                }
            }
            let amount = self.element_hit(j, source, abi::HIT_SKILL, damage, cfg.effect.map_or(0, |e| e.kind as u8));
            if amount > 0.0 && self.hostiles[j].hp > 0.0 {
                *self.enemy_memory.entry(id).or_default().aggro.entry(source).or_default() += amount;
            }
        }
    }

    //战斗宠物每步先找最近的活敌人；贴身起手，等动作播到命中帧才结算一次伤害，一轮动作播完再开下一轮。
    pub(crate) fn advance_pet_combat(&mut self, wi: usize, dt: f32) -> bool {
        let Some(mut pet) = self.wild_critters[wi].pet_combat else { return true; };
        if pet.hp <= 0.0 { return false; }
        let resources = self.resources.clone();
        let cfg = self.wild_critters[wi].companion_rules(&resources);
        //出手动作倒计时，时间到就回到普通待机。
        if let Some(mut anim) = pet.attack_anim {
            anim.remaining -= dt;
            pet.attack_anim = (anim.remaining > 0.0).then_some(anim);
        }
        //到了命中帧才结算这一下，伤害与吐息/挥击动作同步出现。
        if let Some(hit) = pet.pending_hit.filter(|p| self.tick_count >= p.at_tick) {
            pet.pending_hit = None;
            self.resolve_pet_strike(wi, hit.target_id, hit.center, &pet, cfg);
        }
        let tick_dt = crate::calendar::FIXED_TICK_DT;
        let pos = Vec3::from_array(self.wild_critters[wi].pos);
        //保持仍在追击范围内的目标。空闲时错峰搜索，上一目标被击败时直接重新索敌。
        let mut target = self.hostiles.index_of(pet.last_target).filter(|&j| {
            let h = &self.hostiles[j];
            h.hp > 0.0 && !self.hostile_at_truce(h)
                && Vec3::from_array(h.pos).distance_squared(pos) <= cfg.chase * cfg.chase
        });
        if target.is_none() && (pet.last_target != 0 || (self.tick_count + u64::from(self.wild_critters[wi].id)).is_multiple_of(5)) {
            target = self.hostiles.iter().enumerate().filter(|(_, h)| h.hp > 0.0 && !self.hostile_at_truce(h))
                .filter_map(|(j, h)| {
                    let d = Vec3::from_array(h.pos).distance_squared(pos);
                    (d <= cfg.aggro * cfg.aggro).then_some((j, d, h.id))
                }).min_by(|a, b| a.1.total_cmp(&b.1).then(a.2.cmp(&b.2))).map(|(j, _, _)| j);
        }
        let Some(j) = target else {
            pet.last_target = 0;
            let w = &mut self.wild_critters[wi];
            w.moving = false;
            w.path.clear();
            w.anim_time += dt;
            self.wild_critters[wi].pet_combat = Some(pet);
            return true;
        };
        let enemy = Vec3::from_array(self.hostiles[j].pos);
        let enemy_id = self.hostiles[j].id;
        pet.last_target = enemy_id;
        let delta = enemy - pos;
        let base_speed = self.wild_critters[wi].wild_move_speed(&self.resources);
        let speed = base_speed * pet.speed_mult.max(0.1);
        let body_radius = self.wild_critters[wi].body_radius(&self.resources);
        let reach = cfg.reach.max(body_radius + 1.2);
        if delta.length_squared() <= reach * reach && combat_sight(&self.terrain, pos, enemy) {
            {
                let w = &mut self.wild_critters[wi];
                w.path.clear();
                w.moving = false;
                w.yaw = delta.x.atan2(delta.z);
                w.anim_time += dt;
            }
            //上一轮动作播完、没有等着结算的这一下，并且攻速冷却到了才起手。
            if pet.pending_hit.is_none() && pet.attack_anim.is_none() && self.tick_count >= pet.next_hit {
                let state = attack_pose(cfg.motion);
                let duration = cfg.duration / pet.attack_speed;
                let hit_delay = cfg.contact / pet.attack_speed;
                let interval = (cfg.cooldown / pet.attack_speed / tick_dt).ceil() as u64;
                //一轮动作没播完不能重播：攻击间隔至少留出一整轮动作的时间。
                let period = interval.max((duration / tick_dt).ceil() as u64).max(1);
                pet.next_hit = self.tick_count + period;
                pet.attack_anim = Some(crate::PetAttackAnim { state, remaining: duration, duration });
                pet.pending_hit = Some(crate::ecology::PetPendingHit {
                    target_id: enemy_id,
                    at_tick: self.tick_count + ((hit_delay / tick_dt).ceil() as u64).max(1),
                    center: enemy.to_array(),
                });
            }
            self.wild_critters[wi].pet_combat = Some(pet);
            return true;
        }
        let w = &mut self.wild_critters[wi];
        w.anim_time += dt;
        if (self.tick_count + u64::from(w.id)) % 10 == 0
            && (w.path.is_empty() || enemy.distance_squared(Vec3::from_array(w.wander_target)) > 2.0)
        {
            let start = standing_cell(pos);
            //大型单位绕到目标外圈落脚，不走进目标所在格，避免模型穿进怪物身体。
            let mut goals = if body_radius > 0.6 {
                pet_ring_cells(&self.terrain, enemy, (body_radius + 0.4).min(reach), reach)
            } else {
                adjacent_preferred_cells(&self.terrain, standing_cell(enemy))
            };
            goals.retain(|&p| self.topology.are_connected(start, p));
            if goals.is_empty() {
                goals = adjacent_preferred_cells(&self.terrain, standing_cell(enemy));
                goals.retain(|&p| self.topology.are_connected(start, p));
            }
            w.wander_target = enemy.to_array();
            w.path.clear();
            if !goals.is_empty() && let Some(path) = find_path_to_any(&self.terrain, start, &goals) {
                w.path.extend(path.into_iter().skip_while(|&p| p == start));
            }
        }
        w.moving = step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, speed, dt);
        self.wild_critters[wi].pet_combat = Some(pet);
        true
    }

    //敌人的主目标近战或箭矢直接命中战斗宠物：按宠物护甲和敌人穿甲结算。
    pub(crate) fn hit_pet_damage(&mut self, id: u32, power: f32, pierce: f32) {
        let Some(wi) = self.wild_critters.iter().position(|w| w.id == id && w.pet_combat.is_some()) else { return };
        let Some(mut pet) = self.wild_critters[wi].pet_combat else { return };
        if pet.hp <= 0.0 { return; }
        let armor = pet.armor.max(0.0) * (1.0 - pierce.clamp(0.0, 1.0));
        let net = self.damage_after_armor(power, armor, None);
        let before = pet.hp;
        pet.hp = (pet.hp - net).max(0.0);
        if pet.hp <= 0.0 && before > 0.0 {
            log::info!("战斗宠物 {} 被击败（承受 {:.0} 伤害）", id, net);
        }
        self.wild_critters[wi].pet_combat = Some(pet);
    }

    //敌人的范围攻击也会波及身旁的战斗宠物，按宠物护甲减免后再扣生命；主目标不重复受击。
    pub(crate) fn enemy_pet_hits(&mut self, from: Vec3, radius: f32, damage: f32, skip: Option<u32>) {
        for wi in 0..self.wild_critters.len() {
            if skip == Some(self.wild_critters[wi].id) { continue; }
            let Some(mut pet) = self.wild_critters[wi].pet_combat else { continue };
            if pet.hp <= 0.0 { continue; }
            let p = Vec3::from_array(self.wild_critters[wi].pos);
            if p.distance_squared(from) > radius * radius { continue; }
            let net = self.damage_after_armor(damage, pet.armor, None);
            pet.hp = (pet.hp - net).max(0.0);
            self.wild_critters[wi].pet_combat = Some(pet);
        }
    }
}
