use sh_assets::i18n::ExpectText as _;
use glam::Vec3;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::jobs::{DefenseAction, DefenseMotion, MeleeClips};

use crate::{AnimState, Citizen, CitizenTask, CombatEffect, GameWorld, GearSlot, MonsterKind, SimEvent};

//每次近战或远程来袭分别记录一次防御，范围波及不建立预约。
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub(crate) enum Response {
    #[default]
    None,
    Incoming,
    Pending(DefenseAction),
    //成功后立即占用防御动作，直到预计命中前仍可被打断。
    Committed(DefenseAction),
    //已过预计命中时刻，飞行物追踪移动目标时保留本次结果。
    Deflected(DefenseMotion),
}

//出手时确定预计接触时间。目标移动会改变实际飞行时间，但不会重选动作。
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct FlightDefense {
    pub remaining: f32,
    pub response: Response,
}

//双方使用相同的资格、冷却和生效帧判定。
#[derive(Clone, Copy)]
pub(crate) enum Defender { Resident(usize), Enemy(usize) }

//房主或服务端保存怪物的仇恨和技能冷却，客机只接收当前姿态。
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub(crate) struct EnemyMemory {
    pub aggro: crate::nav::FastIdMap<f32>,
    //反向记录见过此敌人的居民及其受袭增量，敌人离场时一起释放。
    pub seen_by: crate::nav::FastIdMap<f32>,
    pub blocked_patient: Option<(u32, glam::IVec3, u64)>,
    pub cooldowns: Vec<(u64, f32)>,
}

//各类模型使用的剪辑长度。
impl MonsterKind {
    //部分兽人和亡灵共用人类骨架，动物继续使用物种专属动作。
    pub(crate) fn melee_clip_end(self, clip: MeleeClips) -> Option<f32> {
        self.rig_duration(clip.male, clip.goblin, clip.ogre)
    }

    //攻击、防御和陷阱硬直按同一套人形骨架分组。
    pub(crate) fn rig_duration(self, human: f32, goblin: f32, ogre: f32) -> Option<f32> {
        match self {
            Self::GoblinRaider | Self::GoblinThief | Self::GoblinChieftain | Self::GoblinWolfTrainer
            | Self::GoblinNinjaThief | Self::GoblinBannerman | Self::GoblinWorker | Self::GoblinGuard
            | Self::GoblinMarauder | Self::OgoSkullbonker | Self::Necromancer => Some(goblin),
            Self::OrcBrute | Self::OrcFootman | Self::OrcWorker | Self::OrcKnight | Self::OrcCleric
            | Self::OrcThief | Self::OrcWarchief | Self::Skeleton | Self::SkeletonGiant | Self::Zombie
            | Self::Wight | Self::KoboldArcher | Self::KoboldThief | Self::CorruptHearthling => Some(human),
            Self::OgreDestroyer | Self::OgreTank | Self::Mountain => Some(ogre),
            _ => None,
        }
    }
}

//只有能在对方生效帧前完成的动作参与同优先级抽选。
fn choose<'a>(actions: impl Iterator<Item = &'a DefenseAction> + Clone, timers: &[(u64, f32)],
              time: f32, roll: u32) -> Response {
    let ready = actions.filter(|a| {
        let delay = timers.iter().find(|(id, _)| *id == a.id).map_or(0.0, |(_, t)| *t);
        delay + a.contact <= time + 0.0001
    });
    let Some(priority) = ready.clone().map(|a| a.priority).max() else { return Response::None };
    let mut top = ready.filter(|a| a.priority == priority);
    let index = (u64::from(roll) * top.clone().count() as u64) >> 32;
    Response::Pending(*top.nth(index as usize).expect_text("sim.combat.s_least_one_defensive_move"))
}

//将动作映射到已有的骨架状态。
fn pose(motion: DefenseMotion) -> AnimState {
    match motion {
        DefenseMotion::Dodge => AnimState::Dodge,
        DefenseMotion::Parry => AnimState::Parry,
        DefenseMotion::Block => AnimState::ShieldBlock,
    }
}

impl GameWorld {
    //两只手分别查表，装备没有防御动作时也会替换该槽的初始能力。
    fn defenses<'a>(&'a self, c: &Citizen) -> impl Iterator<Item = &'a DefenseAction> + Clone {
        let defaults = &self.job_work(c).melee.defenses;
        let actions = |slot| -> &'a [DefenseAction] {
            if let Some(item) = c.gear.slot(slot) {
                self.resources.get(item.resource).meta.equipment.as_ref().map_or(&[], |eq| &eq.defenses)
            } else {
                self.issued_gear(c, slot).map_or(&[], |piece| &piece.defenses)
            }
        };
        let main = actions(GearSlot::MainHand);
        let off = if c.gear.offhand_locked() { &[][..] } else { actions(GearSlot::LeftArm) };
        defaults.iter().chain(main).chain(off)
    }

    //预约与实际开始防御之间，居民可能已离开或进入不能中断的动作。
    fn can_defend(&self, c: &Citizen) -> bool {
        c.golem.is_none() && !self.on_expedition(c) && !self.campaigns.titan.snared(c.id)
            && !c.buffs.has(crate::buffs::BuffKind::Lightning)
            && !matches!(c.task, CitizenTask::Sleep { .. } | CitizenTask::Promoting { .. } | CitizenTask::Panic { .. }
                | CitizenTask::AwaitExit { .. } | CitizenTask::ClericCare { casting: true, .. })
    }

    //每次来袭只选一次动作，中途换装仍需核对资格。
    fn plan_defense(&mut self, actor: Defender, time: f32) -> Response {
        let roll = self.next_rand_u32();
        match actor {
            Defender::Resident(i) => {
                let c = &self.citizens[i];
                if !self.can_defend(c) { return Response::None; }
                choose(self.defenses(c), &c.melee.cooldowns, time, roll)
            }
            Defender::Enemy(j) => {
                let m = &self.hostiles[j];
                let Some(def) = self.resources.vanilla.as_deref().and_then(|data| m.tuning(data))
                    else { return Response::None };
                let timers = self.enemy_memory.get(&m.id).map_or(&[][..], |mem| mem.cooldowns.as_slice());
                choose(def.moves.defenses(m.id), timers, time, roll)
            }
        }
    }

    //允许提前两百毫秒准备。成功后立即转身，剪辑和声画轨道等到预定的起手时刻。
    pub(crate) fn advance_response(
        &mut self, actor: Defender, from: Vec3, remaining: f32, dt: f32, clock_offset: f32, response: &mut Response,
    ) {
        if matches!(response, Response::None | Response::Deflected(_)) { return; }
        if let Defender::Enemy(j) = actor && (self.hostiles[j].panic.is_some() || self.hostiles[j].hit_stunned()) {
            *response = Response::None;
            return;
        }
        let guarding = self.defense_pose(actor);
        if let Response::Committed(action) = *response {
            if guarding != Some(pose(action.motion)) {
                *response = Response::None;
            } else if remaining <= 0.0001 {
                *response = Response::Deflected(action.motion);
            }
            return;
        }
        if matches!(response, Response::Incoming) {
            *response = if guarding.is_some() { Response::None } else { self.plan_defense(actor, remaining + dt) };
        }
        let Response::Pending(action) = *response else { return };
        let delay = remaining - action.contact;
        if delay > 0.2 { return; }
        if guarding.is_some() {
            if delay <= 0.0 { *response = Response::None; }
            return;
        }
        let bonus = match actor {
            Defender::Resident(i) => {
                let c = &self.citizens[i];
                if !self.can_defend(c) || !self.defenses(c).any(|a| a.id == action.id) {
                    *response = Response::None;
                    return;
                }
                self.job_benefits(c).battle.dodge
            }
            Defender::Enemy(_) => 0.0,
        };
        let timers = match actor {
            Defender::Resident(i) => &mut self.citizens[i].melee.cooldowns,
            Defender::Enemy(j) => &mut self.enemy_memory.entry(self.hostiles[j].id).or_default().cooldowns,
        };
        if timers.iter().any(|(id, _)| *id == action.id) {
            if delay <= 0.0 { *response = Response::None; }
            return;
        }
        if action.cooldown > 0.0 { timers.push((action.id, action.cooldown)); }
        let chance = action.chance + if action.dodge_bonus && action.chance < 1.0 { bonus } else { 0.0 };
        if self.next_rand_f32() >= chance {
            *response = Response::None;
            return;
        }
        let clip = self.resources.vanilla.as_ref().expect_text("sim.combat.defensive_action_loaded_yet").constants.melee.defense[action.motion as usize];
        let anim = pose(action.motion);
        //本步可能先推进弹药，也可能先推进角色。用角色时钟到判定时刻的差值对齐起手。
        let age = -delay - clock_offset;
        match actor {
            Defender::Resident(i) => {
                let c = &mut self.citizens[i];
                let dir = from - c.pos;
                c.yaw = dir.x.atan2(dir.z);
                c.set_anim(anim, true);
                c.anim_time = age;
                c.attack_cd = c.melee_clip_end(clip) - age;
            }
            Defender::Enemy(j) => {
                let m = &mut self.hostiles[j];
                let Some(end) = m.kind.melee_clip_end(clip) else { *response = Response::None; return };
                let dir = from - Vec3::from_array(m.pos);
                m.yaw = dir.x.atan2(dir.z);
                m.healing_target = None;
                m.siege_aim = None;
                m.moving = false;
                m.melee_pose = Some((anim, end));
                m.melee_sound = None;
                m.attack_anim_timer = end - age;
            }
        }
        *response = if remaining <= 0.0001 { Response::Deflected(action.motion) } else { Response::Committed(action) };
    }

    //确认预计接触时刻之前的防御姿态是否仍然有效。
    fn defense_pose(&self, actor: Defender) -> Option<AnimState> {
        match actor {
            Defender::Resident(i) => {
                let c = &self.citizens[i];
                (c.attack_cd > 0.0 && c.anim_state.is_defense()).then_some(c.anim_state)
            }
            Defender::Enemy(j) => {
                let m = &self.hostiles[j];
                m.melee_pose.filter(|(state, _)| m.attack_anim_timer > 0.0 && state.is_defense()).map(|p| p.0)
            }
        }
    }

    //一次成功的防御只发送相应反馈，不再触发普通命中。
    pub(crate) fn defended(&mut self, actor: Defender, response: Response, pos: Vec3) -> bool {
        let motion = match response {
            Response::Deflected(motion) => motion,
            Response::Committed(action) if self.defense_pose(actor) == Some(pose(action.motion)) => action.motion,
            _ => return false,
        };
        let citizen = matches!(actor, Defender::Resident(_));
        self.events.push(SimEvent::Combat(match motion {
            DefenseMotion::Dodge => CombatEffect::Dodge { pos, citizen },
            DefenseMotion::Parry => CombatEffect::Parry { pos, citizen },
            DefenseMotion::Block => CombatEffect::Block { pos, citizen },
        }));
        true
    }
}
