use serde::{Deserialize, Serialize};
use sh_sim::{AnimState, HostileUnit, combat::{EnemyPanic, SiegeTarget}, storage::CarriedItem};

//增删、换序时可靠替换名册，中间帧只带显示和战斗反馈需要的状态。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum HostileUpdate {
    Roster,
    Motion(Vec<(usize, HostilePose, f32)>),
}

//每帧独立描述当前动作，跳过积压的旧帧也不会丢失攻击起手或收势。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HostilePose {
    pos: [f32; 3],
    yaw: f32,
    hp: f32,
    moving: bool,
    attack: f32,
    swing: u8,
    pose: Option<(AnimState, f32)>,
    sound: Option<u64>,
    target: Option<u32>,
    aim: Option<SiegeTarget>,
    healing: Option<u32>,
    panic: Option<EnemyPanic>,
    loot: Option<CarriedItem>,
}

impl HostilePose {
    //装备、基础属性和效果列表随名册校正，不参与高频复制。
    pub(crate) fn capture(h: &HostileUnit) -> Self {
        Self {
            pos: h.pos, yaw: h.yaw, hp: h.hp, moving: h.moving,
            attack: h.attack_anim_timer, swing: h.swing_count, pose: h.melee_pose, sound: h.melee_sound,
            target: h.target_citizen, aim: h.siege_aim, healing: h.healing_target, panic: h.panic, loot: h.carried_loot,
        }
    }
}

impl HostileUpdate {
    //名册变动时把旧实体留给飞行命中结算，普通移动复用原来的实体和列表。
    pub(crate) fn apply(self, units: &mut ironvoxel::ecs::Dense<HostileUnit>, elapsed: f32,
        roster: &mut Option<ironvoxel::ecs::Dense<HostileUnit>>) -> Result<ironvoxel::ecs::Dense<HostileUnit>, &'static str> {
        match self {
            Self::Roster => roster.take().ok_or(sh_assets::i18n::tr("net.protocol.missing_roster")),
            Self::Motion(poses) => {
                let mut poses = poses.into_iter().peekable();
                for (i, h) in units.iter_mut().enumerate() {
                    let Some((_, p, time)) = poses.next_if(|row| row.0 == i) else {
                        h.anim_time += elapsed;
                        continue;
                    };
                    h.pos = p.pos;
                    h.yaw = p.yaw;
                    h.hp = p.hp;
                    h.moving = p.moving;
                    h.anim_time = time;
                    h.attack_anim_timer = p.attack;
                    h.swing_count = p.swing;
                    h.melee_pose = p.pose;
                    h.melee_sound = p.sound;
                    h.target_citizen = p.target;
                    h.siege_aim = p.aim;
                    h.healing_target = p.healing;
                    h.panic = p.panic;
                    h.carried_loot = p.loot;
                }
                Ok(std::mem::take(units))
            }
        }
    }
}
