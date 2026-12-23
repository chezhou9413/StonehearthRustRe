use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::{abilities::{Beast, Summon}, native::abi};
use crate::{CombatEffect, CritterKind, GameWorld, LivestockKind, SimEvent, pathfinder::find_path_to_any,
    scheduler::adjacent_preferred_cells, world_gameplay::{combat_sight, standing_cell, step_along_voxel_path}};
use super::Unit;

//跟随动物同步到存档和客机，原施法者获得击杀归属。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(crate) struct BoundBeast {
    pub slot: usize,
    pub(crate) owner: u8,
    caster: u32,
    damage: f32,
    speed: f32,
    target: u32,
    until: u64,
    next_hit: u64,
}

impl crate::WildCritter {
    //召唤物锁定目标后开始追击，丢失目标就恢复普通动作。
    pub fn summon_in_combat(&self) -> bool {
        self.summon.is_some_and(|beast| beast.target != 0)
    }

    //从下一击的冷却时间推回本次出手时刻，刚召唤和追击中都不播放攻击。
    pub fn summon_attack_age(&self, world: &GameWorld) -> Option<f32> {
        let beast = self.summon?;
        if self.moving || beast.target == 0 || beast.next_hit <= world.tick_count { return None; }
        let interval = self.summon_spec(&world.resources)?.interval_ticks.get();
        let elapsed = u64::from(interval) - (beast.next_hit - world.tick_count);
        Some(elapsed as f32 * crate::calendar::FIXED_TICK_DT)
    }

    //粒子按实际存续时间播放，和居民交谈重置的动作时钟相互独立。
    pub fn summon_effect(&self, world: &GameWorld) -> Option<(usize, f32)> {
        let binding = self.summon?;
        let pack = world.resources.abilities.skills[binding.slot].summon.as_ref()?;
        if pack.effects.is_empty() { return None; }
        let start = binding.until - u64::from(pack.duration_ticks.get());
        Some((binding.slot, world.tick_count.saturating_sub(start) as f32 * crate::calendar::FIXED_TICK_DT))
    }
}

//保持物种与普通动物的模型、步态一致。
fn species(kind: Beast) -> CritterKind {
    match kind {
        Beast::Poyo => CritterKind::Grazing(LivestockKind::Poyo),
        Beast::Rabbit => CritterKind::Rabbit,
        Beast::Fox => CritterKind::Fox,
        Beast::Raccoon => CritterKind::Raccoon,
        Beast::Beetle => CritterKind::Beetle,
        Beast::Ant => CritterKind::BitsyAnt,
        Beast::Squirrel => CritterKind::Squirrel,
        Beast::Doodles => CritterKind::Doodles,
        Beast::Whelp => CritterKind::CopperWhelp,
    }
}

impl GameWorld {
    //一次施法只生成一群，范围效果不会对每个目标再召唤一群。
    pub(super) fn summon_pack(&mut self, i: usize, slot: usize, target: u32, pack: &Summon) {
        let caster = self.citizens[i].id;
        let center = self.citizens[i].cell_pos();
        let owner = self.citizens[i].owner;
        let count = pack.spirit_per_member.map_or(pack.count, |cost|
            self.citizens[i].condition_spirit(&self.resources).div_ceil(cost.get()).max(pack.count));
        let (damage, speed) = if let Some([scale, add]) = pack.caster_muscle {
            let rule = &self.resources.vanilla.as_ref().unwrap().constants.battle;
            let muscle = self.citizens[i].muscle(self) * scale + add;
            (pack.damage + muscle * rule.muscle_factor + rule.muscle_base,
                self.citizens[i].effective_move_speed(self) + pack.speed)
        } else { (pack.damage, pack.speed) };
        let mut spots = if let Some([near, far]) = pack.spawn_range {
            self.placement_cells(center, near.into(), far.into())
                .filter(|&p| self.terrain.is_walkable(p.x, p.y, p.z) && self.topology.are_connected(center, p))
                .take(usize::from(count)).collect::<Vec<_>>()
        } else {
            let mut cells = adjacent_preferred_cells(&self.terrain, center);
            cells.retain(|&p| self.topology.are_connected(center, p));
            cells
        };
        if spots.is_empty() { spots.push(center); }
        for n in 0..usize::from(count) {
            let roll = self.next_rand_u32() as usize % (pack.species.len() + pack.pet_ids.len());
            let kind = match pack.species.get(roll) {
                Some(&beast) => species(beast),
                None => self.pet_appearance(pack.pet_ids[roll - pack.species.len()]),
            };
            let wi = self.spawn_critter(kind, spots[n % spots.len()]);
            self.wild_critters[wi].summon = Some(BoundBeast {
                slot, owner, caster, target, damage, speed, until: self.tick_count + u64::from(pack.duration_ticks.get()),
                next_hit: self.tick_count,
            });
        }
    }

    //优先追击施法目标，击倒后转向主人当前交战的敌人。退场由动物循环统一结算。
    pub(crate) fn advance_summon(&mut self, wi: usize, mut beast: BoundBeast, dt: f32) -> bool {
        if self.tick_count >= beast.until {
            self.stop_summon_chat(wi);
            return false;
        }
        let target = (beast.target != 0).then(|| self.active_unit(Unit::hostile(beast.target))).flatten()
            .or_else(|| {
                let ci = self.active_unit(Unit::citizen(beast.caster))?;
                let id = self.citizens[ci].fighting_monster()?;
                self.active_unit(Unit::hostile(id))
            });
        let Some(j) = target else {
            if beast.target != 0 {
                beast.target = 0;
                let delay = (1.0 + self.next_rand_f32() * 4.0) * crate::calendar::SIM_SECONDS_PER_HOUR / 60.0;
                let w = &mut self.wild_critters[wi];
                w.summon = Some(beast);
                w.path.clear();
                w.idle_timer = delay;
            }
            self.summon_chat(wi, beast.owner, dt);
            let w = &mut self.wild_critters[wi];
            w.anim_time += dt;
            w.moving = !w.path.is_empty() &&
                step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, beast.speed, dt);
            return true;
        };
        if beast.target == 0 { self.stop_summon_chat(wi); }
        beast.target = self.hostiles[j].id;
        let skill = &self.resources.abilities.skills[beast.slot];
        let pack = skill.summon.as_ref().unwrap();
        let enemy = Vec3::from_array(self.hostiles[j].pos);
        let w = &mut self.wild_critters[wi];
        let pos = Vec3::from_array(w.pos);
        let delta = enemy - pos;
        w.anim_time += dt;
        if delta.length_squared() <= pack.reach * pack.reach && combat_sight(&self.terrain, pos, enemy) {
            w.path.clear();
            w.moving = false;
            w.yaw = delta.x.atan2(delta.z);
            if self.tick_count >= beast.next_hit {
                beast.next_hit = self.tick_count + u64::from(pack.interval_ticks.get());
                w.summon = Some(beast);
                let damage = self.damage_after_armor(beast.damage, self.hostiles[j].armor * (1.0 - skill.pierce), Some(0.0));
                let dealt = self.monster_hit(j, beast.caster, abi::HIT_SKILL, damage);
                if dealt > 0.0 && self.hostiles[j].hp > 0.0 {
                    *self.enemy_memory.entry(beast.target).or_default().aggro.entry(beast.caster).or_default() += dealt;
                }
                self.events.push(SimEvent::Combat(CombatEffect::body_impact(enemy)));
                return true;
            }
        } else {
            //错开同批召唤物的寻路，只在敌人移开或原路径已走完时重算。
            if (self.tick_count + u64::from(w.id)) % 10 == 0
                && (w.path.is_empty() || enemy.distance_squared(Vec3::from_array(w.wander_target)) > 2.0) {
                let start = standing_cell(pos);
                let mut goals = adjacent_preferred_cells(&self.terrain, standing_cell(enemy));
                goals.retain(|&p| self.topology.are_connected(start, p));
                w.wander_target = enemy.to_array();
                w.path.clear();
                if !goals.is_empty() && let Some(path) = find_path_to_any(&self.terrain, start, &goals) {
                    w.path.extend(path.into_iter().skip_while(|&p| p == start));
                }
            }
            w.moving = step_along_voxel_path(&self.terrain, &mut w.pos, &mut w.yaw, &mut w.path, beast.speed, dt);
        }
        w.summon = Some(beast);
        true
    }
}
