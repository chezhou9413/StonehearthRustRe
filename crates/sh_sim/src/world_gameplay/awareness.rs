use sh_assets::i18n::ExpectText as _;
use glam::Vec3;

use super::combat_sight;
use crate::{Citizen, GameWorld, HostileUnit};

//本轮索敌共用的位置与威胁。视野按脚下格取整，连通区域按站立高度确定。
pub(super) struct Target {
    pub id: u32,
    pub owner: u8,
    pub pos: Vec3,
    pub grid: Vec3,
    pub region: u32,
    pub menace: f32,
}

//猎物、怪物和机关目标使用同一套距离与受伤权重，四格内不再按远近拉开差距。
pub(super) fn target_score(threat: f32, distance_sq: f32, hp: f32, max_hp: f32, focus_max: f32) -> f32 {
    threat * (max_hp / hp).min(focus_max) / distance_sq.sqrt().max(4.0)
}

impl HostileUnit {
    //战士和机关按目标当前生命值决定是否集火。
    pub(crate) fn target_score(&self, threat: f32, distance_sq: f32, focus_max: f32) -> f32 {
        target_score(threat, distance_sq, self.hp, self.max_hp, focus_max)
    }
}

impl GameWorld {
    //驻军、同一波出击的队员和同阶段的可汗援军互为友军。
    pub(super) fn enemy_allies(&self, a: &HostileUnit, b: &HostileUnit) -> bool {
        (a.camp_id == b.camp_id && (a.camp_id.is_some() || (a.wave_id != 0 && a.wave_id == b.wave_id)))
            || a.target_town == b.target_town && a.target_story(&self.towns).is_some_and(|story| {
                story.khan.guard_tier(a.id).is_some_and(|tier| story.khan.guard_tier(b.id) == Some(tier))
            })
    }

    //同一目标受到多次攻击时，友军只检查一次距离和遮挡。受击者获得完整威胁，旁观者按比例登记。
    pub(super) fn share_enemy_threats(&mut self, nearby: &mut Vec<usize>) {
        if self.spatial.enemy_hits.is_empty() { return; }
        let ratio = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.we_need_rules_engagement_get").constants.melee.ally_ratio;
        let max_sight = self.spatial.battle_sight.iter().copied().fold(0.0, f32::max);
        self.spatial.enemy_hits.sort_unstable_by_key(|h| h.0);
        for hits in self.spatial.enemy_hits.chunk_by(|a, b| a.0 == b.0) {
            let index = hits[0].0;
            let victim = &self.hostiles[index];
            if victim.hp > 0.0 {
                let aggro = &mut self.enemy_memory.entry(victim.id).or_default().aggro;
                for &(_, attacker, amount) in hits { *aggro.entry(attacker).or_default() += amount; }
            }
            if ratio <= 0.0 || (victim.camp_id.is_none() && victim.wave_id == 0
                && victim.target_story(&self.towns).and_then(|story| story.khan.guard_tier(victim.id)).is_none()) { continue; }
            let pos = Vec3::from_array(victim.pos);
            self.spatial.hostiles.query_radius(pos.floor(), max_sight, nearby);
            for &j in nearby.iter() {
                let ally = &self.hostiles[j];
                if j == index || ally.hp <= 0.0 || !self.enemy_allies(victim, ally) { continue; }
                let from = Vec3::from_array(ally.pos);
                let sight = self.spatial.battle_sight[j];
                if from.floor().distance_squared(pos.floor()) > sight * sight || !combat_sight(&self.terrain, from, pos) {
                    continue;
                }
                let aggro = &mut self.enemy_memory.entry(ally.id).or_default().aggro;
                for &(_, attacker, amount) in hits { *aggro.entry(attacker).or_default() += amount * ratio; }
            }
        }
        self.spatial.enemy_hits.clear();
    }

    //居民和牧师共用视野半径，墙后的敌人需要先露面才能进入记录。
    pub(crate) fn sees_opponent(&self, c: &Citizen, pos: Vec3) -> bool {
        let sight = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hearthlings_need_visual_range").constants.battle.sight_sq;
        c.pos.floor().distance_squared(pos.floor()) <= sight && combat_sight(&self.terrain, c.pos, pos)
    }

    //按居民编号错开视野更新。直接交战和击败时另行登记，避免两次采样之间漏掉短战斗。
    pub(super) fn observe_hostiles(&mut self) {
        let sight = self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.hearthlings_need_visual_range").constants.battle.sight_sq.sqrt();
        let mut nearby = Vec::new();
        for c in &self.citizens {
            if (self.tick_count + u64::from(c.id)) % 20 != 0 || c.golem.is_some() || self.on_expedition(c)
                || c.is_incapacitated() || !(self.job_work(c).is_combat && self.job_can_level(c)
                    || c.has_trait_uri("stonehearth:traits:courageous")) { continue; }
            self.spatial.hostiles.query_radius(c.pos, sight, &mut nearby);
            for &j in &nearby {
                let h = &self.hostiles[j];
                if self.spatial.battle_menace[j] <= 0.0
                    || self.enemy_memory.get(&h.id).is_some_and(|m| m.seen_by.contains_key(&c.id)) { continue; }
                if self.sees_opponent(c, Vec3::from_array(h.pos)) {
                    self.enemy_memory.entry(h.id).or_default().seen_by.insert(c.id, 0.0);
                }
            }
        }
    }

    //同一居民遭到集火时，附近队友只检查一次视线。每个敌人的仇恨独立累计。
    pub(super) fn share_combat_threats(&mut self) {
        if self.spatial.battle_hits.is_empty() { return; }
        self.index_active_citizens();
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.world_gameplay.we_need_rules_engagement_get").constants;
        let sight = rules.battle.sight_sq.sqrt();
        let mut nearby = Vec::new();
        self.spatial.battle_hits.sort_unstable_by_key(|h| h.0);
        for hits in self.spatial.battle_hits.chunk_by(|a, b| a.0 == b.0) {
            let victim = &self.citizens[hits[0].0];
            for &(_, attacker, damage) in hits {
                let seen = &mut self.enemy_memory.entry(attacker).or_default().seen_by;
                *seen.entry(victim.id).or_default() += damage;
            }
            if rules.melee.ally_ratio <= 0.0 { continue; }
            let pos = victim.pos.floor();
            self.spatial.citizens.query_radius(pos, sight, &mut nearby);
            for &i in &nearby {
                let c = &self.citizens[i];
                if c.owner != victim.owner || c.id == victim.id || c.golem.is_some() || self.on_expedition(c)
                    || c.pos.floor().distance_squared(pos) > rules.battle.sight_sq
                    || !combat_sight(&self.terrain, c.pos, victim.pos) { continue; }
                for &(_, attacker, damage) in hits {
                    let seen = &mut self.enemy_memory.entry(attacker).or_default().seen_by;
                    *seen.entry(c.id).or_default() += damage * rules.melee.ally_ratio;
                }
            }
        }
        self.spatial.battle_hits.clear();
    }
}
