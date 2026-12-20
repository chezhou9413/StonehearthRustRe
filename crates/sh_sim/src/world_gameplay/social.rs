use sh_assets::i18n as lang;
mod dialogue;
mod meeting;

use glam::Vec3;
use sh_assets::vanilla::traits_thoughts::TraitsAndThoughtsCatalog;

use crate::building::BuildWorkKind;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::{AnimState, Citizen, CitizenRace, CitizenTask};
use crate::scheduler::interrupt_citizen_task;
use crate::survival::{
    BubbleKind, ConversationOutcome as Outcome, ConversationStage as Stage, ConversationState,
    MoodBand, add_vanilla_thought,
};
use crate::world::GameWorld;

//性格带来的初始想法在接触同伴后会由对应的社交想法替换。
pub(super) fn trait_thoughts(c: &mut Citizen, catalog: Option<&TraitsAndThoughtsCatalog>) {
    let outgoing = c.has_trait_uri("stonehearth:traits:gregarious");
    if outgoing && !c.thoughts.iter().any(|t| matches!(t.key.as_str(),
        "stonehearth:thoughts:traits:enjoys_company" | "stonehearth:thoughts:traits:lonely")) {
        add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:enjoys_company", lang::tr("sim.world_gameplay.i_like_my_people"), 5, 12.0);
    } else if c.has_trait_uri("stonehearth:traits:loner") && !c.thoughts.iter().any(|t| matches!(t.key.as_str(),
        "stonehearth:thoughts:traits:alone_with_thoughts" | "stonehearth:thoughts:traits:annoyed_with_others")) {
        add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:alone_with_thoughts", lang::tr("sim.world_gameplay.just_think_about_things_alone"), 5, f32::MAX);
    }
}

//记录当时的对象名称，离开城镇或改名后仍能读懂想法提示。
pub(crate) fn social_thought(c: &mut Citizen, catalog: Option<&TraitsAndThoughtsCatalog>, name: &str,
                            key: &str, label: &str, delta: i32) {
    add_vanilla_thought(c, catalog, key, label, delta, 12.0);
    if let Some(thought) = c.thoughts.iter_mut().find(|t| t.key == key) {
        thought.conversation_target = Some(name.to_owned());
    }
}

//携带物品、遇险或失去行动能力时不能交谈。
fn free(world: &GameWorld, c: &Citizen) -> bool {
    !world.town(c.owner).town_alert && !world.campaigns.titan.snared(c.id)
        && !c.is_incapacitated() && !c.buffs.has(crate::buffs::BuffKind::Lightning)
        && c.race != CitizenRace::Construct && c.carrying.is_none() && c.carrying_reserve.is_none()
}

//交谈期间转入其他任务表示发生抢占，宠物互动和祈祷也使用此检查。
pub(crate) fn available(world: &GameWorld, c: &Citizen) -> bool {
    matches!(c.task, CitizenTask::Idle) && free(world, c)
}

//围炉时可以和同座火塘旁的居民交谈，不必先让出位置。
fn resting(c: &Citizen) -> bool {
    c.path.is_empty() && matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. })
}

//只打断可让出的低优先级活动，保留玩家下达的移动和专职工作。
pub(crate) fn interruptible(world: &GameWorld, c: &Citizen) -> bool {
    c.conversation.is_none() && free(world, c) && world.walk_response(c).is_none() && matches!(c.task,
        CitizenTask::Idle | CitizenTask::Harvest { .. } | CitizenTask::HaulPickup { .. }
        | CitizenTask::PickingUp { .. } | CitizenTask::Celebrate { round: 1.., .. }
        | CitizenTask::VictoryParty { .. }
        | CitizenTask::BuildWork { kind: BuildWorkKind::PlaceSiteFixture { .. }, .. })
}

//交谈对象需同时满足可视、连通和格距限制。
fn visible(world: &GameWorld, a: &Citizen, b: &Citizen) -> bool {
    a.cell_pos().as_vec3().distance_squared(b.cell_pos().as_vec3()) <= world.resources.social_rules().friend_distance.powi(2)
        && world.topology.are_connected(a.cell_pos(), b.cell_pos())
        && world.terrain.has_line_of_sight(a.pos + Vec3::Y * 1.4, b.pos + Vec3::Y * 1.4)
}

//普通工人不能升级，讲授只面向可升级的初学者。
fn teaches(world: &GameWorld, teacher: &Citizen, student: &Citizen) -> bool {
    student.job_level <= world.resources.experience_rules().student_max_level
        && teacher.has_trait_uri("stonehearth:traits:professor") && world.job_can_level(student)
}

//释放交谈的移动和气泡，不影响抢占任务的新路径及动作。
fn end(c: &mut Citizen) {
    let Some(chat) = c.conversation.take() else { return };
    if matches!(c.task, CitizenTask::Idle | CitizenTask::AdmireFire { .. }) {
        if chat.stage == Stage::Move { c.path.clear(); }
        c.set_anim(AnimState::Idle, true);
    }
    if matches!(c.bubble, Some((BubbleKind::Conversation(_), _))) {
        c.bubble = None;
    }
}

//社交和热量使用独立的个体周期，读档后仍按同一世界和编号计算。
pub(crate) fn social_period(seed: u32, id: u32, seconds: [u16; 2]) -> f32 {
    super::space::personal_interval(seed.rotate_right(9) ^ 0x51a3_28bd, id, seconds)
}

impl GameWorld {
    //合群特质直接指定最终消耗，其他居民按当前职业和等级调整。
    pub fn job_social_multiplier(&self, c: &Citizen) -> Option<f32> {
        if c.has_trait_uri("stonehearth:traits:gregarious") { return None; }
        Some(self.job_benefits(c).social_loss)
    }

    //按居民的社交消耗周期寻找同伴，完全耗尽后改用独立的重试间隔。
    fn social_interval(&mut self, i: usize, dt: f32) -> bool {
        let c = &mut self.citizens[i];
        if c.race == CitizenRace::Construct || c.is_incapacitated() { return false; }
        if c.social_timer > dt {
            c.social_timer -= dt;
            return false;
        }
        let rules = *self.resources.social_rules();
        if c.social_timer != 0.0 && c.social_satisfaction > 0.0 {
            let c = &self.citizens[i];
            let loss = c.trait_effects.social_loss + self.job_social_multiplier(c).map_or(rules.outgoing_loss, |factor| {
                (rules.loss[0] + rules.loss[1] * c.spirit as f32) * factor
            }) * self.mod_state.resident_effects(&self.resources, c).rates.social_loss;
            let c = &mut self.citizens[i];
            c.social_satisfaction = (c.social_satisfaction - loss).max(0.0);
        }
        let need = self.citizens[i].social_satisfaction;
        let interval = if need == 0.0 { rules.retry_hours } else {
            social_period(self.world_seed, self.citizens[i].id, rules.loss_seconds)
        };
        self.citizens[i].social_timer += interval * SIM_SECONDS_PER_HOUR - dt;
        need < rules.talk || need < f32::from(rules.refill) && resting(&self.citizens[i])
    }

    //休息时先找附近同样有空的伙伴，围炉者留在原位，普通闲聊不打断工作。
    fn resting_partner(&self, i: usize) -> Option<usize> {
        let a = &self.citizens[i];
        let range = f32::from(self.resources.labor_rules().wander_radius[1]);
        self.citizens.iter().enumerate().filter_map(|(j, b)| {
            if i == j || b.owner != a.owner || !resting(b) || b.conversation.is_some() || !free(self, b) { return None; }
            let distance = (b.cell_pos() - a.cell_pos()).length_squared();
            match (a.task, b.task) {
                (CitizenTask::AdmireFire { pit, .. }, CitizenTask::AdmireFire { pit: other, .. }) if pit == other => {}
                (CitizenTask::Idle, CitizenTask::Idle) if distance as f32 <= range * range => {}
                _ => return None,
            }
            visible(self, a, b).then_some((distance, j))
        }).min().map(|(_, j)| j)
    }

    //合作城镇随机排序，每个城镇先抽至多十人，再从够近且有空的居民中选一位。
    fn conversation_partner(&mut self, i: usize) -> Option<usize> {
        let mut towns: Vec<_> = self.players.iter().map(|p| p.player_id).collect();
        while !towns.is_empty() {
            let pick = (self.next_rand_f32() * towns.len() as f32) as usize;
            let owner = towns.swap_remove(pick);
            let mut pool: Vec<_> = self.citizens.iter().enumerate()
                .filter_map(|(j, c)| (c.owner == owner).then_some(j)).collect();
            //打乱前十个位置，依次检查与在有效候选中等概率抽取等价。
            for _ in 0..pool.len().min(10) {
                let pick = (self.next_rand_f32() * pool.len() as f32) as usize;
                let j = pool.swap_remove(pick);
                let b = &self.citizens[j];
                if j != i && interruptible(self, b) && visible(self, &self.citizens[i], b) {
                    return Some(j);
                }
            }
        }
        None
    }

    //先确定双方都能说话，再释放采集、搬运和施工的预留。
    fn start_conversation(&mut self, i: usize) {
        let a = &self.citizens[i];
        if a.conversation.is_some() || !free(self, a) || a.has_trait_uri("stonehearth:traits:loner") { return; }
        let by_fire = matches!(a.task, CitizenTask::AdmireFire { .. });
        let j = if resting(a) && let Some(j) = self.resting_partner(i) {
            j
        } else {
            let talk = self.resources.social_rules().talk;
            if a.social_satisfaction >= talk || !interruptible(self, a) { return; }
            let utility = 1.0 - a.social_satisfaction / talk;
            if !matches!(a.task, CitizenTask::Idle) && utility < crate::ai::active_task_band(&a.task) { return; }
            let Some(j) = self.conversation_partner(i) else { return };
            j
        };
        let subject = self.choose_subject(i);
        for (idx, other) in [(i, j), (j, i)] {
            if !by_fire { interrupt_citizen_task(self, idx, false); }
            let (id, pos) = (self.citizens[other].id, self.citizens[other].pos);
            let teacher = teaches(self, &self.citizens[other], &self.citizens[idx]).then_some(id);
            let c = &mut self.citizens[idx];
            let diff = pos - c.pos;
            c.yaw = diff.x.atan2(diff.z);
            c.set_anim(AnimState::TalkListen, true);
            c.conversation = Some(ConversationState {
                partner_id: id, initiator: idx == i, subject, sentiment: None,
                speaking: false, teacher, remaining: 0.0,
                stage: Stage::Greeting, timer: 0.0, outcome: Outcome::Indifferent,
            });
        }
        self.say(i, j, Stage::Greeting);
    }

    //按当前数值和最低补充值取较大值，再在此值至上限之间抽取。
    pub(crate) fn social_refill(&mut self, current: f32, maximum: u16) -> f32 {
        let min = current.ceil().clamp(f32::from(self.resources.social_rules().refill), f32::from(maximum)) as u32;
        (min + (self.next_rand_u32() >> 8) % (u32::from(maximum) - min + 1)) as f32
    }

    //旅人和本城同伴的交谈都能补充社交需求，并按双方态度产生想法。
    pub(crate) fn finish_talk(&mut self, i: usize, name: &str, same_species: bool, joke: bool, beard: bool, outcome: Outcome) {
        let refill = self.social_refill(self.citizens[i].social_satisfaction, self.resources.social_rules().human.maximum);
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        let c = &mut self.citizens[i];
        c.social_satisfaction = refill;
        if c.has_trait_uri("stonehearth:traits:gregarious") {
            c.thoughts.retain(|t| t.key != "stonehearth:thoughts:traits:lonely");
            add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:enjoys_company", lang::tr("sim.world_gameplay.i_like_my_people"), 5, 12.0);
        } else if same_species && c.has_trait_uri("stonehearth:traits:loner") {
            c.thoughts.retain(|t| t.key != "stonehearth:thoughts:traits:alone_with_thoughts");
            add_vanilla_thought(c, catalog, "stonehearth:thoughts:traits:annoyed_with_others", lang::tr("sim.world_gameplay.i_want_alone_while"), -8, 12.0);
        }
        if beard && c.has_trait_uri("stonehearth:traits:magnificent_beard") {
            social_thought(c, catalog, name, "stonehearth:thoughts:traits:deeper_understanding", lang::tr("sim.world_gameplay.i_m_happy"), 2);
        }
        match outcome {
            Outcome::Agreement if joke => social_thought(c, catalog, name, "stonehearth:thoughts:social:great_joke", lang::tr("sim.world_gameplay.i_heard_funny_joke"), 5),
            Outcome::Disagreement if c.trait_effects.jokester =>
                social_thought(c, catalog, name, "stonehearth:thoughts:social:tough_crowd", lang::tr("sim.world_gameplay.one_s_got_joke"), -5),
            Outcome::Agreement => social_thought(c, catalog, name, "stonehearth:thoughts:social:great_talk", lang::tr("sim.world_gameplay.i_ve_had_great_time"), 3),
            Outcome::Disagreement => social_thought(c, catalog, name, "stonehearth:thoughts:social:unpleasant_talk", lang::tr("sim.world_gameplay.s_against_peer_opinion"), -3),
            Outcome::Indifferent => {}
        }
    }

    //居民之间还会传递心情和职业经验，双方分别检查对方是否有资格授课。
    fn apply_conversation_result(&mut self, i: usize, j: usize, outcome: Outcome) {
        let other = &self.citizens[j];
        let name = other.name.clone();
        let same_species = other.race == self.citizens[i].race;
        let charisma = other.has_trait_uri("stonehearth:traits:charismatic").then(|| other.mood_band(&self.resources));
        let taught = self.citizens[i].conversation.as_ref().is_some_and(|chat| chat.teacher == Some(other.id))
            && teaches(self, other, &self.citizens[i]);
        let joke = other.trait_effects.jokester;
        let beard = other.has_trait_uri("stonehearth:traits:magnificent_beard");
        self.finish_talk(i, &name, same_species, joke, beard, outcome);
        let impression = self.resources.titles.conversation.as_ref().filter(|_| outcome == Outcome::Agreement)
            .and_then(|rule| rule.impression(self.renown(&self.citizens[i]), self.renown(&self.citizens[j])));
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        let c = &mut self.citizens[i];
        if let Some(key) = impression {
            social_thought(c, catalog, &name, key, lang::tr("sim.world_gameplay.we_had_great_time"), 0);
        }
        match charisma {
            Some(MoodBand::Cheerful | MoodBand::Ecstatic) if outcome != Outcome::Disagreement =>
                social_thought(c, catalog, &name, "stonehearth:thoughts:traits:charismatic:inspired", lang::tr("sim.world_gameplay.i_m_encouraged_my_peers"), 3),
            Some(MoodBand::Depressed | MoodBand::Gloomy) if outcome != Outcome::Agreement =>
                social_thought(c, catalog, &name, "stonehearth:thoughts:traits:charismatic:discouraged", lang::tr("sim.world_gameplay.i_m_infected_low_moods"), -3),
            _ => {}
        }
        if taught {
            let reward = c.xp_to_next_level(&self.resources) as f32 * self.resources.experience_rules().teaching_fraction;
            self.award_experience(i, reward, true);
        }
    }

    //只由发起者推进一次。双方任意一人离开、遇险或切换任务时解除配对。
    pub(super) fn step_conversations(&mut self, dt: f32) {
        let _timing = sh_assets::profile::subsystem("sim.world_gameplay.socialization_hearthlings", concat!(module_path!(), "::step_conversations"));
        //一次建立交谈双方的对应关系，避免每对居民都从头寻找对方。
        let ids = &mut self.spatial.conversation_ids;
        ids.clear();
        for (i, c) in self.citizens.iter().enumerate() {
            if c.conversation.is_some() { ids.insert(c.id, i); }
        }
        for i in 0..self.citizens.len() {
            let Some(a) = self.citizens[i].conversation else { continue };
            let Some(j) = self.spatial.conversation_ids.get(a.partner_id).filter(|&j|
                self.citizens[j].conversation.is_some_and(|b| b.partner_id == self.citizens[i].id)) else {
                end(&mut self.citizens[i]);
                continue;
            };
            if !a.initiator { continue; }
            let talking = |c: &Citizen| available(self, c) || resting(c) && free(self, c);
            if !talking(&self.citizens[i]) || !talking(&self.citizens[j])
                || !self.advance_dialogue(i, j, dt)
            {
                end(&mut self.citizens[i]);
                end(&mut self.citizens[j]);
            }
        }
        for i in 0..self.citizens.len() {
            if self.social_interval(i, dt) && self.resources.vanilla.is_some() {
                self.start_conversation(i);
            }
        }
    }
}
