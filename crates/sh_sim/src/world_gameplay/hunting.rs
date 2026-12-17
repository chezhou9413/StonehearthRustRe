use glam::Vec3;
use crate::buffs::BuffKind;
use crate::combat::CombatTarget;
use crate::ecology::HuntState;
use crate::embark::KingdomKind;
use crate::{CitizenTask, CombatEffect, GameWorld, JobId, SimEvent, WildCritter};
use super::archer;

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
    pub(super) fn available_to_hunt(&self) -> bool {
        self.pet_of.is_none() && self.pet.is_none() && self.handler.is_none()
            && self.lure.is_none() && self.poultry.is_none() && self.pasture_visit.is_none()
    }
}

impl GameWorld {
    //动物的生命上限来自合并后的实体定义，未受伤时不在存档中重复保存。
    pub fn hunt_health(&self, w: &WildCritter) -> Option<(f32, f32)> {
        if !w.available_to_hunt() { return None; }
        let data = self.resources.vanilla.as_ref().expect("狩猎需要物种定义");
        let species = w.kind.hunt_species(&data.animal_products)?;
        Some((w.hunt.as_ref().map_or(species.max_health, |s| s.hp), species.max_health))
    }

    //仅在有动作或在途实体引用野生动物时重建编号索引。
    pub(super) fn index_hunts(&mut self) {
        if self.projectiles.iter().any(|p| matches!(p.target, CombatTarget::Wildlife { .. }))
            || self.citizens.iter().any(|c| matches!(c.task, CitizenTask::Fight {
                target: Some(CombatTarget::Wildlife { .. }), ..
            }))
        {
            self.spatial.battle_wildlife.rebuild(&self.wild_critters, |w| w.id);
        }
    }

    //飞行过程中被领养、被捕获或离场的目标不能再受击。
    pub(super) fn hunt_position(&self, id: u32) -> Option<Vec3> {
        let w = &self.wild_critters[self.spatial.battle_wildlife.get(id)?];
        self.hunt_health(w)?;
        Some(Vec3::from_array(w.pos))
    }

    //正常战斗与个人命令已先处理。空闲或巡逻中的弓手从附近能看见的猎物中选择最近一只。
    pub(super) fn assign_archer_hunts(&mut self) {
        if self.wild_critters.is_empty() { return; }
        let mut indexed = false;
        let mut nearby = Vec::new();
        for i in 0..self.citizens.len() {
            let c = &self.citizens[i];
            if c.job != JobId::Archer || c.attack_cd > 0.0 || c.attack_recovery > 0.0
                || self.player_kingdom(c.owner) != KingdomKind::NorthernAlliance
                || self.combat_stance(c) != super::CombatStance::Aggressive
                || !self.available_for_patrol(c) { continue; }
            if !indexed {
                self.spatial.wild_critters.reset(self.terrain.size_x(), self.terrain.size_z());
                for (j, w) in self.wild_critters.iter().enumerate() {
                    if self.hunt_health(w).is_some() {
                        self.spatial.wild_critters.insert(j, w.pos[0] as i32, w.pos[2] as i32);
                    }
                }
                indexed = true;
            }
            let attack = self.attack_reach(c);
            let range = attack.against(0.5);
            let launch = attack.launch.expect("弓箭手已配置发射参数");
            let area = super::ranged::FiringArea { range, launch, leash: None };
            self.spatial.wild_critters.query_radius(c.pos.floor(), range, &mut nearby);
            let mut best = None;
            let mut closest = (f32::INFINITY, u32::MAX);
            for &j in &nearby {
                let w = &self.wild_critters[j];
                let feet = Vec3::from_array(w.pos);
                let dir = feet - c.pos;
                let key = (dir.length_squared(), w.id);
                if key >= closest || !area.can_shoot(&self.terrain, c.pos, feet) { continue; }
                closest = key;
                best = Some((w.id, dir.x.atan2(dir.z)));
            }
            if let Some((id, yaw)) = best {
                self.begin_fighter_task(i, Some(CombatTarget::Wildlife { id, owner: c.owner }));
                self.citizens[i].yaw = yaw;
                self.begin_archer_action(i, launch.kind);
            }
        }
    }

    //先扣除本次接触前的灼烧。首次受击只从命中时刻计时，首个致命事件移除编号。
    pub(super) fn hit_wildlife(&mut self, hit: HuntHit) {
        let Some(i) = self.spatial.battle_wildlife.get(hit.id) else { return };
        let Some((hp, _)) = self.hunt_health(&self.wild_critters[i]) else { return };
        let hunt = &mut self.wild_critters[i].hunt;
        if hit.power.is_some() && hunt.is_none() {
            *hunt = Some(Box::new(HuntState { hp, buffs: Default::default(), burn_owner: hit.owner }));
        }
        let rules = &self.resources.vanilla.as_ref().expect("狩猎需要职业表").constants.archery.arrows;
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
        let state = self.wild_critters[i].hunt.as_mut().expect("已建立本次狩猎状态");
        state.hp -= damage;
        if applied == Some(BuffKind::FireArrowDot) { state.burn_owner = hit.owner; }
        let rules = &self.resources.vanilla.as_ref().expect("狩猎需要职业表").constants.archery.arrows;
        let effect = archer::impact(&mut state.buffs, applied.filter(|_| state.hp > 0.0), hit.shooter, hit.feet, hit.at, rules);
        self.events.push(SimEvent::FlightImpact { at: hit.at, effect });
        if state.hp <= 0.0 {
            let w = self.spatial.battle_wildlife.swap_remove_at(&mut self.wild_critters, i, |w| w.id);
            self.finish_hunt(w, hit.owner, hit.at);
        }
    }

    //直接命中和后续灼烧都在动物实际倒下的位置按所属城镇结算一次。
    pub(super) fn finish_hunt(&mut self, animal: WildCritter, owner: u8, at: f32) {
        let data = self.resources.vanilla.clone().expect("狩猎需要物种定义");
        let species = animal.kind.hunt_species(&data.animal_products).expect("狩猎物种需要死亡掉落");
        let pos = Vec3::from_array(animal.pos);
        self.events.push(SimEvent::FlightImpact { at, effect: CombatEffect::Defeat { pos, actor: Some(animal.id) } });
        self.flight_removals.wildlife.push((animal, at));
        self.drop_animal_loot(Some(owner), pos.floor().as_ivec3(), &species.loot);
    }
}
