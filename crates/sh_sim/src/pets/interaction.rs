use sh_assets::i18n as lang;
use super::{CitizenTask, GameWorld, PetAction, PetState, Vec3, citizen_stand_cell, pet_cell};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::{AnimState, CitizenRace};
use crate::scheduler::interrupt_citizen_task;
use crate::survival::{BubbleKind, ConversationCue, add_vanilla_thought};
use crate::world_gameplay::social::{interruptible, social_thought};

//动物的问候为空动作，居民答复后才开始靠近。冷漠的居民有独立的结尾。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum ChatStage {
    Company,
    Greet,
    Move,
    Subject,
    Bridge,
    Play,
    Watch,
    Affection,
    Rebuff,
    Surprise,
}

impl ChatStage {
    //只有正式交谈占用居民，本轮结束后的惊讶气泡单独计时。
    pub(crate) fn holds_friend(self) -> bool {
        !matches!(self, Self::Company | Self::Surprise)
    }

    //动物在居民观察和示好期间继续播放已经开始的动作。
    pub(crate) fn animation(self) -> Option<&'static str> {
        match self {
            Self::Play | Self::Watch | Self::Affection => Some("emote_cute"),
            Self::Company => Some("sit_on_ground"),
            _ => None,
        }
    }
}

impl PetState {
    //陪伴和道别后的惊讶气泡不占用居民的任务。
    pub(crate) fn chatting_with(self, who: u32) -> bool {
        matches!(self.action, PetAction::Chat { friend, stage, .. }
            if friend == who && stage.holds_friend())
    }

    //冷漠的居民说完话后，动物头顶才出现惊叹号。
    pub fn speech(self) -> Option<BubbleKind> {
        matches!(self.action, PetAction::Chat { stage: ChatStage::Surprise, .. }).then_some(BubbleKind::PetSurprise)
    }
}

impl GameWorld {
    //释放仍绑定到本次宠物互动的居民任务，防止离场、放生或避险后残留对话状态。
    pub(super) fn cancel_pet_chat(&mut self, pet_id: u32, action: PetAction) {
        let PetAction::Chat { friend, stage, .. } = action else { return };
        if stage.holds_friend() { self.release_animal_listener(pet_id, friend); }
    }

    //动物离开期间居民可能已经转去做别的事，仅解除原有配对。
    pub(crate) fn release_animal_listener(&mut self, pet_id: u32, friend: u32) {
        if let Some(i) = self.citizens.iter().position(|c| c.id == friend
            && matches!(c.task, CitizenTask::PetChat { pet_id: id } if id == pet_id))
        {
            interrupt_citizen_task(self, i, false);
        }
    }

    //正式互动只面向宠物所属城镇，外派期间仍按主人的原城镇判断。
    fn pet_chat_owner(&self, wi: usize) -> Option<u8> {
        let w = &self.wild_critters[wi];
        if w.pet_of.is_some() {
            self.pet_owner(w).map(|c| c.owner)
        } else if let Some(binding) = w.summon {
            Some(binding.owner)
        } else if w.kind == crate::CritterKind::Koda {
            Some(0)
        } else {
            None
        }
    }

    //宠物主动发起交谈，居民可挥手或默默回应。
    pub(super) fn begin_pet_chat(&mut self, wi: usize, friend: u32, pet: &mut PetState) {
        pet.action = PetAction::Follow;
        let Some(owner) = self.pet_chat_owner(wi) else {
            self.wild_critters[wi].path.clear();
            return;
        };
        let Some(i) = self.citizens.iter().position(|c| c.id == friend && c.owner == owner) else {
            self.wild_critters[wi].path.clear();
            return;
        };
        if !interruptible(self, &self.citizens[i]) || self.resources.vanilla.is_none() {
            self.wild_critters[wi].path.clear();
            return;
        }
        let raw_pos = self.wild_critters[wi].pos;
        let pos = Vec3::from_array(raw_pos);
        let dir = self.citizens[i].pos - pos;
        if dir.length_squared() > self.resources.social_rules().friend_distance.powi(2)
            || !self.topology.are_connected(pet_cell(raw_pos), citizen_stand_cell(&self.citizens[i]))
            || !self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, self.citizens[i].pos + Vec3::Y)
        {
            self.wild_critters[wi].path.clear();
            return;
        }
        let w = &mut self.wild_critters[wi];
        w.path.clear();
        w.yaw = dir.x.atan2(dir.z);
        let id = w.id;
        let left = self.greet_animal(i, id, dir);
        pet.action = PetAction::Chat { friend, stage: ChatStage::Greet, left };
    }

    //居民停下可中断的工作，转身回应同城动物的问候。
    pub(crate) fn greet_animal(&mut self, i: usize, pet_id: u32, dir: Vec3) -> f32 {
        interrupt_citizen_task(self, i, false);
        let c = &mut self.citizens[i];
        c.yaw = (-dir.x).atan2(-dir.z);
        c.task = CitizenTask::PetChat { pet_id };
        c.set_anim(AnimState::TalkListen, true);
        self.perform_speech(i, "greeting/responder", None).1
    }

    //只释放还属于这次互动的任务，保留居民被征召或就餐后获得的新路径。
    pub(super) fn advance_pet_chat(&mut self, wi: usize, pet: &mut PetState, friend: u32, stage: ChatStage, left: f32) {
        use ChatStage::*;
        pet.action = PetAction::Follow;
        if matches!(stage, Company | Surprise) {
            if left > 0.0 { pet.action = PetAction::Chat { friend, stage, left }; }
            return;
        }
        let expected_owner = self.pet_chat_owner(wi);
        let w = &self.wild_critters[wi];
        let Some(i) = self.citizens.iter().position(|c| c.id == friend
            && matches!(c.task, CitizenTask::PetChat { pet_id } if pet_id == w.id)) else {
            self.wild_critters[wi].path.clear();
            return;
        };
        let c = &self.citizens[i];
        let pos = Vec3::from_array(w.pos);
        let radius = if w.summon.is_some() { 0.5 } else { super::pet_profile(w.kind, &self.resources).radius };
        let stop = self.resources.social_rules().standing_distance(radius);
        let waiting = stage == Move && (!w.path.is_empty() || !c.path.is_empty());
        let arrived = !waiting && stage != Greet;
        if expected_owner != Some(c.owner)
            || c.is_incapacitated() || self.campaigns.titan.snared(friend)
            || c.buffs.has(crate::buffs::BuffKind::Lightning) || self.town(c.owner).town_alert
            || (stage == Move && left <= 0.0)
            || (arrived && (c.pos.distance_squared(pos) > stop * stop
                || !self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, c.pos + Vec3::Y)))
        {
            self.wild_critters[wi].path.clear();
            interrupt_citizen_task(self, i, false);
            return;
        }
        if waiting || (stage != Move && left > 0.0) {
            if waiting && c.path.is_empty() { self.citizens[i].set_anim(AnimState::TalkListen, false); }
            pet.action = PetAction::Chat { friend, stage, left };
            return;
        }
        let own = w.pet_of == Some(friend);
        match stage {
            Greet => {
                let Some([animal, person]) = self.conversation_paths(pos, c.pos, Some(radius)) else {
                    interrupt_citizen_task(self, i, false);
                    return;
                };
                self.wild_critters[wi].path = animal;
                self.citizens[i].path = person;
                self.citizens[i].set_anim(AnimState::TalkListen, true);
                pet.action = PetAction::Chat { friend, stage: Move, left: SIM_SECONDS_PER_HOUR };
                return;
            }
            Move => {
                let dir = c.pos - pos;
                self.wild_critters[wi].yaw = dir.x.atan2(dir.z);
                self.citizens[i].yaw = (-dir.x).atan2(-dir.z);
            }
            Affection | Rebuff => {
                self.finish_pet_chat(wi, i, pet, stage == Rebuff);
                return;
            }
            _ => {}
        }
        let (next, left) = self.animal_reply(i, stage, own, 20.0 / 30.0);
        if next == Play { self.wild_critters[wi].anim_time = 0.0; }
        pet.action = PetAction::Chat { friend, stage: next, left };
    }

    //动物在对话结束时恢复社交满足感，居民获得对应想法。
    fn finish_pet_chat(&mut self, wi: usize, i: usize, pet: &mut PetState, rebuff: bool) {
        let friend = self.citizens[i].id;
        let own = self.wild_critters[wi].pet_of == Some(friend);
        let kind = self.wild_critters[wi].kind;
        if self.wild_critters[wi].summon.is_some() {
            interrupt_citizen_task(self, i, false);
            let name = self.wild_critters[wi].species_name(&self.resources);
            let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
            social_thought(&mut self.citizens[i], catalog, name, "stonehearth:thoughts:traits:enjoys_company", lang::tr("sim.pets.talk_people"), 5);
        } else {
            self.finish_animal_visit(i, kind, own);
        }
        pet.social.value = self.social_refill(pet.social.value, self.resources.social_rules().animal.maximum);
        pet.next_visit = 1.0;
        if kind == crate::CritterKind::Koda {
            pet.social.value = 0.0;
            pet.next_visit = 0.0;
        }
        if rebuff {
            pet.action = PetAction::Chat { friend, stage: ChatStage::Surprise, left: SIM_SECONDS_PER_HOUR / 30.0 };
        }
    }

    //完成互动后才发放想法，宠物主人、普通动物和科达各有自己的结果。
    pub(crate) fn finish_animal_visit(&mut self, i: usize, kind: crate::CritterKind, own: bool) {
        interrupt_citizen_task(self, i, false);
        let c = &mut self.citizens[i];
        let catalog = self.resources.vanilla.as_ref().map(|v| &v.traits_thoughts);
        let animal = crate::survival::TalkSubject::Animal(kind);
        let name = animal.label(&self.resources);
        if kind == crate::CritterKind::Koda {
            let visits = &mut self.towns[c.owner as usize].story.visits;
            visits.koda_chats = visits.koda_chats.saturating_sub(1);
            add_vanilla_thought(c, catalog, "stonehearth:thoughts:kitties:koda", lang::tr("sim.pets.i_talked_koda_long_time"), 25, 48.0);
        } else if own {
            social_thought(c, catalog, name, "stonehearth:thoughts:social:animal:nuzzled", lang::tr("sim.pets.pet_rubbed_me_his_own"), 6);
        } else {
            social_thought(c, catalog, name, "stonehearth:thoughts:social:animal:booped", lang::tr("sim.pets.touches_nose_little_animals"), 3);
        }
    }

    //话题、观察和示好完整播放，过渡对白和卖萌动作在接话帧允许对方回应。
    pub(crate) fn animal_reply(&mut self, i: usize, previous: ChatStage, own: bool, response: f32) -> (ChatStage, f32) {
        use ChatStage::*;
        let stage = match previous {
            Move if !own && self.citizens[i].has_trait_uri("stonehearth:traits:callous") => Rebuff,
            Move => Subject,
            Subject => if self.next_rand_f32() < 0.5 { Bridge } else { Play },
            Bridge => Play,
            Play if self.citizens[i].race == CitizenRace::Goblin => Affection,
            Play => Watch,
            Watch => Affection,
            _ => unreachable!("{}", lang::tr("sim.pets.we_just_need_pick_up")),
        };
        let left = match stage {
            Subject => {
                let topic = self.choose_subject(i);
                let opinion = self.subject_opinion(i, topic, None);
                self.citizens[i].preferences.remember(topic, opinion, self.sim_time);
                let bubble = BubbleKind::Conversation(ConversationCue::Subject(topic, opinion));
                self.perform_speech(i, "subject", Some(bubble)).0
            }
            Bridge => {
                let (group, cue) = self.bridge_action();
                self.perform_speech(i, group, Some(BubbleKind::Conversation(cue))).1
            }
            Play => {
                if self.citizens[i].bubble.is_none() {
                    self.citizens[i].set_anim(AnimState::TalkListen, true);
                }
                response
            }
            Watch => {
                self.citizens[i].bubble = None;
                self.perform_speech(i, "watch_animal", None).0
            }
            Affection => self.perform_speech(i, "generic/positive", Some(BubbleKind::PetHeart)).0,
            Rebuff => {
                let c = &self.citizens[i];
                let kind = if c.has_trait_uri("stonehearth:traits:herbivore") { BubbleKind::PetPelt }
                    else { BubbleKind::PetChicken };
                let group = if c.race == CitizenRace::Goblin { "generic/positive" } else { "callous" };
                self.perform_speech(i, group, Some(kind)).0
            }
            Company | Greet | Move | Surprise => unreachable!(),
        };
        (stage, left)
    }
}
