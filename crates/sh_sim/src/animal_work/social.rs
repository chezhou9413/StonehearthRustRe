use sh_assets::i18n as lang;
use glam::{IVec3, Vec3};
use sh_assets::vanilla::pasture::AnimalStats;

use super::{CitizenTask, CritterKind, GameWorld, HerdAction, LivestockAnimal, find_path_to_any};
use crate::calendar::SIM_SECONDS_PER_HOUR;
use crate::entity::AnimState;
use crate::pets::ChatStage;
use crate::scheduler::adjacent_preferred_cells;
use crate::survival::BubbleKind;

impl LivestockAnimal {
    //调度器同时核对动物和居民记录的对象，避免把新任务当成旧对话取消。
    pub(crate) fn chatting_with(&self, who: u32) -> bool {
        matches!(self.activity, HerdAction::Chat { friend, stage } if friend == who && stage.holds_friend())
    }

    //选中动物时显示当前交流进度，居民走近期间动物留在牧场原位。
    pub fn chat_status(&self) -> Option<&'static str> {
        let HerdAction::Chat { stage, .. } = self.activity else { return None };
        Some(match stage {
            ChatStage::Greet => lang::tr("sim.animal_work.say_hello_hearthlings"),
            ChatStage::Move => lang::tr("sim.animal_work.wait_hearthlings_get_closer"),
            ChatStage::Surprise => lang::tr("sim.animal_work.i_m_surprised"),
            _ => lang::tr("sim.animal_work.play_hearthlings"),
        })
    }

    //进食和睡眠使用动物骨架的持续动作，互动结束后恢复待机。
    pub fn animation(&self) -> Option<&'static str> {
        match self.activity {
            HerdAction::Eating => Some("eat"),
            HerdAction::Sleeping { .. } => Some("sleep"),
            HerdAction::Chat { stage, .. } => stage.animation(),
            _ => None,
        }
    }

    //被冷落后短暂显示惊叹号，进食和走动时不保留旧对话气泡。
    pub fn speech(&self) -> Option<BubbleKind> {
        matches!(self.activity, HerdAction::Chat { stage: ChatStage::Surprise, .. })
            .then_some(BubbleKind::PetSurprise)
    }

    //显示当前成长阶段拥有的社交满足度，蛋没有这一项需求。
    pub fn social_satisfaction(&self) -> f32 {
        self.social.value
    }
}

impl GameWorld {
    //进食、受惊和玩家指令优先。只有在册且已回栏的动物可以发起交流。
    pub(super) fn pasture_conversation(&mut self, i: usize, pi: usize, stats: &AnimalStats, dt: f32, hours: f32) -> bool {
        let a = &mut self.livestock[i];
        let rules = self.resources.social_rules();
        let due = a.social.advance(rules, self.world_seed, a.id, hours);
        let a = &self.livestock[i];
        let active = matches!(a.activity, HerdAction::Chat { .. });
        if !active && (!due || a.social.value >= rules.animal_talk
            || a.activity != HerdAction::Roam) { return false; }
        let p = &self.pasture_zones[pi];
        let owner = p.owner;
        let pos = Vec3::from_array(a.pos);
        if a.hp == 0 || a.stray || a.slaughter_marked || a.calories <= stats.hungry
            || self.town(owner).town_alert || !p.contains(pos.floor().as_ivec3()) {
            if active { self.stop_pasture_chat(i); }
            return false;
        }
        if let HerdAction::Chat { friend, stage } = a.activity {
            self.livestock[i].idle_timer -= dt;
            self.advance_pasture_chat(i, owner, friend, stage, stats);
            return true;
        }
        let id = a.id;
        let Some(ci) = self.animal_friend(a.pos, owner, None, true) else { return false };
        let friend = self.citizens[ci].id;
        let dir = self.citizens[ci].pos - pos;
        let left = self.greet_animal(ci, id, dir);
        let a = &mut self.livestock[i];
        a.stop_for(HerdAction::Chat { friend, stage: ChatStage::Greet });
        a.yaw = dir.x.atan2(dir.z);
        a.idle_timer = left;
        true
    }

    //结束配对时保留已经抢占居民的新任务。
    fn stop_pasture_chat(&mut self, i: usize) {
        let a = &mut self.livestock[i];
        let HerdAction::Chat { friend, stage } = a.activity else { return };
        let id = a.id;
        a.stop_for(HerdAction::Roam);
        a.idle_timer = 0.0;
        if stage.holds_friend() { self.release_animal_listener(id, friend); }
    }

    //牧场项圈禁止动物主动走向居民，居民在到达可见且足够近的首个落脚点时停步。
    fn walk_to_pasture_animal(&self, start: IVec3, pos: Vec3, stop_sq: f32) -> Option<Vec<IVec3>> {
        let at = pos.floor().as_ivec3();
        let goals = adjacent_preferred_cells(&self.terrain, at);
        let mut path = find_path_to_any(&self.terrain, start, &goals)?;
        let last = path.iter().position(|&cell| {
            let feet = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
            cell != at && feet.distance_squared(pos) <= stop_sq
                && self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, feet + Vec3::Y)
        })?;
        path.truncate(last + 1);
        Some(path)
    }

    //问候后给居民一个游戏小时靠近，只有完整结束才恢复动物的社交值并发放想法。
    fn advance_pasture_chat(&mut self, i: usize, owner: u8, friend: u32, stage: ChatStage, stats: &AnimalStats) {
        use ChatStage::*;
        let a = &self.livestock[i];
        let left = a.idle_timer;
        if stage == Surprise {
            if left <= 0.0 { self.stop_pasture_chat(i); }
            return;
        }
        let Some(ci) = self.citizen_index_if(friend, |c| matches!(c.task, CitizenTask::PetChat { pet_id } if pet_id == a.id)) else {
            self.stop_pasture_chat(i);
            return;
        };
        let c = &self.citizens[ci];
        if c.owner != owner || c.is_incapacitated() || self.campaigns.titan.snared(friend)
            || c.buffs.has(crate::buffs::BuffKind::Lightning) || (stage == Move && left <= 0.0) {
            self.stop_pasture_chat(i);
            return;
        }
        if stage == Move && !c.path.is_empty() { return; }
        if stage == Greet && left > 0.0 { return; }
        let pos = Vec3::from_array(a.pos);
        let dir = c.pos - pos;
        let stop_sq = self.resources.social_rules().standing_distance(stats.radius).powi(2);
        let close = c.cell_pos() != pos.floor().as_ivec3() && dir.length_squared() <= stop_sq
            && self.terrain.has_line_of_sight(pos + Vec3::Y * 0.5, c.pos + Vec3::Y);
        let (next, duration) = match stage {
            Greet => {
                if !close {
                    let Some(path) = self.walk_to_pasture_animal(c.cell_pos(), pos, stop_sq) else {
                        self.stop_pasture_chat(i);
                        return;
                    };
                    self.citizens[ci].path = path.into();
                }
                self.citizens[ci].set_anim(AnimState::TalkListen, true);
                (Move, SIM_SECONDS_PER_HOUR)
            }
            _ if !close => {
                self.stop_pasture_chat(i);
                return;
            }
            _ if stage != Move && left > 0.0 => return,
            Affection | Rebuff => {
                let kind = CritterKind::Grazing(a.kind);
                let social = self.social_refill(a.social.value, stats.social.maximum);
                self.livestock[i].social.value = social;
                self.finish_animal_visit(ci, kind, false);
                if stage == Affection {
                    self.livestock[i].stop_for(HerdAction::Roam);
                    self.livestock[i].idle_timer = 0.0;
                    return;
                }
                (Surprise, SIM_SECONDS_PER_HOUR / 30.0)
            }
            _ => {
                if stage == Move {
                    self.livestock[i].yaw = dir.x.atan2(dir.z);
                    self.citizens[ci].yaw = (-dir.x).atan2(-dir.z);
                }
                self.animal_reply(ci, stage, false, stats.play_response)
            }
        };
        let a = &mut self.livestock[i];
        if next == Play { a.anim_time = 0.0; }
        a.activity = HerdAction::Chat { friend, stage: next };
        a.idle_timer = duration;
    }
}
