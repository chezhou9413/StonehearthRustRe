use std::collections::VecDeque;

use glam::{IVec3, Vec3};
use sh_assets::defs::{ResourceCatalog, ResourceId};

pub use crate::attributes::{AttributeRolls, TraitEffects};
use crate::building::BuildWorkKind;
use crate::combat::{EquippedGear, citizen_max_hp};
use crate::embark::{CitizenGender, TraitId};
use crate::farming::FarmWorkKind;
use crate::jobs::{JobId, WorkOrderFlags};
use crate::multiplayer::PlayerId;
use crate::storage::CarriedItem;
use crate::survival::{BubbleKind, HungerLevel, MoodBand, ThoughtEntry};
use sh_assets::vanilla::meals::MealRules;

//可选居民种族（人类、琥珀石兔人族、友善兽人族、归化哥布林）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum CitizenRace {
    #[default]
    Human = 0,
    Rabbit = 1,
    Orc = 2,
    Goblin = 3,
    Construct = 4,
}

impl CitizenRace {
    //石构助手可以存档与联网同步，普通移民只从可选种族中生成。
    pub fn from_index(index: u8) -> Self {
        if index == Self::Construct as u8 { Self::Construct } else { Self::ALL.get(index as usize).copied().unwrap_or(Self::Human) }
    }

    pub const ALL: [CitizenRace; 4] = [
        CitizenRace::Human,
        CitizenRace::Rabbit,
        CitizenRace::Orc,
        CitizenRace::Goblin,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CitizenRace::Human => "人类",
            CitizenRace::Rabbit => "兔人族",
            CitizenRace::Orc => "兽人族",
            CitizenRace::Goblin => "哥布林",
            CitizenRace::Construct => "石构助手",
        }
    }
}

// 居民可选装束风格（自动职业装、冬装、精致工装、拉雅沙漠装/金线华服、北方风雪装及各阶护甲）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum OutfitStyle {
    #[default]
    JobDefault = 0,
    Winter = 1,
    Fine = 2,
    RayyaDesert = 3,
    RayyaGold = 4,
    Northern = 5,
    ArmorCloth = 6,
    ArmorLeather = 7,
    ArmorIron = 8,
    ArmorSteel = 9,
}

impl OutfitStyle {
    pub const ALL: [OutfitStyle; 10] = [
        OutfitStyle::JobDefault,
        OutfitStyle::Winter,
        OutfitStyle::Fine,
        OutfitStyle::RayyaDesert,
        OutfitStyle::RayyaGold,
        OutfitStyle::Northern,
        OutfitStyle::ArmorCloth,
        OutfitStyle::ArmorLeather,
        OutfitStyle::ArmorIron,
        OutfitStyle::ArmorSteel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            OutfitStyle::JobDefault => "职业专属装",
            OutfitStyle::Winter => "冬季棉服",
            OutfitStyle::Fine => "精致工装",
            OutfitStyle::RayyaDesert => "拉雅沙漠装",
            OutfitStyle::RayyaGold => "拉雅金线华服",
            OutfitStyle::Northern => "北方风雪装",
            OutfitStyle::ArmorCloth => "棉甲背心",
            OutfitStyle::ArmorLeather => "轻皮甲",
            OutfitStyle::ArmorIron => "锁子铁甲",
            OutfitStyle::ArmorSteel => "精钢重甲",
        }
    }
}

//每座城镇落营时放置的旗帜和火塘。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum PropKind {
    CampStandard,
    Firepit,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct WorldProp {
    pub id: u32,
    pub owner: u8,
    pub kind: PropKind,
    pub hearth_uri: Option<String>,
    pub fire: crate::firepit::FireState,
    pub pos: Vec3,
    pub yaw: f32,
    pub scale: f32,
}

//居民共享的外观模板。
#[derive(Debug, Clone, Copy)]
pub struct CitizenAppearance {
    pub is_female: bool,
    pub hair_model: &'static str,
    pub hair_material: &'static str,
    pub skin_material: &'static str,
    pub eyes_material: &'static str,
}

pub const APPEARANCE_PRESETS: [CitizenAppearance; 16] = [
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_1.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_brown_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_blue_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_2.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_black_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown1_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_brown_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_3.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_blonde_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_green_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_4.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_red_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_hazel_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_1.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_sandy_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown2_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_brown_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_2.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_platinum_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_blue_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_3.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_brown_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown1_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_hazel_material_map.json",
    },
    CitizenAppearance {
        is_female: false,
        hair_model: "stonehearth/entities/humans/male/hair_4.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_black_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown2_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_green_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_1.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_brown_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_blue_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_2.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_black_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown1_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_brown_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_3.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_blonde_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_green_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_4.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_red_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_hazel_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_1.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_sandy_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown2_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_brown_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_2.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_platinum_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_white_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_blue_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_3.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_brown_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown1_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_hazel_material_map.json",
    },
    CitizenAppearance {
        is_female: true,
        hair_model: "stonehearth/entities/humans/female/hair_4.qb",
        hair_material: "stonehearth/data/materials/material_maps/hair_black_material_map.json",
        skin_material: "stonehearth/data/materials/material_maps/skin_brown2_material_map.json",
        eyes_material: "stonehearth/data/materials/material_maps/eye_green_material_map.json",
    },
];

//人类精细外观配置（兼容发型、面部胡须、肤色、发色、瞳色五项独立自定义，并位压缩进 appearance_id）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HumanAppearanceSpec {
    pub is_female: bool,
    pub hair_style: u8,
    pub face_hair: u8,
    pub skin_color: u8,
    pub hair_color: u8,
    pub eye_color: u8,
}

impl HumanAppearanceSpec {
    pub const CUSTOM_FLAG: usize = 1 << 16;
    pub const MALE_HAIR_COUNT: u8 = 7;
    pub const FEMALE_HAIR_COUNT: u8 = 9;
    pub const MALE_FACE_HAIR_COUNT: u8 = 5;
    pub const SKIN_COLOR_COUNT: u8 = 3;
    pub const HAIR_COLOR_COUNT: u8 = 6;
    pub const EYE_COLOR_COUNT: u8 = 6;

    pub const SKIN_LABELS: [&'static str; 3] = ["白皙", "麦色", "深棕"];
    pub const HAIR_COLOR_LABELS: [&'static str; 6] = ["乌黑", "深棕", "赤红", "沙棕", "金黄", "银白"];
    pub const MALE_FACE_HAIR_LABELS: [&'static str; 5] = ["无", "浓眉", "下巴胡", "络腮胡", "大胡子"];

    //压缩到紧凑 appearance_id 中，无需变动联机与存档字段结构。
    pub fn encode(self) -> usize {
        let hair_max = if self.is_female { Self::FEMALE_HAIR_COUNT } else { Self::MALE_HAIR_COUNT };
        let hair = (self.hair_style % hair_max) as usize;
        let face = if self.is_female { 0 } else { (self.face_hair % Self::MALE_FACE_HAIR_COUNT) as usize };
        let skin = (self.skin_color % Self::SKIN_COLOR_COUNT) as usize;
        let hcol = (self.hair_color % Self::HAIR_COLOR_COUNT) as usize;
        let eye = (self.eye_color % Self::EYE_COLOR_COUNT) as usize;
        Self::CUSTOM_FLAG
            | usize::from(self.is_female)
            | (hair << 1)
            | (face << 5)
            | (skin << 8)
            | (hcol << 10)
            | (eye << 13)
    }

    //解包人类外观；旧版 0..16 编号仍按原预设表还原。
    pub fn decode(appearance_id: usize) -> Self {
        if (appearance_id & Self::CUSTOM_FLAG) != 0 {
            let is_female = (appearance_id & 1) != 0;
            let hair_max = if is_female { Self::FEMALE_HAIR_COUNT } else { Self::MALE_HAIR_COUNT };
            let hair_style = (((appearance_id >> 1) & 0xF) as u8) % hair_max;
            let face_hair = if is_female { 0 } else { (((appearance_id >> 5) & 0x7) as u8) % Self::MALE_FACE_HAIR_COUNT };
            let skin_color = (((appearance_id >> 8) & 0x3) as u8) % Self::SKIN_COLOR_COUNT;
            let hair_color = (((appearance_id >> 10) & 0x7) as u8) % Self::HAIR_COLOR_COUNT;
            let eye_color = (((appearance_id >> 13) & 0x7) as u8) % Self::EYE_COLOR_COUNT;
            return Self { is_female, hair_style, face_hair, skin_color, hair_color, eye_color };
        }
        let app = &APPEARANCE_PRESETS[appearance_id % APPEARANCE_PRESETS.len()];
        let hair_style = if app.hair_model.ends_with("hair_1.qb") {
            1
        } else if app.hair_model.ends_with("hair_2.qb") {
            2
        } else if app.hair_model.ends_with("hair_3.qb") {
            3
        } else {
            4
        };
        let skin_color = if app.skin_material.contains("brown2") {
            2
        } else if app.skin_material.contains("brown1") {
            1
        } else {
            0
        };
        let hair_color = if app.hair_material.contains("black") {
            0
        } else if app.hair_material.contains("brown") {
            1
        } else if app.hair_material.contains("red") {
            2
        } else if app.hair_material.contains("sandy") {
            3
        } else if app.hair_material.contains("blonde") {
            4
        } else {
            5
        };
        let eye_color = if app.eyes_material.contains("brown") {
            1
        } else if app.eyes_material.contains("green") {
            2
        } else if app.eyes_material.contains("hazel") {
            3
        } else if app.eyes_material.contains("aqua") {
            4
        } else if app.eyes_material.contains("black") {
            5
        } else {
            0
        };
        Self {
            is_female: app.is_female,
            hair_style,
            face_hair: 0,
            skin_color,
            hair_color,
            eye_color,
        }
    }

    //按发型编号查找模型，零表示光头。
    pub fn hair_model_path(self) -> Option<&'static str> {
        if self.is_female {
            match self.hair_style % Self::FEMALE_HAIR_COUNT {
                0 => None,
                1 => Some("stonehearth/entities/humans/female/hair_1.qb"),
                2 => Some("stonehearth/entities/humans/female/hair_2.qb"),
                3 => Some("stonehearth/entities/humans/female/hair_3.qb"),
                4 => Some("stonehearth/entities/humans/female/hair_4.qb"),
                5 => Some("stonehearth/entities/humans/female/hair_5.qb"),
                6 => Some("stonehearth/entities/humans/female/hair_6.qb"),
                7 => Some("stonehearth/entities/humans/female/hair_7.qb"),
                _ => Some("stonehearth/entities/humans/female/hair_8.qb"),
            }
        } else {
            match self.hair_style % Self::MALE_HAIR_COUNT {
                0 => None,
                1 => Some("stonehearth/entities/humans/male/hair_1.qb"),
                2 => Some("stonehearth/entities/humans/male/hair_2.qb"),
                3 => Some("stonehearth/entities/humans/male/hair_3.qb"),
                4 => Some("stonehearth/entities/humans/male/hair_4.qb"),
                5 => Some("stonehearth/entities/humans/male/hair_old_1.qb"),
                _ => Some("stonehearth/entities/humans/male/hair_old_2.qb"),
            }
        }
    }

    //按外观选项查找胡须和眉毛模型。
    pub fn face_hair_model_path(self) -> Option<&'static str> {
        if self.is_female {
            return None;
        }
        match self.face_hair % Self::MALE_FACE_HAIR_COUNT {
            0 => None,
            1 => Some("stonehearth/entities/humans/male/brows.qb"),
            2 => Some("stonehearth/entities/humans/male/chin_beard.qb"),
            3 => Some("stonehearth/entities/humans/male/chops.qb"),
            _ => Some("stonehearth/entities/humans/male/beard.qb"),
        }
    }

    pub fn skin_material_path(self) -> &'static str {
        match self.skin_color % Self::SKIN_COLOR_COUNT {
            0 => "stonehearth/data/materials/material_maps/skin_white_material_map.json",
            1 => "stonehearth/data/materials/material_maps/skin_brown1_material_map.json",
            _ => "stonehearth/data/materials/material_maps/skin_brown2_material_map.json",
        }
    }

    pub fn hair_material_path(self) -> &'static str {
        match self.hair_color % Self::HAIR_COLOR_COUNT {
            0 => "stonehearth/data/materials/material_maps/hair_black_material_map.json",
            1 => "stonehearth/data/materials/material_maps/hair_brown_material_map.json",
            2 => "stonehearth/data/materials/material_maps/hair_red_material_map.json",
            3 => "stonehearth/data/materials/material_maps/hair_sandy_material_map.json",
            4 => "stonehearth/data/materials/material_maps/hair_blonde_material_map.json",
            _ => "stonehearth/data/materials/material_maps/hair_platinum_material_map.json",
        }
    }

    pub fn eyes_material_path(self) -> &'static str {
        match self.eye_color % Self::EYE_COLOR_COUNT {
            0 => "stonehearth/data/materials/material_maps/eye_blue_material_map.json",
            1 => "stonehearth/data/materials/material_maps/eye_brown_material_map.json",
            2 => "stonehearth/data/materials/material_maps/eye_green_material_map.json",
            3 => "stonehearth/data/materials/material_maps/eye_hazel_material_map.json",
            4 => "stonehearth/data/materials/material_maps/eye_aqua_material_map.json",
            _ => "stonehearth/data/materials/material_maps/eye_black_material_map.json",
        }
    }
}

//居民骨骼动画状态（完整覆盖搬运、进食、睡眠、倒地、社交、游泳、工坊专职与战斗动作）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum AnimState {
    Idle = 0,
    Walk = 1,
    Chop = 2,
    Work = 3,
    Hoe = 4,
    Fiddle = 5,
    ClimbUp = 6,
    ClimbDown = 7,
    CarryPickup = 8,
    CarryWalk = 9,
    CarryIdle = 10,
    CarryPutdown = 11,
    MeleeSwing = 12,
    BowShot = 13,
    Promote = 14,
    SitChair = 15,
    EatChair = 16,
    EatGround = 17,
    Sleep = 18,
    Incapacitated = 19,
    Carried = 20,
    Panic = 21,
    WarmHands = 22,
    Run = 23,
    Talk = 24,
    Saw = 25,
    Chisel = 26,
    HerbalistGrind = 27,
    GeomancerWork = 28,
    ShieldBlock = 29,
    Parry = 30,
    ClericHeal = 31,
    Swim = 32,
    CombatIdle = 33,
    CombatShieldIdle = 34,
    ArcherIdle = 35,
    MeleeBackhand = 36,
    MeleeSpin = 37,
    CombatHit = 38,
    KnockoutFall = 39,
    Cower = 40,
    SleepFlat = 41,
    PowerSpike = 42,
    Dodge = 43,
    Wave = 44,
    TalkQuestion = 45,
    TalkListen = 46,
    TalkYes = 47,
    TalkNo = 48,
    TalkConsider = 49,
    TalkDelighted = 50,
    TalkIrritated = 51,
    TalkUnsure = 52,
    Applaud = 53,
    ApplaudUp = 54,
    Proud = 55,
    WatchUp = 56,
    Reservation = 57,
    Confetti = 58,
    DanceHandsUp = 59,
    DanceShuffle = 60,
    DanceMonkey = 61,
    Laugh = 62,
    WatchPet = 63,
    YesThink = 64,
    NoThink = 65,
    Cry = 66,
    CastGeomancer = 67,
    Whistle = 68,
    LookAround = 69,
    Wrench = 70,
    PickupFromTable = 71,
    CarryPickupMid = 72,
    CarryPickupHigh = 73,
    CarryPutdownMid = 74,
    CarryPutdownHigh = 75,
    PutdownOnTable = 76,
    Anger = 77,
    BrowWipe = 78,
    Complete = 79,
    Concerned = 80,
    FistPump = 81,
    FootTap = 82,
    Readiness = 83,
    Relieved = 84,
    Roar = 85,
    Shout = 86,
    IdleSway = 87,
    TalkExclamation = 88,
    TalkNoLong = 89,
    TalkSurprise = 90,
    Yawn = 91,
    PatrolWalk = 92,
    GoToSleep = 93,
    LieDown = 94,
    LightFire = 95,
    SitDown = 96,
    SitGround = 97,
    ClericCast = 98,
    Despair = 99,
    BowFast = 100,
    BowDouble = 101,
    MeleeTwoHanded = 102,
    OgreStomp = 103,
    MonsterCast = 104,
    GolemSlam = 105,
    CarriedPanic = 106,
    LowerPatient = 107,
    LowerPatientOnBed = 108,
    Lifted = 109,
    Lowered = 110,
    Thrust = 111,
    Bite = 112,
    Claws = 113,
    Twist = 114,
    PowerStrike = 115,
}

impl AnimState {
    //按目标高度选择的三种抱起动作共用交接时机。
    pub fn is_pickup(self) -> bool {
        matches!(self, Self::CarryPickup | Self::CarryPickupMid | Self::CarryPickupHigh)
    }

    //客户端和模拟端共用交谈动作的文件名，动作都只播放一遍。
    pub const CONVERSATION_ANIMS: &'static [(Self, &'static str, bool)] = &[
        (Self::Talk, "talk_generic.json", false),
        (Self::WatchPet, "emote_watch_pet.json", false),
        (Self::Wave, "emote_wave.json", false),
        (Self::TalkQuestion, "talk_question.json", false),
        (Self::TalkYes, "talk_yes_quick.json", false),
        (Self::TalkNo, "talk_no_quick.json", false),
        (Self::TalkConsider, "talk_consideration.json", false),
        (Self::TalkDelighted, "emote_delighted.json", false),
        (Self::TalkIrritated, "talk_exclamation_irritated.json", false),
        (Self::TalkUnsure, "talk_idontknow.json", false),
        (Self::Applaud, "emote_applaud.json", false),
        (Self::Proud, "emote_proud.json", false),
        (Self::DanceHandsUp, "emote_dance_handsup.json", false),
        (Self::DanceShuffle, "emote_dance_shuffle.json", false),
        (Self::DanceMonkey, "emote_dance_themonkey.json", false),
        (Self::Laugh, "emote_laugh.json", false),
        (Self::Whistle, "whistle.json", false),
        (Self::LookAround, "idle_look_around.json", false),
        (Self::YesThink, "talk_yes_think.json", false),
        (Self::NoThink, "talk_no_think.json", false),
        (Self::Cry, "emote_cry.json", false),
        (Self::Anger, "emote_anger.json", false),
        (Self::BrowWipe, "emote_browwipe.json", false),
        (Self::Complete, "emote_complete.json", false),
        (Self::Concerned, "emote_concerned.json", false),
        (Self::FistPump, "emote_fistpump.json", false),
        (Self::FootTap, "emote_foottap.json", false),
        (Self::Readiness, "emote_readiness.json", false),
        (Self::Relieved, "emote_relieved.json", false),
        (Self::Roar, "emote_roar.json", false),
        (Self::Shout, "emote_shout.json", false),
        (Self::IdleSway, "idle_sway.json", false),
        (Self::TalkExclamation, "talk_exclamation.json", false),
        (Self::TalkNoLong, "talk_no.json", false),
        (Self::TalkSurprise, "talk_surprise.json", false),
        (Self::Yawn, "yawn.json", false),
    ];

    //从网络协议或紧凑字节解码动画状态
    pub fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Walk,
            2 => Self::Chop,
            3 => Self::Work,
            4 => Self::Hoe,
            5 => Self::Fiddle,
            6 => Self::ClimbUp,
            7 => Self::ClimbDown,
            8 => Self::CarryPickup,
            9 => Self::CarryWalk,
            10 => Self::CarryIdle,
            11 => Self::CarryPutdown,
            12 => Self::MeleeSwing,
            13 => Self::BowShot,
            14 => Self::Promote,
            15 => Self::SitChair,
            16 => Self::EatChair,
            17 => Self::EatGround,
            18 => Self::Sleep,
            19 => Self::Incapacitated,
            20 => Self::Carried,
            21 => Self::Panic,
            22 => Self::WarmHands,
            23 => Self::Run,
            24 => Self::Talk,
            25 => Self::Saw,
            26 => Self::Chisel,
            27 => Self::HerbalistGrind,
            28 => Self::GeomancerWork,
            29 => Self::ShieldBlock,
            30 => Self::Parry,
            31 => Self::ClericHeal,
            32 => Self::Swim,
            33 => Self::CombatIdle,
            34 => Self::CombatShieldIdle,
            35 => Self::ArcherIdle,
            36 => Self::MeleeBackhand,
            37 => Self::MeleeSpin,
            38 => Self::CombatHit,
            39 => Self::KnockoutFall,
            40 => Self::Cower,
            41 => Self::SleepFlat,
            42 => Self::PowerSpike,
            43 => Self::Dodge,
            44 => Self::Wave,
            45 => Self::TalkQuestion,
            46 => Self::TalkListen,
            47 => Self::TalkYes,
            48 => Self::TalkNo,
            49 => Self::TalkConsider,
            50 => Self::TalkDelighted,
            51 => Self::TalkIrritated,
            52 => Self::TalkUnsure,
            53 => Self::Applaud,
            54 => Self::ApplaudUp,
            55 => Self::Proud,
            56 => Self::WatchUp,
            57 => Self::Reservation,
            58 => Self::Confetti,
            59 => Self::DanceHandsUp,
            60 => Self::DanceShuffle,
            61 => Self::DanceMonkey,
            62 => Self::Laugh,
            63 => Self::WatchPet,
            64 => Self::YesThink,
            65 => Self::NoThink,
            66 => Self::Cry,
            67 => Self::CastGeomancer,
            68 => Self::Whistle,
            69 => Self::LookAround,
            70 => Self::Wrench,
            71 => Self::PickupFromTable,
            72 => Self::CarryPickupMid,
            73 => Self::CarryPickupHigh,
            74 => Self::CarryPutdownMid,
            75 => Self::CarryPutdownHigh,
            76 => Self::PutdownOnTable,
            77 => Self::Anger,
            78 => Self::BrowWipe,
            79 => Self::Complete,
            80 => Self::Concerned,
            81 => Self::FistPump,
            82 => Self::FootTap,
            83 => Self::Readiness,
            84 => Self::Relieved,
            85 => Self::Roar,
            86 => Self::Shout,
            87 => Self::IdleSway,
            88 => Self::TalkExclamation,
            89 => Self::TalkNoLong,
            90 => Self::TalkSurprise,
            91 => Self::Yawn,
            92 => Self::PatrolWalk,
            93 => Self::GoToSleep,
            94 => Self::LieDown,
            95 => Self::LightFire,
            96 => Self::SitDown,
            97 => Self::SitGround,
            98 => Self::ClericCast,
            99 => Self::Despair,
            100 => Self::BowFast,
            101 => Self::BowDouble,
            102 => Self::MeleeTwoHanded,
            103 => Self::OgreStomp,
            104 => Self::MonsterCast,
            105 => Self::GolemSlam,
            106 => Self::CarriedPanic,
            107 => Self::LowerPatient,
            108 => Self::LowerPatientOnBed,
            109 => Self::Lifted,
            110 => Self::Lowered,
            111 => Self::Thrust,
            112 => Self::Bite,
            113 => Self::Claws,
            114 => Self::Twist,
            115 => Self::PowerStrike,
            _ => Self::Idle,
        }
    }

    //弓箭手出手与收势共用职业动作的时长。
    pub fn is_bow_action(self) -> bool {
        matches!(self, Self::BowShot | Self::BowFast | Self::BowDouble)
    }

    //居民近战动作由各自的骨架剪辑确定收势时刻。
    pub fn is_melee_action(self) -> bool {
        matches!(self, Self::MeleeSwing | Self::MeleeBackhand | Self::MeleeSpin | Self::PowerSpike | Self::MeleeTwoHanded)
    }

    //闪避、招架和格挡的持续时间分别由角色骨架决定。
    pub fn is_defense(self) -> bool {
        matches!(self, Self::Dodge | Self::ShieldBlock | Self::Parry)
    }

    //受击动作在播完核心片段前保持当前姿态。
    pub fn combat_lock_secs(self) -> f32 {
        match self {
            Self::CombatHit => 0.38,
            _ => 0.0,
        }
    }
}

//草药师前往货位时保留药品和取药位置，拿到后改用手中实物。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MedicinePickup {
    pub(crate) source: crate::work_supplies::Source,
    pub(crate) kind: sh_assets::defs::ResourceId,
    pub(crate) grade: crate::storage::ItemQuality,
    pub(crate) stand: IVec3,
}

//散货和待收家具按实体预约，箱内货物另按品质及剩余格数区分。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum HaulSource {
    Ground(u32),
    Deployed { id: u32, kind: ResourceId },
    Box { id: u32, kind: ResourceId, voxels: u16, quality: crate::storage::ItemQuality },
}

impl HaulSource {
    //寻路失败时只暂缓对应的货源。
    pub(crate) fn id(self) -> u32 {
        match self { Self::Ground(id) | Self::Box { id, .. } | Self::Deployed { id, .. } => id }
    }
}

//每件顺路货物独占一个收货名额。开始去取这一件时，货源预约转交给当前任务。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct HaulStop {
    pub(crate) source: Option<HaulSource>,
    pub(crate) slot_idx: usize,
}

//居民当前执行的任务状态机
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CitizenTask {
    ConsumeNeed(crate::ConsumeNeed),
    Idle,
    ModWork { slot: usize, remaining: u32, activity: crate::ModActivity },
    CollectTool(crate::promotion_pickup::PromotionPickup),
    CollectGear(crate::equipment::GearPickup),
    Promoting { job: JobId, tool: CarriedItem },
    MoveTo,
    Celebrate { site_id: u32, round: u8 },
    VictoryParty { next: f32 },
    Farewell { next: f32 },
    DepartTown { exit: IVec3 },
    Teleport { cell: IVec3, duration: f32 },
    Dance { duration: f32 },
    PetChat { pet_id: u32 },
    Pray { statue: u32, action: AnimState, played: u8 },
    LightFire(crate::firepit::Lighting),
    AdmireFire { pit: u32, seat: IVec3 },
    Harvest {
        node_id: u32,
        swing_timer: f32,
    },
    FarmWork {
        plot_idx: usize,
        kind: FarmWorkKind,
        elapsed: f32,
        increment: u16,
    },
    //转田和卸货时保留农活归属，放下目标随任务一起同步。
    DropHarvest { target: Option<IVec3> },
    BuildWork {
        kind: BuildWorkKind,
        stand: IVec3,
        target_pos: Vec3,
        remaining: f32,
        swing_timer: f32,
    },
    AnimalWork(crate::animal_work::AnimalWork),
    Planter(crate::planters::PlanterWork),
    Activity(crate::activities::Work),
    Alter(crate::alterations::Work),
    Fertilize(crate::farming::FertilizeWork),
    WorkSupply(crate::work_supplies::WorkTrip),
    CraftHandling(crate::work_supplies::CraftHandling),
    CraftDelivery(crate::work_supplies::CraftDelivery),
    HaulPickup {
        source: HaulSource,
        slot_idx: usize,
    },
    PickingUp {
        source: HaulSource,
        slot_idx: usize,
        remaining: f32,
    },
    HaulDeliver {
        slot_idx: usize,
    },
    PuttingDown {
        slot_idx: usize,
        remaining: f32,
    },
    MineWork {
        zone_id: u32,
        cell: IVec3,
        remaining: f32,
        swing_timer: f32,
    },
    CraftWork {
        job: JobId,
        order_id: u32,
        workbench_pos: Vec3,
        carrying_inputs: bool,
        elapsed: f32,
        duration: f32,
    },
    TrapPatrol {
        zone_id: u32,
        cell: IVec3,
        survey: bool,
        remaining: f32,
    },
    Eat {
        food: Option<ResourceId>,
        remaining: f32,
        food_quality: u8,
        item_quality: crate::storage::ItemQuality,
        satisfaction: f32,
        chair_satisfaction: f32,
        chair_id: Option<u32>,
        //坐下前实际到达的落脚点，餐毕或打断时从同一侧起身。
        seat_approach: Option<IVec3>,
    },
    SeekFood {
        food_cell: IVec3,
        food_item_id: Option<u32>,
        container: Option<(u32, crate::storage::ItemQuality)>,
        resource: Option<sh_assets::defs::ResourceId>,
    },
    SeekBed {
        bed_id: u32,
        bed_cell: IVec3,
        for_injury: bool,
    },
    Sleep {
        in_bed: bool,
        bed_id: Option<u32>,
        approach: Option<IVec3>,
        remaining: f32,
        #[serde(default)]
        total_duration: f32,
        #[serde(default)]
        for_injury: bool,
    },
    Fight {
        target: Option<crate::combat::CombatTarget>,
        supporting: Option<u32>,
        swing_timer: f32,
    },
    Rescue {
        target_citizen_id: u32,
        stage: u8,
        bed_id: Option<u32>,
        dest_cell: IVec3,
        remaining: f32,
    },
    TendPasture {
        pasture_id: u32,
        remaining: f32,
    },
    RepairSiege {
        furniture_id: u32,
        remaining: f32,
    },
    HealPatient {
        patient_id: u32,
        bed_id: Option<u32>,
        pickup: Option<MedicinePickup>,
        magic: bool,
        remaining: f32,
    },
    //牧师记住规划路径时的伤员位置，靠近后在当前位置完成治疗动作。
    ClericCare { patient_id: u32, patient_cell: IVec3, casting: bool },
    //领队和同行者都在寻路成功后进入值勤状态。
    PatrolDuty { leader: u32 },
    //仓库无可用货位时，手中物品在到达落点并做完放下动作后才落地。
    HaulLoose { target: Option<IVec3> },
    //餐食和睡眠已经结算，出口被堵住时仍占用原来的床椅。
    AwaitExit { furniture_id: u32, approach: IVec3 },
    //逃跑路线由移动系统推进，蜷缩时按动作时钟计时。
    Panic { threat: u32, cower: bool },
}

impl CitizenTask {
    //实际坐下或躺下后才需要从床椅旁起身。
    pub(crate) fn mounted_at(&self) -> Option<(u32, IVec3)> {
        match *self {
            Self::Eat { chair_id: Some(id), seat_approach: Some(p), .. }
            | Self::Sleep { bed_id: Some(id), approach: Some(p), .. }
            | Self::AwaitExit { furniture_id: id, approach: p } => Some((id, p)),
            _ => None,
        }
    }

    //取餐、等待起身和送药时的实物归居民自己的城镇。
    pub(crate) fn personal_cargo(&self) -> bool {
        matches!(self, Self::SeekFood { .. } | Self::Eat { .. } | Self::AwaitExit { .. } | Self::HealPatient { .. })
    }

    //卧床休养与睡觉共用躺卧动作，只有睡觉播放睡眠标记和摇篮曲。
    pub fn resting_from_injury(&self) -> bool {
        matches!(self, Self::SeekBed { for_injury: true, .. } | Self::Sleep { for_injury: true, .. })
    }

    //随姿态同步会改变手持物和动作的短时任务。
    pub fn sync_with_pose(&self) -> bool {
        matches!(self, Self::ConsumeNeed(_) | Self::SeekFood { .. } | Self::Eat { .. } | Self::SeekBed { .. } | Self::Sleep { .. }
            | Self::AwaitExit { .. } | Self::Rescue { .. } | Self::HealPatient { .. } | Self::ClericCare { .. }
            | Self::PatrolDuty { .. } | Self::Fight { .. } | Self::RepairSiege { .. }
            | Self::CollectTool(_) | Self::CollectGear(_) | Self::CraftHandling(_) | Self::CraftDelivery(_) | Self::CraftWork { .. }
            | Self::HaulPickup { .. } | Self::PickingUp { .. } | Self::HaulLoose { .. }
            | Self::HaulDeliver { .. } | Self::PuttingDown { .. }
            | Self::Harvest { .. } | Self::MineWork { .. } | Self::FarmWork { .. } | Self::DropHarvest { .. }
            | Self::BuildWork { .. } | Self::WorkSupply(_) | Self::Promoting { .. } | Self::Teleport { .. } | Self::Farewell { .. } | Self::DepartTown { .. })
    }

    //仓库变动时同步搬运各阶段引用的货位。
    pub(crate) fn haul_slot_mut(&mut self) -> Option<&mut usize> {
        match self {
            Self::CraftDelivery(crate::work_supplies::CraftDelivery::Storage(slot_idx)) => Some(slot_idx),
            Self::HaulPickup { slot_idx, .. } | Self::PickingUp { slot_idx, .. }
            | Self::HaulDeliver { slot_idx } | Self::PuttingDown { slot_idx, .. } => Some(slot_idx),
            _ => None,
        }
    }
}

//居民当前持有的职业工具。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[repr(u8)]
pub enum HeldTool {
    Axe = 0,
    Pickaxe = 1,
    Hoe = 2,
    Hammer = 3,
    Blade = 4,
    Bow = 5,
    Saw = 6,
    Chisel = 7,
    BlacksmithHammer = 8,
    Spoon = 9,
    Spindle = 10,
    Staff = 11,
    Wrench = 12,
    Talisman = 13,
    Crook = 14,
    Knife = 15,
    Mace = 16,
    MasonHammer = 17,
    Pestle = 18,
    Mortar = 19,
}

impl HeldTool {
    pub const COUNT: usize = 20;

    //职业动作只显示效果文件绑定的主手工具，摆弄物料的动作空手完成。
    pub fn for_crafter_job(job: JobId) -> Option<Self> {
        match job {
            JobId::Carpenter => Some(Self::Saw),
            JobId::Mason => Some(Self::MasonHammer),
            JobId::Blacksmith => Some(Self::BlacksmithHammer),
            JobId::Herbalist => Some(Self::Pestle),
            JobId::Engineer => Some(Self::Wrench),
            JobId::Geomancer => Some(Self::Talisman),
            _ => None,
        }
    }
}

//居民状态和动作过渡数据。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Citizen {
    pub id: u32,
    pub owner: PlayerId,
    pub name: String,
    pub role: String,
    pub race: CitizenRace,
    pub outfit_style: OutfitStyle,
    pub job: JobId,
    pub job_level: u8,
    pub job_xp: f32,
    pub attributes: AttributeRolls,
    //按职业保存不足一次经验奖励的值勤步数。
    pub protection_ticks: Vec<u32>,
    pub job_levels_history: Vec<u8>,
    //外来居民保留加入事件允许的职业位，其余居民沿用本族规则。
    pub allowed_jobs: Option<Vec<JobId>>,
    pub work_orders: WorkOrderFlags,
    //外援不改变居民归属，按受雇城镇保存个人勾选。
    pub working_for: Option<PlayerId>,
    pub saved_work_orders: [Option<WorkOrderFlags>; crate::town::MAX_TOWNS],
    pub avoid_taming: bool,
    pub avoid_training: bool,
    //转职委任独立于眼下的动作，普通任务中断和读档都能继续领取。
    pub promotion_order: Option<crate::promotion_pickup::PromotionOrder>,
    pub gender: CitizenGender,
    pub mind: u8,
    pub body: u8,
    pub spirit: u8,
    pub traits: Vec<TraitId>,
    //存档与联机名册保留特质标识，派生数值按当前内容包重建。
    #[serde(skip)]
    pub trait_effects: TraitEffects,
    pub work_speed: f32,
    pub appearance_id: usize,
    //部署期间保留成品的种类、品质和署名。
    pub golem: Option<crate::DeployedGolem>,
    pub home_cell: IVec3,
    pub pos: Vec3,
    pub yaw: f32,
    pub anim_state: AnimState,
    pub anim_time: f32,
    pub prev_anim_state: AnimState,
    pub prev_anim_time: f32,
    pub anim_blend: f32,
    pub path: VecDeque<IVec3>,
    pub move_speed: f32,
    pub idle_timer: f32,
    pub path_fail_streak: u8,
    pub idle_rounds: u8,
    pub carrying: Option<ResourceId>,
    pub carrying_quality: crate::storage::ItemQuality,
    pub carrying_maker: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub carrying_component: Option<std::num::NonZeroU32>,
    pub carrying_food: crate::storage::FoodState,
    //手持建材的实际余量，零表示完整物品。
    pub carrying_voxels: u16,
    //已经开封的肥料按原袋保存余量，改种、撤田和中断不会退还一整袋。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fertilizer_bags: Vec<crate::farming::FertilizerBag>,
    pub carrying_reserve: Option<String>,
    pub backpack: Vec<CarriedItem>,
    //从工位收走的成品单独保管，临时去用餐或避险不占用普通搬运背包。
    pub craft_pack: Vec<CarriedItem>,
    pub haul_stops: Vec<HaulStop>,
    pub held_tool: Option<HeldTool>,
    pub task: CitizenTask,
    // 战斗编队、生命值、重伤昏迷与自动穿戴装备
    pub party: Option<u8>,
    pub hp: f32,
    pub max_hp: f32,
    //非零表示重伤，记录距离下次意志结算还剩多少模拟步。
    pub guts_ticks: u16,
    pub guts: f32,
    pub rescue_reserved_by: Option<u32>,
    #[serde(default)]
    pub rescue_requested: bool,
    #[serde(default)]
    pub recuperating_on_ground: bool,
    pub gear: EquippedGear,
    pub attack_cd: f32,
    pub cleric: crate::world_gameplay::cleric::ClericState,
    //生存与心情系统（饱食度/困倦度/社交/士气/想法/偏好/对话/气泡）
    pub food_energy: f32,
    pub sleepiness: f32,
    pub happiness: f32,
    pub morale_target: f32,
    pub journal: crate::town::journal::JournalMemory,
    pub environment: crate::world_gameplay::space::Environment,
    pub teleport_day: Option<u32>,
    pub thoughts: Vec<ThoughtEntry>,
    pub bubble: Option<(BubbleKind, f32)>,
    #[serde(default)]
    pub extra_traits: Vec<String>,
    pub social_satisfaction: f32,
    //距下次消耗社交满足感的模拟秒数。
    pub social_timer: f32,
    //每次祈祷检查增加一点需求，只有完成两遍动作才清零。
    pub prayer_need: u8,
    pub prayer_timer: f32,
    #[serde(default)]
    pub preferences: crate::survival::ItemPreferences,
    #[serde(default)]
    pub last_appeal_pos: [f32; 3],
    #[serde(default)]
    pub last_appeal_score: f32,
    #[serde(default)]
    pub conversation: Option<crate::survival::ConversationState>,
    //个人增益、战斗动作和技能冷却随居民存档。
    #[serde(default)]
    pub buffs: crate::buffs::BuffSet,
    #[serde(default)]
    pub melee: crate::world_gameplay::strikes::MeleeState,
    //攻击收势后开始恢复，期间可以走位和防御。
    #[serde(default)]
    pub attack_recovery: f32,
    #[serde(default)]
    pub courage_pulse: Option<f32>,
    #[serde(default)]
    pub tonic_cd_hours: f32,
}

impl Citizen {
    //贪吃同时提高热量上限、消耗和生命上限。
    pub fn appetite(traits: &[String]) -> f32 {
        if traits.iter().any(|t| t == "stonehearth:traits:glutton") { 1.2 } else { 1.0 }
    }

    //饥饿阈值使用热量绝对值，只有上限和进度条按体质换算。
    pub fn max_food_energy(&self, rules: &MealRules) -> f32 {
        if self.has_trait_uri("stonehearth:traits:glutton") { rules.maximum * rules.glutton_max } else { rules.maximum }
    }

    //饕餮特质影响每次消耗的热量，和个人的进食间隔分别计算。
    pub(crate) fn calorie_burn(&self, rules: &MealRules, gm: &crate::gm::GmGraphRunner) -> f32 {
        let amount = gm.children.get(&self.id).map_or(rules.hourly_loss, |child| f32::from(child.hourly_loss));
        let burn = self.weather_effects().map(|e| e.calorie_burn).product::<f32>();
        if self.has_trait_uri("stonehearth:traits:glutton") { amount * rules.glutton_burn * burn }
        else { amount * burn }
    }

    //保留饥饿时的负热量，显示值最低为零。
    pub fn food_percent(&self, rules: &MealRules) -> f32 {
        (100.0 * self.food_energy / self.max_food_energy(rules)).clamp(0.0, 100.0)
    }

    //以累计等级和当前职业耐力更新生命上限，额外热量和生命使用同一饕餮特质。
    pub(crate) fn natural_max_hp(&self, resources: &ResourceCatalog, bonus: f32) -> f32 {
        let body = self.condition_body(resources);
        let base = citizen_max_hp(body, &self.job_levels_history, self.attributes, bonus);
        let stamina = self.attributes.stamina(body, bonus);
        let extra = if self.buffs.has(crate::buffs::BuffKind::StaminaTonic) {
            stamina * (resources.tonics().stamina - 1.0)
        } else { 0.0 };
        let limit = 1.0 - self.buffs.health_reduction;
        let hp = (base - stamina + self.condition_stat(resources, stamina + extra, |d| d.stamina))
            * Self::appetite(&self.extra_traits) * limit;
        hp.min(self.potion_haste(resources).1)
    }

    //按属性恢复生命、体力和社交需求，保留个人偏好。
    pub fn reset_vitals(&mut self, world: &crate::GameWorld) {
        let resources = &world.resources;
        self.update_health_reduction(resources, world.game_mode as usize);
        self.buffs.job_body = world.training_body(self);
        if !world.is_child(self) { self.max_hp = self.natural_max_hp(resources, world.job_benefits(self).battle.stamina); }
        self.hp = self.max_hp;
        self.guts = resources.max_guts();
        self.guts_ticks = 0;
        self.rescue_reserved_by = None;
        self.rescue_requested = false;
        self.recuperating_on_ground = false;
        self.social_satisfaction = resources.social_rules().human.initial(self.id);
        self.happiness = 60.0;
        self.morale_target = 60.0;
    }

    //统一查询是否拥有某特质（同时兼容 16 核心枚举与 42 全量 URI 表）
    pub fn has_trait_uri(&self, uri: &str) -> bool {
        if self.extra_traits.iter().any(|u| u == uri) {
            return true;
        }
        self.traits.iter().any(|t| t.uri() == uri)
    }

    //根据居民基础值、职业专长和当前状态计算派生属性。
    #[inline]
    fn luck_multiplier(&self) -> f32 {
        if self.buffs.has(crate::buffs::BuffKind::Lucky) { 1.2 } else { 1.0 }
    }

    //访学只增加三项属性，过期后立即停止参与下一次工作判定。
    #[inline]
    fn visit_bonus<'a>(&self, resources: &'a ResourceCatalog) -> Option<&'a sh_assets::vanilla::amberstone::Visit> {
        self.buffs.has(crate::buffs::BuffKind::AmberstoneVisit)
            .then(|| &resources.vanilla.as_ref().expect("访学需要氏族定义").amberstone.visit)
    }

    //勤勉先计入职业和访学加值，再计算幸运和精力补剂。
    pub fn diligence(&self, world: &crate::GameWorld) -> f32 {
        let perk = world.job_benefits(self).diligence;
        let visit = self.visit_bonus(&world.resources).map_or(0.0, |v| v.diligence);
        let energy = if self.buffs.has(crate::buffs::BuffKind::EnergyTonic) { world.resources.tonics().diligence } else { 1.0 };
        let effects = world.mod_state.resident_effects(&world.resources, self);
        let value = (f32::from(self.condition_mind(&world.resources)) * 10.0 + self.attributes.diligence as f32 + perk + visit + effects.diligence)
            .max(0.0) * self.luck_multiplier() * energy * effects.rates.diligence * self.weather_effects().map(|e| e.diligence).product::<f32>();
        self.condition_stat(&world.resources, value, |d| d.diligence)
    }

    //好奇心参与本次工作奖励。
    #[inline]
    pub fn curiosity(&self, world: &crate::GameWorld) -> f32 {
        let bonus = world.mod_state.resident_effects(&world.resources, self).curiosity;
        let multiplier = world.custom_shrine(self.owner).map_or(1.0, |s| f32::from(s.curiosity));
        let value = (f32::from(self.condition_mind(&world.resources)) * 10.0 + self.attributes.curiosity as f32 + bonus)
            .max(0.0) * self.luck_multiplier() * multiplier;
        self.condition_stat(&world.resources, value, |d| d.curiosity)
    }

    //创造力取决于心智与个人修正。
    #[inline]
    pub fn inventiveness(&self, resources: &ResourceCatalog) -> f32 {
        f32::from(self.condition_mind(resources)) * 10.0 + self.attributes.inventiveness as f32
    }

    //先加个人修正和光环，再依次应用节日与补剂的倍率。
    pub(crate) fn combat_muscle_bonus(&self, resources: &ResourceCatalog) -> f32 {
        let base = self.condition_body(resources) as f32 * 10.0;
        let hero = if self.buffs.has(crate::buffs::BuffKind::Cheer(crate::buffs::CheerDay::Hero)) { resources.town_bonuses().hero_muscle } else { 1.0 };
        let tonic = if self.buffs.has(crate::buffs::BuffKind::StrengthTonic) { resources.tonics().muscle } else { 1.0 };
        (base + self.attributes.muscle as f32 + self.buffs.muscle_bonus()) * hero * tonic - base
    }

    //人物面板展示当前肌力。
    #[inline]
    pub fn muscle(&self, world: &crate::GameWorld) -> f32 {
        let bonus = world.job_benefits(self).battle.muscle + world.mod_state.resident_effects(&world.resources, self).muscle;
        let muscle = self.condition_body(&world.resources) as f32 * 10.0 + self.combat_muscle_bonus(&world.resources) + bonus;
        self.condition_stat(&world.resources, muscle * self.luck_multiplier(), |d| d.muscle)
    }

    //耐力补剂按当前职业与基础耐力共同计算。
    #[inline]
    pub fn stamina(&self, world: &crate::GameWorld) -> f32 {
        let resources = &world.resources;
        let effects = world.mod_state.resident_effects(resources, self);
        let bonus = world.job_benefits(self).battle.stamina + effects.stamina;
        let tonic = if self.buffs.has(crate::buffs::BuffKind::StaminaTonic) { resources.tonics().stamina } else { 1.0 };
        let stamina = self.attributes.stamina(self.condition_body(resources), bonus) * self.luck_multiplier() * tonic * effects.rates.stamina;
        self.condition_stat(resources, stamina, |d| d.stamina)
    }

    #[inline]
    pub fn speed_stat(&self) -> f32 {
        77.0 + self.body as f32 * 3.0 + self.attributes.speed as f32 + self.gear.bonuses.speed
    }

    //先结算职业属性点，再应用特质、补剂和当前伤势。
    #[inline]
    pub fn movement_stat(&self, world: &crate::GameWorld) -> f32 {
        if let Some(spec) = self.golem_spec(world) { return f32::from(spec.speed); }
        let energy = if self.buffs.has(crate::buffs::BuffKind::EnergyTonic) { world.resources.tonics().speed } else { 1.0 };
        let perks = world.job_benefits(self);
        let effects = world.mod_state.resident_effects(&world.resources, self);
        let body_effect = self.potion_attribute(&world.resources, 1, self.body.saturating_add(self.buffs.job_body)) - f32::from(self.body);
        let speed = (self.speed_stat() + body_effect * 3.0 + perks.speed + perks.battle.speed + effects.speed).max(0.0) * self.trait_effects.speed
            * effects.rates.speed * energy * self.potion_haste(&world.resources).0 * self.injury_speed(&world.resources);
        let speed = self.weather_effects().fold(speed, |v, e| (v * e.speed).max(e.min_speed));
        let speed = self.condition_stat(&world.resources, speed, |d| d.speed);
        self.buffs.guest_effects(&world.resources).fold(speed, |v, (_, _, e)| match e {
            sh_assets::encounters::GuestEffectKind::Fog { speed_cap } => v.min(f32::from(*speed_cap)),
            _ => v,
        })
    }

    //勇气补剂对已有职业加成和光环一同生效。
    #[inline]
    pub fn courage(&self, world: &crate::GameWorld) -> f32 {
        let resources = &world.resources;
        let effects = world.mod_state.resident_effects(resources, self);
        let knight_bonus = world.job_benefits(self).battle.courage + effects.courage;
        let hero = if self.buffs.has(crate::buffs::BuffKind::Cheer(crate::buffs::CheerDay::Hero)) { resources.town_bonuses().hero_courage } else { 1.0 };
        let tonic = if self.buffs.has(crate::buffs::BuffKind::CourageTonic) { resources.tonics().courage } else { 1.0 };
        let base = f32::from(self.condition_spirit(resources)) * 10.0 + self.attributes.courage as f32 + knight_bonus + self.gear.bonuses.courage_add;
        let courage = self.buffs.courage(base) * self.gear.bonuses.courage * self.luck_multiplier() * hero * tonic * effects.rates.courage;
        let courage = self.condition_stat(resources, courage, |d| d.courage);
        self.buffs.guest_effects(resources).fold(courage, |v, (_, _, e)| match e {
            sh_assets::encounters::GuestEffectKind::Fright { courage_percent, .. } => v * f32::from(*courage_percent) / 100.0,
            _ => v,
        })
    }

    //感染倍率作用于职业、装备和卧床加成后的意志力，不改变昏迷时的意志条。
    #[inline]
    pub fn willpower(&self, world: &crate::GameWorld) -> f32 {
        let perks = world.job_benefits(self);
        let effects = world.mod_state.resident_effects(&world.resources, self);
        let herb = perks.willpower + perks.battle.willpower + effects.willpower;
        let rest = if self.resting_in_bed() { world.resources.sleep_rules().health.resting_willpower } else { 0.0 };
        let storm = if self.buffs.has(crate::buffs::BuffKind::TitanWave)
            || self.buffs.has(crate::buffs::BuffKind::Sandstorm) { 0.2 } else { 1.0 };
        let infection = if self.buffs.has(crate::buffs::BuffKind::UndeadInfection) {
            world.resources.vanilla.as_ref().expect("感染需要战斗定义").constants.melee.infection_willpower
        } else { 1.0 };
        let will = (f32::from(self.condition_spirit(&world.resources)) * 10.0 + self.attributes.willpower as f32 + herb + rest) * self.gear.bonuses.willpower
            * self.luck_multiplier() * storm * infection * effects.rates.willpower * self.weather_effects().map(|e| e.willpower).product::<f32>();
        let will = self.condition_stat(&world.resources, will, |d| d.willpower);
        self.buffs.guest_effects(&world.resources).fold(will, |v, (_, _, e)| match e {
            sh_assets::encounters::GuestEffectKind::Fatigue { willpower_percent } => v * f32::from(*willpower_percent) / 100.0,
            _ => v,
        })
    }

    //访学增加基础同情心，牧师专长、装备和异味各自应用倍率。
    #[inline]
    pub fn compassion(&self, world: &crate::GameWorld) -> f32 {
        let visit = self.visit_bonus(&world.resources).map_or(0.0, |v| v.compassion);
        let bonus = world.mod_state.resident_effects(&world.resources, self).compassion;
        let base = (f32::from(self.condition_spirit(&world.resources)) * 10.0 + self.attributes.compassion as f32 + visit + bonus) * world.job_benefits(self).cleric.compassion
            * self.gear.bonuses.compassion;
        let base = self.condition_stat(&world.resources, base, |d| d.compassion);
        self.buffs.stench().map_or(base, |improved| base * world.resources.herding.shepherd(improved).stench_compassion)
    }

    //灵感日和访学可以叠加，配方预览与实际制作使用同一数值。
    #[inline]
    pub fn inspiration(&self, world: &crate::GameWorld) -> f32 {
        let resources = &world.resources;
        let bonus = if self.buffs.has(crate::buffs::BuffKind::Cheer(crate::buffs::CheerDay::Muse)) {
            resources.town_bonuses().muse_inspiration
        } else { 0.0 };
        f32::from(self.condition_spirit(resources)) - 3.0 + bonus + self.visit_bonus(resources).map_or(0.0, |v| v.inspiration)
            + world.mod_state.resident_effects(resources, self).inspiration
    }

    //治疗专长影响选药和实际包扎，以同一倍率计算有效恢复量。
    #[inline]
    pub(crate) fn herbalist_heal_mult(&self, world: &crate::GameWorld) -> f32 {
        let benefits = world.job_benefits(self);
        benefits.healing_multiplier.unwrap_or(if benefits.healing_bonus { world.resources.careers.herbalist_heal_multiplier } else { 1.0 })
    }

    // 全部职业累计等级（参与最大生命与升级经验）
    #[inline]
    pub fn total_job_levels(&self) -> u32 {
        crate::combat::career_level(&self.job_levels_history)
    }

    //职业热情通过心情改变效率。
    #[inline]
    pub fn effective_work_speed(&self, world: &crate::GameWorld) -> f32 {
        if self.golem.is_some() { return self.work_speed; }
        let resources = &world.resources;
        let modifiers = world.mod_state.resident_effects(resources, self);
        (self.work_speed * self.mood_band(resources).work_speed_mult(resources)).clamp(0.6, 2.8) * modifiers.work_rate()
    }

    //工匠的备料记在批次里，移动时只读行程上记录的负重，不必扫描工坊。
    #[inline]
    fn carrying_load(&self) -> bool {
        if self.carrying.is_some() || self.carrying_reserve.is_some()
            || !self.backpack.is_empty() || !self.craft_pack.is_empty() { return true; }
        match self.task {
            CitizenTask::WorkSupply(trip) => trip.carrying_inputs(),
            CitizenTask::CraftWork { carrying_inputs, .. } => carrying_inputs,
            CitizenTask::CraftHandling(action) => action.carrying_inputs(),
            _ => false,
        }
    }

    //手持物品、原料和背包货物都在交付后立即解除负重。
    #[inline]
    pub fn effective_move_speed(&self, world: &crate::GameWorld) -> f32 {
        //魔像使用实体速度百分比，不套用居民的体魄和心情。
        if let Some(spec) = self.golem_spec(world) {
            return self.move_speed * (f32::from(spec.speed) / 100.0) * self.buffs.move_speed_mult(&world.resources);
        }
        let encumbered = if self.carrying_load() { self.trait_effects.carrying } else { 1.0 };
        let speed_roll = self.movement_stat(world) / (77.0 + self.body as f32 * 3.0);
        (self.move_speed * speed_roll * self.mood_band(&world.resources).move_speed_mult(&world.resources) * encumbered * self.buffs.move_speed_mult(&world.resources))
            .clamp(1.2, 9.0)
    }

    //职业热情按特质定义中的职业引用判断。
    pub fn has_passion_for_current_job(&self) -> bool {
        self.trait_effects.prefers(self.job)
    }

    //热量恰好达到饥饿界线时，头顶提示与进食判定使用同一档。
    pub fn hunger_level(&self, rules: &MealRules) -> HungerLevel {
        HungerLevel::from_energy(self.food_energy, self.max_food_energy(rules), rules)
    }

    //工速、交谈、移动与人物面板共用居民当前的心情分档。
    pub fn mood_band(&self, resources: &ResourceCatalog) -> MoodBand {
        self.mood_at(self.happiness, resources)
    }

    //沉稳居民使用特质定义的分界值。
    pub fn mood_thresholds(&self, resources: &ResourceCatalog) -> [f32; 4] {
        let mood = resources.mood_rules();
        if self.has_trait_uri("stonehearth:traits:stoic") { mood.stoic_thresholds } else { mood.thresholds }
    }

    //当前心情和预估心情共用同一套分段。
    pub fn mood_at(&self, happiness: f32, resources: &ResourceCatalog) -> MoodBand {
        MoodBand::from_thresholds(happiness, self.mood_thresholds(resources))
    }

    //护送时保留倒计时，直到伤员实际苏醒才清零。
    pub fn is_incapacitated(&self) -> bool {
        self.guts_ticks > 0
    }

    //集结与拆除据点不计作正在跟特定敌人交战。
    pub fn fighting_monster(&self) -> Option<u32> {
        match self.task {
            CitizenTask::Fight { target: Some(crate::combat::CombatTarget::Monster(id)), .. } => Some(id),
            _ => None,
        }
    }

    //当前是否处于不可被打断的战斗出手或格挡受击窗口内
    pub fn is_combat_anim_locked(&self) -> bool {
        if self.anim_state.is_bow_action() || self.anim_state.is_melee_action() || self.anim_state.is_defense() { return self.attack_cd > 0.0; }
        let lock = self.anim_state.combat_lock_secs();
        lock > 0.0 && self.anim_time < lock
    }

    //返回该居民在战斗待命时的戒备姿态（弓手/持盾/单手）
    pub fn combat_idle_anim(&self) -> AnimState {
        if self.job == JobId::Archer {
            AnimState::ArcherIdle
        } else if self.job == JobId::Knight
            || self.gear.slot(crate::combat::GearSlot::LeftArm).is_some()
            || self.gear.shield_def > 0.5
        {
            AnimState::CombatShieldIdle
        } else {
            AnimState::CombatIdle
        }
    }

    //只有实际拿着的货物才计入库存，转职信物和工坊手部动作由各自任务保管。
    pub fn hand_cargo(&self) -> Option<CarriedItem> {
        Some(CarriedItem {
            maker: self.carrying_maker,
            component_id: self.carrying_component,
            food: self.carrying_food,
            build_voxels: self.carrying_voxels,
            ..CarriedItem::new(self.carrying?, self.carrying_quality, 1)
        })
    }

    //城镇盘点包含暂存的工坊成品。借调前已将原城镇的成品卸下。
    pub(crate) fn packed_items(&self) -> impl Iterator<Item = &CarriedItem> {
        self.backpack.iter().chain(&self.craft_pack)
    }

    //受雇者仍从本城取餐和用药，工作物资才属于雇主。
    pub(crate) fn hand_owner(&self) -> u8 {
        if self.task.personal_cargo() { self.owner } else { self.work_player() }
    }

    //移出手中唯一的货物，同时清理对应的品质、署名、保质期和施工余量。
    pub(crate) fn take_hand_cargo(&mut self) -> Option<CarriedItem> {
        let item = self.hand_cargo()?;
        self.carrying = None;
        self.carrying_food = Default::default();
        self.carrying_maker = None;
        self.carrying_component = None;
        self.carrying_quality = crate::storage::ItemQuality::Normal;
        self.carrying_voxels = 0;
        Some(item)
    }

    //按绘制用的动作时间切换信物，避免插值时提前消失。
    pub fn displayed_item(&self, resources: &ResourceCatalog, anim_time: f32) -> Option<ResourceId> {
        match self.task {
            CitizenTask::Eat { food, .. } => food,
            CitizenTask::Promoting { tool, .. } =>
                (anim_time < self.promotion_clip(resources).remove_talisman).then_some(tool.resource_id()),
            CitizenTask::CraftHandling(action) => action.held_item(),
            CitizenTask::BuildWork { .. } if self.anim_state == AnimState::Work => None,
            CitizenTask::CraftDelivery(dest) if !dest.searching() => self.craft_pack.first().map(|it| it.resource_id()),
            CitizenTask::FarmWork { .. } | CitizenTask::TendPasture { .. } | CitizenTask::Planter(_) | CitizenTask::Fertilize(_) | CitizenTask::HealPatient { .. }
                if self.anim_state == AnimState::Fiddle => None,
            _ => self.carrying,
        }
    }
    //端餐时使用单份模型，搬运和交付成品时按各自的保质期选择模型。
    pub fn held_variant<'a>(&self, world: &'a crate::GameWorld) -> Option<&'a str> {
        if let CitizenTask::CraftDelivery(dest) = self.task && !dest.searching() {
            let item = self.craft_pack.first()?;
            return world.decay_stage(item.resource_id(), item.food)?.model.as_deref();
        }
        if self.carrying.is_none() && let CitizenTask::Eat { food: Some(kind), .. } = self.task {
            return world.resources.get(kind).meta.food.as_ref()?.serving_qb.as_deref();
        }
        world.decay_stage(self.carrying?, self.carrying_food)?.model.as_deref()
    }
    //切换动作时平滑混合姿态，清理被打断的出手。
    pub fn set_anim(&mut self, next: AnimState, reset_time: bool) {
        if self.anim_state != next {
            if self.anim_state.is_defense() && !next.is_defense() { self.attack_cd = 0.0; }
            if (self.anim_state.is_melee_action() && !next.is_melee_action())
                || (self.anim_state.is_bow_action() && !next.is_bow_action()) {
                self.melee.cancel();
                self.attack_cd = 0.0;
            }
            self.prev_anim_state = self.anim_state;
            self.prev_anim_time = self.anim_time;
            self.anim_state = next;
            self.anim_blend = 0.0;
            if reset_time {
                self.anim_time = 0.0;
            }
        } else if reset_time {
            self.prev_anim_state = self.anim_state;
            self.prev_anim_time = self.anim_time;
            self.anim_blend = 0.25;
            self.anim_time = 0.0;
        }
    }

    pub fn cell_pos(&self) -> IVec3 {
        IVec3::new(
            self.pos.x.floor() as i32,
            self.pos.y.round() as i32,
            self.pos.z.floor() as i32,
        )
    }

    //岗位面板与升级结算共用全部职业的累计等级。
    pub fn xp_to_next_level(&self, resources: &ResourceCatalog) -> u32 {
        use sh_assets::native::Point;
        let alias = self.job.alias(resources);
        let mut call = self.mod_call(alias, f64::from(resources.careers.first_level_xp));
        call.args[0] = f64::from(resources.careers.additional_level_xp);
        call.args[1] = f64::from(self.total_job_levels().max(1) - 1);
        resources.native.numeric(Point::CareerThreshold, call, alias, |n| n).round().max(1.0) as u32
    }

    //数值补丁使用居民和职业的只读快照，不向扩展提供内部对象地址。
    pub(crate) fn mod_call<'a>(&self, key: &'a str, amount: f64) -> sh_assets::native::abi::Call<'a> {
        let mut call = sh_assets::native::abi::Call::new(key, amount);
        call.actor = self.id;
        call.owner = u32::from(self.owner);
        call.pos = self.pos.to_array();
        call.level = u32::from(self.job_level);
        call
    }

    //工坊在按配方难度折算前计入好奇心，其余工作在职业倍率后计入。
    pub(crate) fn curiosity_bonus(&self, world: &crate::GameWorld) -> f32 {
        (self.curiosity(world) * world.resources.experience_rules().curiosity_factor).round().max(0.0)
    }

    //职业面板与转职结算都按加入事件、种族和构装体身份过滤。
    pub fn allows_job(&self, job: JobId) -> bool {
        if self.allowed_jobs.as_ref().is_some_and(|allowed| !allowed.contains(&job)) { return false; }
        match self.race {
            CitizenRace::Construct => false,
            CitizenRace::Rabbit => matches!(job, JobId::Worker | JobId::Archer | JobId::Mason | JobId::Geomancer),
            _ => true,
        }
    }

    //职业树检查曾经达到的最高等级。
    pub fn highest_level_for(&self, job: JobId) -> u8 {
        let h = self.job_levels_history[job.index()];
        if self.job == job {
            h.max(self.job_level)
        } else {
            h
        }
    }

    //按当前任务和手中物资显示居民状态。
    pub fn status_text(&self, resources: &ResourceCatalog) -> String {
        if self.is_incapacitated() {
            return match self.anim_state {
                AnimState::Carried => "同伴护送中",
                AnimState::SleepFlat => "卧床休养中",
                _ if self.rescue_reserved_by.is_some() => "同伴正在赶来",
                _ if self.recuperating_on_ground => "营地休养中",
                _ if !self.rescue_requested => "倒地，尚未呼救",
                _ => "倒地等待救援",
            }.to_owned();
        }
        if self.anim_state == AnimState::CarriedPanic { return "被触手缠住，等待营救".into(); }
        if let Some(chat) = self.conversation && matches!(self.task, CitizenTask::Idle) {
            let subject = chat.subject.label(resources);
            return match chat.stage {
                crate::survival::ConversationStage::Greeting => "和同伴打招呼".into(),
                crate::survival::ConversationStage::Move => "靠近同伴聊聊天".into(),
                crate::survival::ConversationStage::Bridge(_) if chat.teacher == Some(self.id) => "向同伴传授经验".into(),
                crate::survival::ConversationStage::Bridge(_) if chat.teacher.is_some() => "向同伴请教".into(),
                _ => format!("和同伴聊起了{subject}"),
            };
        }
        match self.task {
            CitizenTask::Idle if self.carrying.is_some() => "正在寻找可用货位".to_string(),
            CitizenTask::Idle => {
                if self.path.is_empty() {
                    "城镇待命中".to_string()
                } else {
                    "在领地内巡逻".to_string()
                }
            }
            CitizenTask::MoveTo => "前往指定位置".to_string(),
            CitizenTask::Panic { cower: false, .. } => "正逃离威胁".to_owned(),
            CitizenTask::Panic { cower: true, .. } => "惊恐地蜷缩着".to_owned(),
            CitizenTask::Celebrate { round: 0, .. } if !self.path.is_empty() => "前往竣工集合点".to_owned(),
            CitizenTask::Celebrate { round: 0, .. } => "欣赏新建筑".to_owned(),
            CitizenTask::Celebrate { .. } => "庆祝建筑竣工".to_owned(),
            CitizenTask::VictoryParty { .. } if !self.path.is_empty() => "前往庆典".to_owned(),
            CitizenTask::VictoryParty { .. } => "参加庆典".to_owned(),
            CitizenTask::Farewell { .. } if !self.path.is_empty() => "前往欢送会".to_owned(),
            CitizenTask::Farewell { .. } => "欢送远征队".to_owned(),
            CitizenTask::DepartTown { .. } => "出发前往新的定居点".to_owned(),
            CitizenTask::PetChat { .. } => "和小动物玩耍".to_owned(),
            CitizenTask::ModWork { slot, activity, .. } => activity.label(resources, slot),
            CitizenTask::ConsumeNeed(work) => work.label(resources),
            CitizenTask::Dance { .. } => "开心地跳舞".to_owned(),
            CitizenTask::Teleport { .. } => "正在紧急解困".to_owned(),
            CitizenTask::Pray { .. } if self.trait_effects.watch_lights => "追逐萤火虫".to_owned(),
            CitizenTask::Pray { .. } if !self.path.is_empty() => "前往兔子雕像".to_owned(),
            CitizenTask::Pray { .. } => "在兔子雕像前祈祷".to_owned(),
            CitizenTask::LightFire(work) => work.label().to_owned(),
            CitizenTask::AdmireFire { .. } if !self.path.is_empty() => "前往火塘旁休息".to_owned(),
            CitizenTask::AdmireFire { .. } => "在火塘旁休息".to_owned(),
            CitizenTask::CollectTool(p) => format!("前往领取{}的转职工具", p.job.label()),
            CitizenTask::CollectGear(p) => format!("{}{}", if self.path.is_empty() { "正在穿戴" } else { "前往领取" },
                resources.get(p.kind).display_name),
            CitizenTask::Promoting { job, .. } => format!("正在就任{}", job.label()),
            CitizenTask::Harvest { .. } => {
                if self.path.is_empty() {
                    "正在砍伐/采集资源".to_string()
                } else {
                    "前往资源点采集".to_string()
                }
            }
            CitizenTask::FarmWork { kind, .. } => match (self.path.is_empty(), kind) {
                (false, FarmWorkKind::Till) => "前往农田开垦",
                (true, FarmWorkKind::Till) => "正在挥锄翻土",
                (false, FarmWorkKind::Plant) => "前往农田播种",
                (true, FarmWorkKind::Plant) => "正在播种作物",
                (false, FarmWorkKind::Harvest) => "前往农田收获",
                (true, FarmWorkKind::Harvest) => "正在收获成熟作物",
            }
            .to_string(),
            CitizenTask::DropHarvest { target: Some(_) } if self.path.is_empty() => "正在放下收获物".to_string(),
            CitizenTask::DropHarvest { target: None } if self.path.is_empty() => "正在整理收获物".to_string(),
            CitizenTask::DropHarvest { .. } => "搬着收获物离开田垄".to_string(),
            CitizenTask::BuildWork { .. } | CitizenTask::WorkSupply(_) if self.picking_supply() => "正在拿取施工物品".to_owned(),
            CitizenTask::BuildWork { .. } | CitizenTask::WorkSupply(_) if self.placing_fixture() => "正在放下待装物品".to_owned(),
            CitizenTask::WorkSupply(trip) if trip.fixture_job().is_some() => {
                if self.carrying.is_some() || self.carrying_reserve.is_some() {
                    "正将配件送往安装位置".to_owned()
                } else if trip.has_physical_reservation() {
                    "前往领取工地配件".to_owned()
                } else {
                    "前往营地领取配件".to_owned()
                }
            }
            CitizenTask::BuildWork { kind: BuildWorkKind::BuildStandaloneFurniture { .. }, .. }
                if self.anim_state == AnimState::CastGeomancer => {
                let left = self.geomancer_cast_seconds(resources) - self.anim_time;
                if left > 0.0 { format!("正在施展地术，剩余 {left:.1} 秒") }
                else { "等待居民让出召唤位置".to_owned() }
            }
            CitizenTask::BuildWork { kind: BuildWorkKind::BuildStandaloneFurniture { .. }, .. }
                if self.carrying.is_some() && !self.path.is_empty() => "正在把成品送往安装位置".to_owned(),
            CitizenTask::BuildWork { kind, .. } => match (self.path.is_empty(), kind) {
                (false, BuildWorkKind::BuildStandaloneLadder { .. }) => "前往搭建木梯",
                (true, BuildWorkKind::BuildStandaloneLadder { .. }) => "正在搭建木梯",
                (_, BuildWorkKind::TeardownStandaloneLadder { .. }) => "正在拆除木梯",
                (false, BuildWorkKind::BuildLadder { .. } | BuildWorkKind::BuildScaffold { .. }) => {
                    "前往搭建脚手架与木梯"
                }
                (true, BuildWorkKind::BuildLadder { .. } | BuildWorkKind::BuildScaffold { .. }) => {
                    "正在搭建脚手架"
                }
                (false, BuildWorkKind::DigFoundation { .. }) => "前往工地挖地基",
                (true, BuildWorkKind::DigFoundation { .. }) => "正在开挖地基",
                (false, BuildWorkKind::ClearSiteItem { .. }) => "前往工地搬开散货",
                (true, BuildWorkKind::ClearSiteItem { .. }) => "正在搬开施工位置的物品",
                (false, BuildWorkKind::BuildVoxel { .. }) => "前往工地砌筑建筑",
                (true, BuildWorkKind::BuildVoxel { .. }) => "正在挥锤建造房屋",
                (false, BuildWorkKind::PlaceSiteFixture { .. } | BuildWorkKind::BuildStandaloneFurniture { .. }) => {
                    "前往安装家具与门窗"
                }
                (true, BuildWorkKind::PlaceSiteFixture { .. } | BuildWorkKind::BuildStandaloneFurniture { .. }) => {
                    "正在布置家具与门窗"
                }
                (_, BuildWorkKind::TeardownScaffold { .. } | BuildWorkKind::TeardownLadder { .. }) => {
                    "正在拆除脚手架与木梯"
                }
            }
            .to_string(),
            //同一站位连续取件时，原地交接不短暂显示为赶路。
            CitizenTask::HaulPickup { .. } if self.path.back().is_none_or(|&p| p == self.cell_pos()) =>
                "正在拾取物资".to_owned(),
            CitizenTask::HaulPickup { .. } if !self.backpack.is_empty() =>
                format!("顺路取货 · 已装包 {} 件", self.backpack.len()),
            CitizenTask::HaulPickup { source: HaulSource::Deployed { .. }, .. } => "前往收起家具".to_string(),
            CitizenTask::HaulPickup { source: HaulSource::Box { .. }, .. } => "前往箱柜调拨物资".to_string(),
            CitizenTask::HaulPickup { .. } => "前往拾取地面物资".to_string(),
            CitizenTask::PickingUp { .. } => "正在拾取物资".to_string(),
            CitizenTask::HaulLoose { target: None } => "正在寻找临时放货位置".to_owned(),
            CitizenTask::HaulLoose { .. } if self.path.is_empty() => "正在空地放下物资".to_owned(),
            CitizenTask::HaulLoose { .. } => "将物资搬往附近空地".to_owned(),
            CitizenTask::HaulDeliver { .. } | CitizenTask::PuttingDown { .. } => match self.carrying {
                Some(res) if !self.backpack.is_empty() => format!("运送{}等 {} 件物资", resources.get(res).display_name, self.backpack.len() + 1),
                Some(res) => format!("搬运{}回仓库", resources.get(res).display_name),
                None => "搬运物资中".to_string(),
            },
            CitizenTask::MineWork { .. } => {
                if self.path.is_empty() {
                    "正在挥镐挖掘矿石".to_string()
                } else {
                    "前往矿区挖掘".to_string()
                }
            }
            CitizenTask::CraftHandling(action) => action.status(resources),
            CitizenTask::CraftDelivery(dest) => dest.status().to_owned(),
            CitizenTask::CraftWork { job, elapsed, .. } => {
                if !self.path.is_empty() {
                    format!("前往{}工坊开工", job.label())
                } else if elapsed == 0.0 {
                    format!("为{}工坊备料", job.label())
                } else {
                    format!("正在{}工坊制作物品", job.label())
                }
            }
            CitizenTask::TrapPatrol { survey, .. } => {
                if survey {
                    "勘察狩猎区".to_string()
                } else if self.path.is_empty() {
                    "正在检查狩猎陷阱".to_string()
                } else {
                    "前往狩猎区巡逻".to_string()
                }
            }
            CitizenTask::SeekFood { resource, container, .. } => {
                let Some(kind) = self.carrying.or(resource) else { return "前往营地领口粮".to_owned() };
                let dish = &resources.get(kind).display_name;
                match self.anim_state {
                    AnimState::Fiddle | AnimState::CarryPickup if self.carrying.is_none() => format!("正在分餐 · {dish}"),
                    AnimState::CarryPutdown => format!("放下{dish}准备分餐"),
                    _ if self.carrying.is_some() && !self.path.is_empty() => format!("端着{dish}找地方分餐"),
                    _ if self.carrying.is_some() => format!("正在拿取{dish}"),
                    _ if container.is_some() => format!("去储物柜取{dish}"),
                    _ => format!("前往领取{dish}"),
                }
            }
            CitizenTask::Eat { chair_id, food, food_quality, .. } => {
                let dish = food.map_or("餐食", |kind| resources.get(kind).display_name.as_str());
                if !self.path.is_empty() {
                    if chair_id.is_some() { format!("端着{dish}前往座位") } else { format!("端着{dish}寻找空地") }
                } else if food_quality >= 4 {
                    format!("正在享用{dish}")
                } else {
                    format!("正在吃{dish}")
                }
            }
            CitizenTask::AwaitExit { .. } => "出口被堵住，等待起身".to_string(),
            CitizenTask::SeekBed { for_injury: true, .. } => "前往病床休养".to_string(),
            CitizenTask::SeekBed { .. } => "前往床铺准备就寝".to_string(),
            CitizenTask::Sleep { for_injury: true, .. } => "正在卧床养伤".to_string(),
            CitizenTask::Sleep { .. } if self.anim_state == AnimState::Yawn => "打着哈欠准备入睡".to_string(),
            CitizenTask::Sleep { .. } if self.anim_state == AnimState::GoToSleep => "正在上床休息".to_string(),
            CitizenTask::Sleep { .. } if self.anim_state == AnimState::LieDown => "困极了，准备打地铺".to_string(),
            CitizenTask::Sleep { in_bed, .. } => {
                if in_bed {
                    "正在床上香甜入睡".to_string()
                } else {
                    "困极了，在地上打盹".to_string()
                }
            }
            CitizenTask::Fight { target: Some(crate::combat::CombatTarget::Wildlife { .. }), .. } => "正在狩猎".to_owned(),
            CitizenTask::Fight { supporting: Some(_), .. } => "赶去支援队友".to_owned(),
            CitizenTask::Fight { target: None, .. } => "前往指令位置".to_owned(),
            CitizenTask::Fight { .. } => match self.anim_state {
                AnimState::BowDouble => "连续射击",
                AnimState::BowFast => "快速射击",
                AnimState::BowShot => "瞄准射击",
                _ => "正在迎战敌对怪物！",
            }.to_string(),
            CitizenTask::Rescue { stage: 0, .. } if self.path.is_empty() => "正在扶起伤员".to_owned(),
            CitizenTask::Rescue { stage: 0, .. } => "前往救助倒地的同伴".to_owned(),
            CitizenTask::Rescue { bed_id: Some(_), .. } if self.path.is_empty() => "正在将伤员安置到床上".to_owned(),
            CitizenTask::Rescue { .. } if self.path.is_empty() => "正在营地安置伤员".to_owned(),
            CitizenTask::Rescue { bed_id: Some(_), .. } => "护送伤员到床边休养".to_string(),
            CitizenTask::Rescue { .. } => "护送伤员返回营地".to_string(),
            CitizenTask::AnimalWork(work) if work.fetching_feed() && self.anim_state == AnimState::CarryPickup =>
                "正在领取牧场饲料".to_owned(),
            CitizenTask::AnimalWork(work) => work.label().to_string(),
            CitizenTask::Planter(work) => work.label().to_owned(),
            CitizenTask::Activity(work) => work.label().to_owned(),
            CitizenTask::Alter(work) => work.label(resources),
            CitizenTask::Fertilize(work) => work.label().to_owned(),
            CitizenTask::WorkSupply(_) if self.carrying.is_some() || self.carrying_reserve.is_some() => "抱着原料返回工作地点".to_string(),
            CitizenTask::WorkSupply(_) => "前往仓库领取工作原料".to_string(),
            CitizenTask::TendPasture { .. } if self.anim_state == AnimState::Fiddle => "投喂牧场动物".to_string(),
            CitizenTask::TendPasture { .. } => "运送饲料到牧场".to_string(),
            CitizenTask::RepairSiege { .. } if self.anim_state != AnimState::Wrench => "前往维护设施".to_owned(),
            CitizenTask::RepairSiege { .. } => "正在维护设施".to_owned(),
            CitizenTask::ClericCare { casting: true, .. } if self.cleric_recovering(resources) => "治疗后收势".to_owned(),
            CitizenTask::ClericCare { casting: true, .. } => "正在施展治疗术".to_owned(),
            CitizenTask::ClericCare { .. } => "前往能看见伤员的位置".to_owned(),
            CitizenTask::PatrolDuty { leader } if leader == self.id => "正在巡逻".to_owned(),
            CitizenTask::PatrolDuty { .. } => "跟随队长巡逻".to_owned(),
            CitizenTask::HealPatient { pickup, patient_id, .. } => {
                let name = self.treatment_item().map_or("药品", |kind| resources.get(kind).display_name.as_str());
                if pickup.is_some() { format!("前往领取{name}") }
                else if self.picking_supply() { format!("正在取出{name}") }
                else if patient_id == self.id { format!("用{name}给自己包扎") }
                else if self.anim_state == AnimState::Fiddle { format!("用{name}给伤员包扎") }
                else { format!("送{name}到病床旁") }
            }
        }
    }
}
