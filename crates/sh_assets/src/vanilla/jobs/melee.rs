use crate::i18n::{self as lang, ExpectText as _};
use serde::Serialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::manifest::ModRegistry;
use crate::vanilla::constants::parse_duration_hours;
use crate::vfs::ModVfs;
use super::{DefenseAction, DefenseMotion, JobClip, animation_seconds};

const ATTACKS: &str = "stonehearth:combat:melee_attacks";
pub(in crate::vanilla) const UNDEAD_INFECTION: &str = "stonehearth:buffs:undead_infection";

//攻击和防御共用按动作名索引的冷却表。
pub(in crate::vanilla) fn action_id(name: &str) -> u64 {
    name.bytes().fold(0xcbf29ce484222325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100000001b3))
}

//动作名决定冷却，效果名决定播放的剪辑。骑士的几种嘲讽共用正手动作。
#[derive(Clone, Copy, Debug, Serialize, serde::Deserialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "snake_case")]
pub enum MeleeMotion { Forehand, Backhand, Spin, Power, TwoHanded, Stomp, Cast, Slam, Thrust, Bite, Claws, Twist, PowerStrike, Explosion, ChromaticBreath, FireBreath, IceBreath, NatureBreath, EmoteCute, SpeciesBite }

impl MeleeMotion {
    //客户端骨架对应的效果文件名。
    pub fn effect(self) -> &'static str {
        match self {
            Self::Forehand => "combat_1h_forehand",
            Self::Backhand => "combat_1h_backhand",
            Self::Spin => "combat_1h_forehand_spin",
            Self::Power => "combat_power_spike",
            Self::TwoHanded => "combat_2h_attack",
            Self::Stomp => "combat_stomp",
            Self::Cast => "combat_cast",
            Self::Slam => "combat_slam",
            Self::Thrust => "combat_1h_thrust",
            Self::Bite => "combat_bite",
            Self::Claws => "combat_claws",
            Self::Twist => "combat_twist",
            Self::PowerStrike => "combat_power",
            Self::Explosion => "explosion",
            Self::ChromaticBreath => "chromatic_breath",
            Self::FireBreath => "fire_breath",
            Self::IceBreath => "ice_breath",
            Self::NatureBreath => "nature_breath",
            Self::EmoteCute => "emote_cute",
            Self::SpeciesBite => "bite",
        }
    }

    //模组大型生物的动作剪辑可能短于标记帧，按剪辑长度收势而不再按核心人形动作校验。
    pub fn is_species_effect(self) -> bool {
        matches!(self, Self::Explosion | Self::ChromaticBreath | Self::FireBreath | Self::IceBreath
            | Self::NatureBreath | Self::EmoteCute | Self::SpeciesBite)
    }
}

const MOTIONS: [MeleeMotion; 5] = [MeleeMotion::Forehand, MeleeMotion::Backhand, MeleeMotion::Spin,
    MeleeMotion::Power, MeleeMotion::TwoHanded];

//各骨架的剪辑时长不同，接触帧仍以动作定义为准。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct MeleeClips {
    pub male: f32,
    pub female: f32,
    pub goblin: f32,
    pub ogre: f32,
    pub rabbit: f32,
}

//收势、嘲讽效果与换目标阈值都在载入内容包时确定。
#[derive(Debug, Clone, Serialize)]
pub struct MeleeRules {
    pub clips: [MeleeClips; MOTIONS.len()],
    pub thrust: [Option<JobClip>; 3],
    pub defense: [MeleeClips; DefenseMotion::ALL.len()],
    pub human_hit_stun: JobClip,
    pub goblin_hit_stun: JobClip,
    pub hit_stun_fallback: f32,
    pub taunt_hours: f32,
    pub taunt_effect: String,
    pub taunt_icon: String,
    pub taunt_hidden: bool,
    pub infection_hours: [f32; 2],
    pub infection_willpower: f32,
    pub infection_icon: String,
    pub infection_effect: String,
    pub ally_ratio: f32,
    pub npc_threshold: f32,
    pub player_threshold: f32,
    pub focus_max: f32,
}

impl MeleeRules {
    //按效果的动画轨道计算动作总长，不用冷却时间代替播放时长。
    pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, constants: &Value) -> Result<Self> {
        let clip = |name: &str| -> Result<MeleeClips> {
            let path = format!("stonehearth/data/rigs/entities/humans/effects/{name}.json");
            let doc = registry.load_merged_json(vfs, &path)?;
            let file = doc["tracks"]["animation"]["animation"].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.actions_animated_tracks", &[format_args!("{path}")])))?;
            let read = |dir: &str| animation_seconds(vfs, registry,
                &format!("stonehearth/data/rigs/entities/{dir}/{file}"));
            Ok(MeleeClips {
                male: read("humans/animations/male")?, female: read("humans/animations/female")?,
                goblin: read("monster/goblins/goblin/animations")?, rabbit: read("rabbit_biped/animations")?,
                ogre: read("monster/ogre/animations")?,
            })
        };
        let clips: Result<Vec<_>> = MOTIONS.iter().map(|m| clip(m.effect())).collect();
        //短矛按骨架读取动作。部分内容包的兔人动作只放在自己的资源目录里。
        let thrust_path = "stonehearth/data/rigs/entities/humans/effects/combat_1h_thrust.json";
        let source = registry.override_path(thrust_path);
        let mut thrust = [None, None, None];
        if vfs.contains_file(source) {
            let effect = registry.load_merged_json(vfs, thrust_path)?;
            let file = effect["tracks"]["animation"]["animation"].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.actions_animated_tracks", &[format_args!("{source}")])))?;
            let root = source.rsplit_once("/humans/effects/").map(|(base, _)| base);
            let dirs = ["humans/animations/male", "humans/animations/female", "rabbit_biped/animations"];
            for (clip, dir) in thrust.iter_mut().zip(dirs) {
                if vfs.contains_file(registry.override_path(&format!("stonehearth/data/rigs/entities/{dir}/{file}"))) {
                    *clip = Some(JobClip::from_effect(vfs, registry, dir, &effect)?);
                } else if let Some(root) = root && vfs.contains_file(&format!("{root}/{dir}/{file}")) {
                    *clip = Some(JobClip::from_animation_root(vfs, registry, &format!("{root}/{dir}"), &effect)?);
                }
            }
        }
        let defense: Result<Vec<_>> = DefenseMotion::ALL.iter().map(|m| clip(m.effect())).collect();
        let buff = registry.load_merged_json(vfs, "stonehearth:buffs:knight:taunted_effect")?;
        let taunt_hours = buff["duration"].as_str().and_then(parse_duration_hours).filter(|&v| v > 0.0)
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.knights_mocked_lack_effective_duration").into()))?;
        let taunt_effect = buff["effect"].as_str().ok_or_else(||
            AssetError::Definition(lang::tr("assets.vanilla.knights_mocked_lack_head_top").into()))?.to_owned();
        let taunt_icon = registry.resolve_uri(buff["icon"].as_str().ok_or_else(||
            AssetError::Definition(lang::tr("assets.vanilla.knights_mocking_lack_status_icons").into()))?, "")?;
        let infection = registry.load_merged_json(vfs, UNDEAD_INFECTION)?;
        let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.s_invalid_2", &[format_args!("{UNDEAD_INFECTION}"), format_args!("{key}")]));
        let infection_hours = infection["duration"].as_str().and_then(crate::vanilla::constants::wait_hours)
            .ok_or_else(|| invalid("duration"))?;
        let infection_willpower = super::parse_modifier(&infection["modifiers"], UNDEAD_INFECTION, "willpower", "multiply")?
            .ok_or_else(|| invalid("modifiers.willpower.multiply"))?;
        let infection_icon = registry.resolve_uri(infection["icon"].as_str().ok_or_else(|| invalid("icon"))?, "")?;
        let infection_effect = infection["effect"].as_str().ok_or_else(|| invalid("effect"))?.to_owned();
        let number = |key: &str| constants["combat"][key].as_f64().map(|x| x as f32).filter(|x| x.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.combat_constant_invalid", &[format_args!("{key}")])));
        //同族职业共用骨架，未指定受击效果时使用默认时长。
        let hit_stun = |rig: &str, dir: &str| {
            let effect = registry.load_merged_json(vfs, &format!("stonehearth/data/rigs/entities/{rig}/effects/hit_stun.json"))?;
            JobClip::from_effect(vfs, registry, dir, &effect)
        };
        let hit_stun_fallback = number("HIT_STUN_FALLBACK_MS")? / 1000.0;
        if hit_stun_fallback <= 0.0 {
            return Err(AssetError::Definition(lang::tr("assets.vanilla.hit_stun_fallback_ms_must").into()));
        }
        Ok(Self {
            clips: clips?.try_into().expect_text("assets.vanilla.s_set_clips_each_attack"),
            thrust,
            defense: defense?.try_into().expect_text("assets.vanilla.each_defense_operation_set_clips"), taunt_hours,
            human_hit_stun: hit_stun("humans", "humans/animations/male")?,
            goblin_hit_stun: hit_stun("monster/goblins/goblin", "monster/goblins/goblin/animations")?,
            hit_stun_fallback,
            taunt_effect, taunt_icon, taunt_hidden: buff["invisible_to_player"] == true,
            infection_hours, infection_willpower, infection_icon, infection_effect,
            ally_ratio: number("ALLY_AGGRO_RATIO")?, npc_threshold: number("CHANGE_TARGET_THRESHOLD_NPC")?,
            player_threshold: number("CHANGE_TARGET_THRESHOLD_PLAYER")?,
            focus_max: number("FOCUS_FIRE_MAX_MULTIPLIER")?,
        })
    }
}

//主目标和范围目标分别结算伤害、仇恨和临时效果。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct MeleeHit {
    pub damage: f32,
    pub minimum: Option<f32>,
    pub aggro_multiplier: f32,
    pub aggro_addition: f32,
    pub taunt_chance: f32,
}

impl MeleeHit {
    //显式的零伤害和未指定伤害倍率含义不同。
    fn read(doc: &Value) -> Result<Self> {
        let num = |key: &str| doc.get(key).map(|v| v.as_f64().map(|n| n as f32).filter(|n| n.is_finite())
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.i_m_move_invalid", &[format_args!("{key}")])))).transpose();
        let infection = &doc["inflictable_debuffs"]["infection"];
        let taunt_chance = if infection["uri"] == "stonehearth:buffs:knight:taunted_effect" {
            infection["chance"].as_f64().filter(|n| (0.0..=1.0).contains(n))
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.knight_s_sarcasm_effective").into()))? as f32
        } else { 0.0 };
        Ok(Self {
            damage: num("damage_multiplier")?.unwrap_or(1.0), minimum: num("minimum_damage")?,
            aggro_multiplier: num("aggro_multiplier")?.unwrap_or(1.0),
            aggro_addition: num("aggro_addition")?.unwrap_or(0.0), taunt_chance,
        })
    }
}

//动作选择与命中分别进行。编号只在加载时由动作名生成，运行时无需解析标识。
#[derive(Debug, Clone, Copy, Serialize)]
pub struct MeleeAction {
    pub id: u64,
    pub motion: MeleeMotion,
    pub priority: u8,
    pub cooldown: f32,
    pub contact: f32,
    pub primary: MeleeHit,
    pub area: Option<MeleeHit>,
    pub radius: Option<f32>,
    pub limit: usize,
}

impl MeleeAction {
    //默认装备、仓库装备和职业手册共用解析入口。
    pub(crate) fn read(doc: &Value) -> Result<Vec<Self>> {
        Self::read_with(doc, &[])
    }

    //兽类和食人魔的专属动作只在怪物模板中使用，居民的动作仍须匹配职业骨架表。
    pub(in crate::vanilla) fn read_with(doc: &Value, special: &[MeleeMotion]) -> Result<Vec<Self>> {
        let Some(data) = doc["entity_data"].get(ATTACKS) else { return Ok(Vec::new()) };
        let list = data.as_array().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.we_ll_have_have_teams").into()))?;
        list.iter().map(|action| {
            let name = action["name"].as_str().filter(|n| !n.is_empty())
                .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.close_action_missing_name").into()))?;
            let invalid = |key: &str| AssetError::Definition(lang::trf("assets.vanilla.we_re_close_combat_s", &[format_args!("{name}"), format_args!("{key}")]));
            let id = action_id(name);
            //旧短矛定义借用了正手挥击的效果名，仍按招式名识别突刺。
            let motion = if special.is_empty() && (name == MeleeMotion::Thrust.effect() || action["effect"] == MeleeMotion::Thrust.effect()) {
                MeleeMotion::Thrust
            } else {
                MOTIONS.into_iter().chain(special.iter().copied()).find(|m| action["effect"] == m.effect()).ok_or_else(|| invalid("effect"))?
            };
            let frame = action["active_frame"].as_u64().ok_or_else(|| invalid("active_frame"))?;
            let cooldown = action["cooldown"].as_u64().ok_or_else(|| invalid("cooldown"))?;
            let priority = action["priority"].as_u64().and_then(|x| x.try_into().ok()).ok_or_else(|| invalid("priority"))?;
            //近战脚本从动作外层读半径和额外目标数，内层提供每次受击的数值。
            let radius = action.get("aoe_range").map(|v| v.as_f64().filter(|n| *n > 0.0)
                .map(|n| n as f32).ok_or_else(|| invalid("aoe_range"))).transpose()?;
            let limit = action.get("aoe_target_limit").map(|v| v.as_u64().map(|n| n as usize)
                .ok_or_else(|| invalid("aoe_target_limit"))).transpose()?.unwrap_or(10);
            Ok(Self {
                id, motion, priority, contact: frame as f32 / crate::rig::FRAMES_PER_SECOND,
                cooldown: cooldown as f32 / 1000.0, primary: MeleeHit::read(action)?,
                area: action.get("aoe_effect").map(MeleeHit::read).transpose()?, radius, limit,
            })
        }).collect()
    }
}

//转职自带能力和升级手册按生效等级保留，换掉主手时只替换主手提供的动作。
#[derive(Debug, Clone, Default, Serialize)]
pub struct JobMelee {
    pub defenses: Vec<DefenseAction>,
    pub skills: Vec<(u8, u8, MeleeAction)>,
}

impl JobMelee {
    //升级替换只使上一册手册提供的动作失效，保留同职业的其他动作。
    pub(super) fn learn(&mut self, registry: &ModRegistry, vfs: &ModVfs, doc: &Value, max: u8) -> Result<()> {
        let mut manuals = std::collections::HashMap::<&str, std::ops::Range<usize>>::new();
        for level in 1..=max {
            let Some(perks) = doc["level_data"][level.to_string()]["perks"].as_array() else { continue };
            for perk in perks.iter().filter(|p| p["action_type"] == ATTACKS) {
                if perk["type"] == "add_chained_combat_action" {
                    let last = perk["last_equipment"].as_str().and_then(|uri| manuals.get(uri))
                        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.i_m_fighter_lack_pre", &[format_args!("{}", perk["id"])])))?;
                    for (_, until, _) in &mut self.skills[last.clone()] { *until = level - 1; }
                } else if perk["type"] != "add_combat_action" { continue; }
                let uri = perk["equipment"].as_str().ok_or_else(||
                    AssetError::Definition(lang::trf("assets.vanilla.i_m_fighter_lack_manual", &[format_args!("{}", perk["id"])])))?;
                let start = self.skills.len();
                let actions = MeleeAction::read(&registry.load_merged_json(vfs, uri)?)?;
                if actions.is_empty() { return Err(AssetError::Definition(lang::trf("assets.vanilla.handbook_we_re_short_action", &[format_args!("{uri}")]))); }
                self.skills.extend(actions.into_iter().map(|a| (level, max, a)));
                manuals.insert(uri, start..self.skills.len());
            }
        }
        Ok(())
    }
}
