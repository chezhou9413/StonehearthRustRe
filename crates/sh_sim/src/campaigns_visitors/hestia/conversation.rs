use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::hestia::{Rules, Traveler};

use super::{CitizenRace, GameWorld, Guest};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::AnimState;
use crate::pathfinder::find_path_to_any;
use crate::scheduler::adjacent_preferred_cells;
use crate::survival::{BubbleKind, ConversationCue, ConversationOutcome, TalkSubject};
use crate::world_gameplay::social::available;

//每位旅人都保留自己的态度和社交冷却，居民忙碌时不抢占其工作。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(super) struct Social {
    value: f32,
    pulse_at: f32,
    check: f32,
    opinions: Vec<i8>,
    approaching: Option<u32>,
}

impl Social {
    //不指定立场的话题在第一次见面时由各人独立决定。
    pub(super) fn new(world: &mut GameWorld, def: &Traveler, rules: &Rules) -> Self {
        let opinions = rules.subjects.iter().map(|s| {
            s.sentiment.unwrap_or_else(|| (world.next_rand_u32() % 3) as i8 - 1)
        }).collect();
        Self {
            value: world.loot_count(def.initial) as f32,
            pulse_at: rules.pulse[0] + rules.pulse[1] * world.next_rand_f32(),
            check: 0.0, opinions, approaching: None,
        }
    }

    //孤独项链按游戏小时降低社交值，单次效果不能将其降为零。
    pub(super) fn pulse(&mut self, world: &mut GameWorld, def: &Traveler, rules: &Rules, age: f32) {
        if age < self.pulse_at { return; }
        self.pulse_at += rules.pulse[0] + rules.pulse[1] * world.next_rand_f32();
        self.value = (self.value + rules.loss * f32::from(def.social_max)).max(1.0);
    }
}

impl Guest {
    //只在需要交流时找同城可达的空闲居民，走近后复查距离与视线。
    pub(super) fn visit_residents(&mut self, world: &mut GameWorld, owner: u8, def: &Traveler, rules: &Rules, dt: f32) -> bool {
        let social = *world.resources.social_rules();
        self.social.check -= dt;
        let target = self.social.approaching.take();
        if target.is_none() && (self.social.check > 0.0 || self.social.value >= social.talk) {
            return self.gesturing && self.time < def.gestures[1];
        }
        self.social.check = social.retry_hours * SIM_SECONDS_PER_HOUR;
        let pos = Vec3::from_array(self.pos);
        let start = pos.floor().as_ivec3();
        let friend = world.citizens.iter().enumerate().filter(|(_, c)| {
            c.owner == owner && target.is_none_or(|id| id == c.id) && c.path.is_empty() && c.conversation.is_none()
                && c.bubble.is_none() && available(world, c) && c.pos.distance_squared(pos) <= social.friend_distance.powi(2)
                && world.topology.are_connected(c.cell_pos(), start)
        }).min_by(|(_, a), (_, b)| a.pos.distance_squared(pos).total_cmp(&b.pos.distance_squared(pos)));
        let Some((i, citizen)) = friend else { return false; };
        let delta = citizen.pos - pos;
        if delta.length_squared() > social.move_together.powi(2)
            || !world.terrain.has_line_of_sight(pos + Vec3::Y, citizen.pos + Vec3::Y) {
            if target.is_some() { return false; }
            let goals = adjacent_preferred_cells(&world.terrain, citizen.cell_pos());
            let Some(path) = find_path_to_any(&world.terrain, start, &goals) else { return false; };
            self.path = path.into();
            self.social.approaching = Some(citizen.id);
            self.gesturing = false;
            self.time = 0.0;
            return true;
        }
        self.yaw = delta.x.atan2(delta.z);
        self.gesturing = true;
        self.time = 0.0;
        self.talk(world, i, def, rules);
        true
    }

    //对方可以记住旅人带来的话题，固定观点不随交谈改变。
    fn talk(&mut self, world: &mut GameWorld, i: usize, def: &Traveler, rules: &Rules) {
        let index = world.next_rand_u32() as usize % rules.subjects.len();
        let topic = &rules.subjects[index];
        let subject = topic.item.map_or(TalkSubject::Hestia(index as u16), TalkSubject::Item);
        let view = self.social.opinions[index];
        let opinion = world.subject_opinion(i, subject, Some(view));
        let outcome = if view == 0 || opinion == 0 { ConversationOutcome::Indifferent }
            else if view == opinion { ConversationOutcome::Agreement } else { ConversationOutcome::Disagreement };
        let c = &mut world.citizens[i];
        c.preferences.remember(subject, opinion, world.sim_time);
        c.yaw = (self.yaw + std::f32::consts::PI).rem_euclid(std::f32::consts::TAU);
        c.bubble = Some((BubbleKind::Conversation(ConversationCue::Reaction(subject, opinion)), def.gestures[1]));
        let anim = match outcome {
            ConversationOutcome::Agreement => AnimState::TalkYes,
            ConversationOutcome::Disagreement => AnimState::TalkNo,
            ConversationOutcome::Indifferent => AnimState::TalkConsider,
        };
        c.set_anim(anim, true);
        let same_species = c.race == CitizenRace::Human;
        world.finish_talk(i, &def.name, same_species, false, false, outcome);
        self.social.value = world.social_refill(self.social.value, def.social_max);
        if !topic.unvarying && opinion != view && world.next_rand_f32() >= world.resources.social_rules().stay_chance {
            self.social.opinions[index] = if view == 0 { opinion } else { 0 };
        }
    }
}
