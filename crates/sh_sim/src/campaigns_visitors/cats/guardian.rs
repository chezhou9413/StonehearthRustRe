use sh_assets::i18n::ExpectText as _;
use glam::Vec3;

use super::{Guardian, Response, Swipe, standing_cell};
use crate::combat::defense::Defender;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use crate::survival::add_vanilla_thought;
use crate::world_gameplay::combat_sight;
use crate::{AnimState, CombatEffect, GameWorld, MonsterKind, SimEvent};

impl GameWorld {
    //杰克只响应到访后的首次交战。记下事发地点，出发时不要求杰克自己已经看见袭击者。
    pub(crate) fn alert_jacko(&mut self, owner: u8, attacker: usize) {
        let Some(mut cat) = self.towns[owner as usize].story.visits.cats[0] else { return };
        if cat.leaving.is_some() || cat.guardian.is_some() { return; }
        let hp = self.guardian_form().max_health.base;
        let enemy = &self.hostiles[attacker];
        cat.guardian = Some(Guardian {
            hp, max_hp: hp, motion: AnimState::Idle,
            next_thought: crate::campaigns_visitors::visit_hour(self) + 0.25,
            attack_end: 0.0, next_attack: 0.0, strike: None,
            target: Some(enemy.id), destination: Some(enemy.pos.into()),
        });
        let Some(w) = self.wild_critters.iter_mut().find(|w| w.id == cat.id) else { return };
        w.path.clear();
        w.anim_time = 0.0;
        w.idle_timer = 0.0;
        w.moving = false;
        self.towns[owner as usize].story.visits.cats[0] = Some(cat);
        self.events.push(SimEvent::JackoTransformed { pos: w.pos.into() });
    }

    //守护形态使用自己的视野与遮挡，沿用战士的威胁、伤势和换目标权重。
    fn jacko_target(&self, g: &Guardian, pos: Vec3, sight: f32) -> Option<usize> {
        let rules = &self.resources.vanilla.as_ref().expect_text("sim.campaigns_visitors.guardians_need_fight_parameters").constants.melee;
        let mut best = 0.0;
        let mut target = None;
        for (j, h) in self.hostiles.iter().enumerate() {
            if h.hp <= 0.0 || h.kind == MonsterKind::TitanGary || self.hostile_at_truce(h) { continue; }
            let at = Vec3::from_array(h.pos);
            if pos.floor().distance_squared(at.floor()) > sight * sight { continue; }
            let locked = Some(h.id) == g.target;
            let priority = if locked { rules.player_threshold } else { 1.0 };
            let score = h.target_score(self.hostile_menace(h), pos.distance_squared(at), rules.focus_max) * priority;
            if score > best && combat_sight(&self.terrain, pos, at) {
                best = score;
                target = Some(j);
            }
        }
        target
    }

    //交战持续期间每十五个游戏分钟鼓舞附近居民。攻击收势后可以追逐，恢复结束后才可再次挥爪。
    pub(super) fn protect_with_jacko(&mut self, owner: u8, g: &mut Guardian, wi: usize, now: f32, dt: f32) {
        let data = self.resources.vanilla.clone().expect_text("sim.campaigns_visitors.guardian_animals_need_original_data");
        let pos = Vec3::from_array(self.wild_critters[wi].pos);
        if now >= g.next_thought {
            g.next_thought += 0.25;
            for c in self.citizens.iter_mut().filter(|c| c.owner == owner && c.pos.distance_squared(pos) <= 400.0
                && self.terrain.has_line_of_sight(pos + Vec3::Y, c.pos + Vec3::Y)) {
                add_vanilla_thought(c, Some(&data.traits_thoughts), "stonehearth:thoughts:kitties:jacko", "i18n(sim.campaigns_visitors.jack_watching_over_us)", 25, 48.0);
            }
        }
        if self.sim_time < g.attack_end || g.strike.is_some() { return; }
        let form = MonsterKind::Jacko.tuning(&data).expect_text("sim.campaigns_visitors.core_package_lacks_jack_s");
        let sight = form.moves.sight.expect_text("sim.campaigns_visitors.guardians_lacked_vision");
        let target = self.jacko_target(g, pos, sight);
        let w = &mut self.wild_critters[wi];
        w.idle_timer -= dt;
        if let Some(j) = target {
            let enemy = &self.hostiles[j];
            let at = Vec3::from_array(enemy.pos);
            if g.target != Some(enemy.id) { w.idle_timer = 0.0; }
            g.target = Some(enemy.id);
            g.destination = Some(at);
            let melee = form.moves.melee(w.id).expect_text("sim.campaigns_visitors.guardian_doesn_t_have_close");
            let radius = enemy.tuning(&data).map_or(0.5, |def| def.moves.radius);
            let reach = melee.range - 0.5 + radius;
            if pos.distance_squared(at) <= reach * reach {
                w.path.clear();
                w.yaw = (at.x - pos.x).atan2(at.z - pos.z);
                if self.sim_time < g.next_attack { return; }
                let attack = crate::melee::choose_attack(form.moves.attacks(w.id), &mut self.rng_state)
                    .expect_text("sim.campaigns_visitors.guardians_lacked_capture_action");
                let action = attack.action;
                let rules = &data.constants.battle;
                let power = melee.damage + form.muscle.base * rules.muscle_factor + rules.muscle_base;
                w.anim_time = 0.0;
                g.motion = crate::world_gameplay::strikes::animation(action.motion);
                g.attack_end = self.sim_time + attack.clip.as_ref().expect_text("sim.campaigns_visitors.s_lack_animation_guardian_beast").end;
                g.next_attack = g.attack_end + rules.attack_recovery;
                g.strike = Some(Swipe {
                    victim: enemy.id, at: self.sim_time + action.contact,
                    power: power * action.primary.damage, defense: Response::Incoming,
                });
                if let Some((sound, _)) = &attack.sound {
                    self.events.push(SimEvent::JackoSwipe { pos, sound: *sound });
                }
                return;
            }
        } else if g.destination.is_some_and(|at| pos.distance_squared(at) <= 4.0) {
            g.destination = None;
            g.target = None;
            w.path.clear();
        }
        if let Some(at) = g.destination && w.idle_timer <= 0.0 {
            w.idle_timer = 0.75;
            let cells = adjacent_preferred_cells(&self.terrain, standing_cell(at));
            w.path = find_path_to_any(&self.terrain, standing_cell(pos), &cells).unwrap_or_default().into();
        }
    }

    //空间索引刷新后再结算抓击。提前停战、离场或成功防御都不会产生普通命中。
    pub(crate) fn advance_guardian_strike(&mut self, owner: u8, dt: f32) {
        let Some(id) = self.towns[owner as usize].story.visits.guardian_target() else { return };
        let Some(mut swipe) = self.towns[owner as usize].story.visits.cats[0].as_mut()
            .and_then(|cat| cat.guardian.as_mut()).and_then(|g| g.strike.take()) else { return };
        let Some(j) = self.spatial.battle_hostiles.get(swipe.victim) else { return };
        let enemy = &self.hostiles[j];
        if enemy.hp <= 0.0 || self.hostile_at_truce(enemy) { return; }
        let Some(w) = self.wild_critters.iter().find(|w| w.id == id) else { return };
        let remaining = swipe.at - self.sim_time;
        let elapsed = if matches!(swipe.defense, Response::Incoming) { 0.0 } else { dt };
        self.advance_response(Defender::Enemy(j), w.pos.into(), remaining, elapsed, dt, &mut swipe.defense);
        if remaining > 0.0001 {
            let g = self.towns[owner as usize].story.visits.cats[0].as_mut().and_then(|cat| cat.guardian.as_mut()).expect_text("sim.campaigns_visitors.form_guardian_during_wave_claws");
            g.strike = Some(swipe);
            return;
        }
        let feet = Vec3::from_array(self.hostiles[j].pos);
        if self.defended(Defender::Enemy(j), swipe.defense, feet + Vec3::Y * 1.1) { return; }
        let damage = self.damage_after_armor(swipe.power, self.hostiles[j].armor, None);
        self.hostiles[j].hp -= damage;
        if self.hostiles[j].hp <= 0.0 { self.hostiles[j].defeated_by = Some(id); }
        self.events.push(SimEvent::Combat(CombatEffect::body_impact(feet)));
        self.record_aggro(j, id, damage);
        self.enemy_panic_on_hit(j, id);
    }
}
