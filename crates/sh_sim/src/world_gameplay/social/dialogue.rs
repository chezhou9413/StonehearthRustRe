use sh_assets::i18n as lang;
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::embark::CitizenGender;
use crate::entity::{AnimState, Citizen, CitizenRace};
use crate::survival::{BubbleKind, ConversationCue as Cue, ConversationOutcome as Outcome, ConversationStage as Stage};
use crate::world::GameWorld;

use super::visible;

//按态度等概率抽取表达方式，随后才从组内挑选具体动作。
const POSITIVE: &[&str] = &["reaction/positive/happy", "reaction/positive/cheering",
    "reaction/positive/dancing", "reaction/positive/affirmative"];
const NEUTRAL: &[&str] = &["reaction/neutral/interest", "reaction/neutral/boredom"];
const NEGATIVE: &[&str] = &["reaction/negative/angry", "reaction/negative/impatient",
    "reaction/negative/negative", "reaction/negative/sad"];

//动作播完后转入倾听，两人播到各自末帧的时间可能不同。
fn advance_action(c: &mut Citizen, dt: f32) {
    let chat = c.conversation.as_mut().unwrap();
    chat.timer -= dt;
    if chat.remaining <= 0.0 { return; }
    chat.remaining = (chat.remaining - dt).max(0.0);
    if chat.remaining == 0.0 {
        c.set_anim(AnimState::TalkListen, true);
    }
}

impl GameWorld {
    //只有真正轮到本人回应时，才揭示偏好并把话题记入当天的经历。
    fn reaction(&mut self, i: usize, j: usize) -> &'static str {
        let subject = self.citizens[i].conversation.unwrap().subject;
        let heard = self.citizens[j].conversation.unwrap().sentiment.or_else(|| self.known_opinion(j, subject));
        let attitude = self.subject_opinion(i, subject, heard);
        let groups = match attitude { 1 => POSITIVE, -1 => NEGATIVE, _ => NEUTRAL };
        let roll = (self.next_rand_u32() >> 8) as usize % groups.len();
        let c = &mut self.citizens[i];
        c.conversation.as_mut().unwrap().sentiment = Some(attitude);
        let memory = c.preferences.remember(subject, attitude, self.sim_time);
        groups[*memory.emote.get_or_insert(roll as u8) as usize]
    }

    //问句、感叹和普通接话先等概率选语气，再挑这一类的动作。
    pub(crate) fn bridge_action(&mut self) -> (&'static str, Cue) {
        match (self.next_rand_u32() >> 8) % 3 {
            0 => ("bridge/question", Cue::Question),
            1 => ("bridge/exclamation", Cue::Exclamation),
            _ => ("bridge/generic", Cue::Generic),
        }
    }

    //居民与宠物交谈共用同一组动作。返回完整时长与对方可接话的时刻。
    pub(crate) fn perform_speech(&mut self, i: usize, group: &str, bubble: Option<BubbleKind>) -> (f32, f32) {
        let roll = self.next_rand_u32() >> 8;
        let catalog = &self.resources.vanilla.as_ref().unwrap().conversation;
        let c = &mut self.citizens[i];
        let rig = match c.race {
            CitizenRace::Rabbit => &catalog.rabbit,
            CitizenRace::Goblin => &catalog.goblin,
            CitizenRace::Human | CitizenRace::Orc | CitizenRace::Custom(_) => &catalog.human,
            CitizenRace::Construct => unreachable!("{}", lang::tr("sim.world_gameplay.s_resident_conversational_movement_frame")),
        };
        let Some(clip) = rig.pick(group, roll) else { return (0.0, 0.0) };
        let duration = clip.duration[usize::from(c.gender == CitizenGender::Female)];
        let action = AnimState::CONVERSATION_ANIMS.iter().find(|(_, file, _)| *file == clip.file)
            .unwrap_or_else(|| panic!("{}", lang::trf("sim.world_gameplay.chat_actions_missing_animated_map", &[format_args!("{}", clip.file)]))).0;
        c.set_anim(action, true);
        if let Some(kind) = bubble { c.bubble = Some((kind, duration)); }
        (duration, clip.response.unwrap_or(duration).min(duration))
    }

    //动作和气泡使用同一次抽取，哥布林即使用相同动作也能显示不同语气。
    fn speak(&mut self, i: usize, j: usize, stage: Stage) -> f32 {
        let chat = self.citizens[i].conversation.unwrap();
        let (group, cue) = match stage {
            Stage::Greeting if chat.initiator => ("greeting/initiator", None),
            Stage::Greeting => ("greeting/responder", None),
            Stage::Subject => ("subject", Some(Cue::Subject(chat.subject, 0))),
            Stage::Bridge(_) => {
                let (group, cue) = self.bridge_action();
                (group, Some(cue))
            }
            Stage::Reaction => {
                let group = self.reaction(i, j);
                let attitude = self.citizens[i].conversation.unwrap().sentiment.unwrap();
                (group, Some(Cue::Reaction(chat.subject, attitude)))
            }
            Stage::Conclusion => (match chat.outcome {
                Outcome::Agreement if self.citizens[j].trait_effects.jokester => "jokester",
                Outcome::Agreement if chat.sentiment == Some(1) => "conclusion/agreement/positive",
                Outcome::Agreement => "conclusion/agreement/negative",
                Outcome::Disagreement => "conclusion/disagreement",
                Outcome::Indifferent => "conclusion/indifferent",
            }, None),
            Stage::Move => unreachable!("{}", lang::tr("sim.world_gameplay.s_speech_moves_when_re")),
        };
        let diff = self.citizens[j].pos - self.citizens[i].pos;
        self.citizens[i].yaw = diff.x.atan2(diff.z);
        let (duration, response) = self.perform_speech(i, group, cue.map(BubbleKind::Conversation));
        self.citizens[i].conversation.as_mut().unwrap().remaining = duration;
        let last_reaction = stage == Stage::Reaction && self.citizens[j].conversation.unwrap().sentiment.is_some();
        if last_reaction || stage == Stage::Conclusion { duration } else { response }
    }

    //共享接话时刻，保留听者上一句尚未播完的动作。
    pub(super) fn say(&mut self, speaker: usize, listener: usize, stage: Stage) {
        let timer = self.speak(speaker, listener, stage);
        for idx in [speaker, listener] {
            let chat = self.citizens[idx].conversation.as_mut().unwrap();
            chat.speaking = idx == speaker;
            chat.stage = stage;
            chat.timer = timer;
        }
    }

    //接近期间暂停发言，最多等待一个游戏小时。
    fn approach(&mut self, i: usize, j: usize) -> bool {
        let Some(paths) = self.conversation_paths(self.citizens[i].pos, self.citizens[j].pos, None) else { return false };
        for (idx, path) in [i, j].into_iter().zip(paths) {
            let c = &mut self.citizens[idx];
            c.path = path;
            let chat = c.conversation.as_mut().unwrap();
            chat.stage = Stage::Move;
            chat.speaking = false;
            chat.timer = SIM_SECONDS_PER_HOUR;
            chat.remaining = 0.0;
            c.set_anim(AnimState::TalkListen, true);
        }
        true
    }

    //在进入收尾阶段时一次性结算，结果气泡从此刻起保留五个游戏分钟。
    fn conclude(&mut self, i: usize, j: usize, a: i8, b: i8) {
        let (outcome, kind) = if a == 0 || b == 0 { (Outcome::Indifferent, BubbleKind::ChatNeutral) }
            else if a == b { (Outcome::Agreement, BubbleKind::ChatPositive) }
            else { (Outcome::Disagreement, BubbleKind::ChatNegative) };
        let [min, max] = self.resources.social_rules().conclusion_ms;
        let roll = (u64::from(self.next_rand_u32()) * (u64::from(max - min) + 1)) >> 32;
        let offset = (min + roll as u32) as f32 / 1000.0;
        for (idx, other) in [(i, j), (j, i)] {
            let c = &mut self.citizens[idx];
            let chat = c.conversation.as_mut().unwrap();
            chat.stage = Stage::Conclusion;
            chat.speaking = idx == i;
            chat.timer = offset;
            chat.outcome = outcome;
            c.bubble = Some((kind, SIM_SECONDS_PER_HOUR / 12.0));
            self.apply_conversation_result(idx, other, outcome);
        }
        self.speak(i, j, Stage::Conclusion);
    }

    //由发起者推进双方的会话，返回是否仍需继续。
    pub(super) fn advance_dialogue(&mut self, i: usize, j: usize, dt: f32) -> bool {
        advance_action(&mut self.citizens[i], dt);
        advance_action(&mut self.citizens[j], dt);
        let (a, b) = (self.citizens[i].conversation.unwrap(), self.citizens[j].conversation.unwrap());
        if a.stage == Stage::Conclusion {
            if !b.speaking && a.timer <= 0.0 {
                self.citizens[j].conversation.as_mut().unwrap().speaking = true;
                self.speak(j, i, Stage::Conclusion);
                return true;
            }
            return !b.speaking || a.remaining > 0.0 || b.remaining > 0.0;
        }
        if a.stage == Stage::Move {
            if a.timer <= 0.0 { return false; }
            for (idx, partner) in [(i, j), (j, i)] {
                if self.citizens[idx].path.is_empty() {
                    let diff = self.citizens[partner].pos - self.citizens[idx].pos;
                    self.citizens[idx].yaw = diff.x.atan2(diff.z);
                    self.citizens[idx].set_anim(AnimState::TalkListen, false);
                }
            }
            if !self.citizens[i].path.is_empty() || !self.citizens[j].path.is_empty() { return true; }
            let rules = self.resources.social_rules();
            if self.citizens[i].pos.distance(self.citizens[j].pos) > rules.standing_distance(rules.human_radius) { return false; }
        } else if a.timer > 0.0 {
            return true;
        }
        if !visible(self, &self.citizens[i], &self.citizens[j]) { return false; }
        let (next, other) = if a.speaking { (j, i) } else { (i, j) };
        match a.stage {
            Stage::Greeting if a.speaking => self.say(j, i, Stage::Greeting),
            Stage::Greeting if matches!(self.citizens[i].task, crate::CitizenTask::AdmireFire { .. }) =>
                self.say(i, j, Stage::Subject),
            Stage::Greeting => return self.approach(i, j),
            Stage::Move => self.say(i, j, Stage::Subject),
            Stage::Subject => {
                let n = if a.teacher.is_some() || b.teacher.is_some() {
                    let [min, max] = self.resources.experience_rules().teaching_steps;
                    min + ((self.next_rand_u32() >> 8) % (u32::from(max - min) + 1)) as u8
                } else { 2 };
                self.say(j, i, Stage::Bridge(n));
            }
            Stage::Bridge(n) if n > 1 => self.say(next, other, Stage::Bridge(n - 1)),
            Stage::Bridge(_) => self.say(next, other, Stage::Reaction),
            Stage::Reaction => match (a.sentiment, b.sentiment) {
                (Some(left), Some(right)) => self.conclude(i, j, left, right),
                _ => self.say(next, other, Stage::Reaction),
            },
            Stage::Conclusion => unreachable!(),
        }
        true
    }
}
