mod geometry;
mod retirement;

use serde::{Deserialize, Serialize};

use crate::combat::MonsterKind;
use sh_assets::vanilla::orc_war::Tier;

// 敌方营地 3D 建筑构件（支持攻击摧毁：亡灵墓穴/狼笼/宝箱怪营地构件带真实耐久）
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CampProp {
    pub qb_path: String,
    pub offset: [f32; 3],
    pub yaw: f32,
    pub scale: f32,
    #[serde(default = "default_prop_hp")]
    pub hp: f32,
    #[serde(default = "default_prop_hp")]
    pub max_hp: f32,
}

fn default_prop_hp() -> f32 {
    180.0
}

// 原版石炉敌方实体营地类型
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CampKind {
    GoblinRaidCamp,
    GoblinWolfOutpost,
    OgoInvasionCamp,
    KoboldOutpost,
    OrcWarchiefFortress,
    Khan(Tier),
    UndeadCrypt,
    Wild(sh_assets::vanilla::raids::wild::Kind),
    ForestWildsLair,
    TitanRift,
    //只由地标画刷生成，不关联袭击波次。
    Ruin([u8; 3]),
}

impl CampKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::GoblinRaidCamp => "哥布林酋长掠夺营地",
            Self::GoblinWolfOutpost => "哥布林前锋狼笼哨站",
            Self::OgoInvasionCamp => "奥戈大军前沿营寨",
            Self::KoboldOutpost => "红窑狗头人远程哨所",
            Self::OrcWarchiefFortress => "老可汗兽人战酋要塞",
            Self::Khan(_) => "老可汗挑战营地",
            Self::UndeadCrypt => "荒野亡灵墓穴",
            Self::Wild(kind) => kind.label(),
            Self::ForestWildsLair => "远古林地魔物巢穴",
            Self::TitanRift => "腐化传送营火",
            Self::Ruin(_) => "遗迹",
        }
    }

    // 生成该营地的原版 .qb 实体建筑群布局（核心建筑耐久高于外围栅栏与墓碑）
    pub fn build_props(self) -> Vec<CampProp> {
        let p = |path: &str, ox: f32, oz: f32, yaw: f32, scale: f32, hp: f32| CampProp {
            qb_path: path.to_string(),
            offset: [ox, 0.0, oz],
            yaw,
            scale,
            hp,
            max_hp: hp,
        };
        match self {
            Self::GoblinRaidCamp => vec![
                p("stonehearth/entities/monsters/goblins/goblin_chief_hut/goblin_tent.qb", 0.0, 0.0, 0.2, 0.14, 240.0),
                p("stonehearth/entities/monsters/goblins/goblin_hut/goblin_hut.qb", -4.2, 2.2, 1.1, 0.13, 180.0),
                p("stonehearth/entities/monsters/goblins/goblin_boss_banner/goblin_boss_banner.qb", 2.8, -1.2, 0.0, 0.13, 120.0),
                p("stonehearth/entities/monsters/goblins/goblin_barricade/goblin_barricade.qb", 3.5, 3.4, 0.5, 0.12, 110.0),
                p("stonehearth/entities/monsters/goblins/goblin_barricade/goblin_barricade.qb", -3.2, -3.5, 2.6, 0.12, 110.0),
            ],
            //前锋营地由战役根据驻地部件和编队生成。
            Self::GoblinWolfOutpost | Self::Khan(_) => Vec::new(),
            Self::OgoInvasionCamp => vec![
                p("stonehearth/entities/monsters/goblins/goblin_boss_hut/goblin_boss_hut.qb", 0.0, 0.0, 0.0, 0.15, 340.0),
                p("stonehearth/entities/monsters/goblins/goblin_boss_banner/goblin_boss_banner.qb", 3.8, -1.5, 0.2, 0.16, 140.0),
                p("stonehearth/entities/monsters/goblins/goblin_large_totem/goblin_large_totem.qb", -3.8, -1.5, -0.4, 0.15, 160.0),
                p("stonehearth/entities/monsters/goblins/goblin_barricade/goblin_barricade.qb", 0.0, 4.4, 0.0, 0.14, 130.0),
            ],
            Self::KoboldOutpost => vec![
                p("stonehearth/entities/monsters/orcs/orc_tent/orc_tent_1.qb", 0.0, 0.0, 0.4, 0.14, 260.0),
                p("stonehearth/entities/monsters/orcs/orc_boss_banner/orc_boss_banner.qb", 3.0, -1.6, 0.0, 0.14, 150.0),
                p("stonehearth/entities/monsters/goblins/goblin_barricade/goblin_barricade.qb", -3.2, 2.8, 0.6, 0.13, 130.0),
                p("stonehearth/entities/monsters/goblins/goblin_barricade/goblin_barricade.qb", 3.2, 2.8, -0.6, 0.13, 130.0),
            ],
            Self::OrcWarchiefFortress => vec![
                p("stonehearth/entities/monsters/orcs/medium_orc_hut/medium_orc_hut_1.qb", 0.0, 0.0, 0.0, 0.16, 380.0),
                p("stonehearth/entities/monsters/orcs/orc_hut/orc_hut_1.qb", -5.0, 2.4, 0.9, 0.14, 260.0),
                p("stonehearth/entities/monsters/orcs/orc_boss_banner/orc_boss_banner.qb", 4.2, -1.8, -0.3, 0.16, 160.0),
                p("stonehearth/entities/corruption/orc_titan_gong/orc_titan_gong.qb", 0.0, 4.6, 0.0, 0.15, 220.0),
            ],
            Self::UndeadCrypt | Self::Wild(_) | Self::Ruin(_) => Vec::new(),
            Self::ForestWildsLair => vec![
                p("stonehearth/entities/monsters/evil/loot_chest_fake/loot_chest_fake.qb", 0.0, 0.0, 0.4, 0.13, 200.0),
                p("stonehearth/entities/monsters/goblins/goblin_large_totem/goblin_large_totem.qb", -2.8, -2.0, 0.0, 0.12, 160.0),
            ],
            Self::TitanRift => vec![
                p("stonehearth/entities/decoration/firepit_titan/firepit_titan.qb", 0.0, 0.0, 0.0, 0.1, 100.0),
            ],
        }
    }

    // 该营地的初始驻防部队与 Boss 编成（涵盖驯狼师/忍贼/掌旗官/战象/兽人骑士与牧师/巨型骷髅/腐化军团）
    pub fn initial_garrison(self) -> Vec<(MonsterKind, Option<&'static str>)> {
        match self {
            Self::GoblinRaidCamp => vec![
                (MonsterKind::GoblinChieftain, Some("哥布林酋长·格鲁克")),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::GoblinThief, None),
                (MonsterKind::Wolf, None),
            ],
            //前锋营地由战役根据驻地部件和编队生成。
            Self::GoblinWolfOutpost | Self::Khan(_) => Vec::new(),
            Self::OgoInvasionCamp => vec![
                (MonsterKind::OgoSkullbonker, Some("食人魔督军·奥戈·碎颅者")),
                (MonsterKind::Mountain, Some("奥戈战兽·山岳")),
                (MonsterKind::GoblinBannerman, Some("奥戈掌旗官")),
                (MonsterKind::GoblinWarMammoth, None),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::Wolf, None),
            ],
            Self::KoboldOutpost => vec![
                (MonsterKind::KoboldArcher, Some("红窑狗头人神射手")),
                (MonsterKind::KoboldArcher, None),
                (MonsterKind::KoboldWolf, None),
                (MonsterKind::KoboldWolf, None),
                (MonsterKind::OrcFootman, None),
                (MonsterKind::OrcThief, None),
            ],
            Self::OrcWarchiefFortress => vec![
                (MonsterKind::OrcWarchief, Some("老可汗兽人战酋")),
                (MonsterKind::OgreDestroyer, Some("攻城巨魔")),
                (MonsterKind::OrcKnight, Some("老可汗重盾卫士")),
                (MonsterKind::OrcCleric, Some("老可汗战地祭司")),
                (MonsterKind::OrcFootman, None),
                (MonsterKind::KoboldArcher, None),
            ],
            Self::UndeadCrypt | Self::Wild(_) | Self::Ruin(_) => Vec::new(),
            Self::ForestWildsLair => vec![
                (MonsterKind::Ent, Some("远古巨树精")),
                (MonsterKind::EntlingMage, None),
                (MonsterKind::StoneGolem, None),
                (MonsterKind::LittleStoneGolem, None),
                (MonsterKind::AlligatorBonehide, None),
                (MonsterKind::MimicChest, None),
            ],
            Self::TitanRift => vec![
                (MonsterKind::CorruptHearthling, None), (MonsterKind::CorruptHearthling, None),
                (MonsterKind::CorruptHearthling, None), (MonsterKind::CorruptHearthling, None),
                (MonsterKind::CorruptWolf, None),
            ],
        }
    }

    pub fn raid_unit(self) -> MonsterKind {
        match self {
            Self::GoblinRaidCamp => MonsterKind::GoblinRaider,
            Self::GoblinWolfOutpost => MonsterKind::Wolf,
            Self::Khan(_) => unreachable!("老可汗的队伍由各级生成器派出"),
            Self::OgoInvasionCamp => MonsterKind::GoblinBannerman,
            Self::KoboldOutpost => MonsterKind::KoboldArcher,
            Self::OrcWarchiefFortress => MonsterKind::OrcFootman,
            Self::UndeadCrypt => MonsterKind::Skeleton,
            Self::Wild(_) => unreachable!("野外营地由所属事件出兵"),
            Self::ForestWildsLair => MonsterKind::Entling,
            Self::TitanRift => MonsterKind::CorruptBeetle,
            Self::Ruin(_) => unreachable!("遗迹不会派兵"),
        }
    }
}

// 地图上的活跃实体敌方营地
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnemyCamp {
    pub id: u32,
    pub owner: u8,
    pub kind: CampKind,
    pub name: String,
    pub center: [f32; 3],
    pub props: Vec<CampProp>,
    pub raid_timer: f32,
    pub raid_interval: f32,
    pub(crate) crypt: Option<crate::campaigns_crypt::Crypt>,
    pub peaceful_truce: bool,
    pub reward_gold: u32,
    //每座据点单独维护货位，避免多支前锋共用同一片堆场。
    pub(crate) stores: Vec<glam::IVec3>,
    //营地保管实物，失窃时的品质、署名和开封状态随物品一起归还。
    #[serde(default)]
    pub stolen_loot: Vec<crate::storage::CarriedItem>,
}

impl EnemyCamp {
    // 统计尚未被摧毁的营地建筑构件数量
    pub fn alive_props(&self) -> usize {
        self.props.iter().filter(|p| p.hp > 0.0).count()
    }

    //按构件的固定高度或当前地表计算世界坐标。
    pub fn prop_world_pos(&self, terrain: &crate::VoxelWorld, prop_idx: usize) -> glam::Vec3 {
        let base = glam::Vec3::from_array(self.center);
        let Some(prop) = self.props.get(prop_idx) else {
            return base;
        };
        if self.has_layout() {
            return base + glam::Vec3::from_array(prop.offset);
        }
        let wx = base.x + prop.offset[0];
        let wz = base.z + prop.offset[2];
        let wy = terrain
            .surface_y(wx.floor() as i32, wz.floor() as i32)
            .map(|y| (y + 1) as f32)
            .unwrap_or(base.y);
        glam::Vec3::new(wx, wy, wz)
    }
}

// 原版开局建城旗帜祝福（town_progression）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TownBannerBuff {
    #[default]
    None,
    Vitality,
    Strength,
    Cunning,
}

impl TownBannerBuff {
    //预览和正式落营按开局选项的顺序选择旗帜。
    pub fn from_style(style: u8) -> Self {
        match style {
            0 => Self::None,
            1 => Self::Strength,
            2 => Self::Cunning,
            _ => Self::Vitality,
        }
    }

    //显示城镇当前享有的旗帜祝福。
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "尚未选定",
            Self::Vitality => "活力之旗（农林生长 ×1.33 · 植物魅力 ×2）",
            Self::Strength => "力量之旗（采矿时有机会使产物翻倍）",
            Self::Cunning => "巧思之旗（商队资金货量 ×2 · 售价 ×1.5 · 道路加成 ×3）",
        }
    }
}

// 哥布林战争三幕主线进度
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GoblinWarStage {
    #[default]
    NotStarted,
    RaidCampActive,
    ForwardScoutsPending,
    ForwardScoutsActive,
    OgoPending,
    OgoInvasionActive,
    Completed,
}

// 老可汗兽人战争进度
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum OrcWarStage {
    #[default]
    NotStarted,
    Invitation,
    WaitingForGong(Tier),
    Assembling(Tier),
    Challenge(Tier),
    Debrief(Tier),
    WarchiefPending,
    Completed,
}

// 琥珀石兔人族支线进度
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum AmberstoneStage {
    #[default]
    NotStarted,
    Waiting,
    WaitingForDawn,
    Pursuit,
    Charging,
    HoodedVisitorSent,
    EnvoyRequestSent,
    AwaitingDispatch,
    FinalTrialSent,
    Housing,
}

//腐化泰坦风暴的战役阶段。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum TitanGaryStage {
    #[default]
    Locked,
    GongReady,
    Active,
    Defeated,
}

//每个城镇单独推进剧情、事件冷却和来访者，离线存档与联机快照都随城镇保存。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct TownCampaign {
    pub(crate) settled_day: u32,
    pub(crate) suspended_at: Option<f32>,
    pub(crate) gm: crate::gm::GmGraphRunner,
    pub(crate) rule_progress: std::collections::HashMap<String, u32>,
    pub titan: crate::campaigns_titan::TownTitan,
    pub goblin_war: GoblinWarStage,
    pub(crate) tribute: crate::campaigns_tribute::Tribute,
    pub orc_war: OrcWarStage,
    pub(crate) khan: crate::campaigns_orcs::Progress,
    pub amberstone: AmberstoneStage,
    pub amberstone_progress: crate::campaigns_quests::amberstone::Progress,
    pub visits: crate::campaigns_visitors::Visits,
    pub(crate) wild: crate::campaigns_wild::State,
    pub last_story_offer_day: u32,
    pub camps_cleared: u32,
    pub bosses_defeated: u32,
    pub rabbit_residents_settled: bool,
}

//风暴和战场实体属于同一片地图，任务与庆典则明确记录所属城镇。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CampaignState {
    pub titan: crate::campaigns_titan::TitanCrisis,
    pub(crate) raiders: Vec<crate::campaigns_raids::Raid>,
    //已选出编队、仍在城外找入口的袭击，存档时保留出发顺序。
    #[serde(default)]
    pub(crate) raid_searches: std::collections::VecDeque<crate::campaigns_raids::PendingRaid>,
    //清场后的石棺、墓碑和围栏可以继续拆除，不再计作活跃据点。
    pub(crate) crypt_ruins: Vec<EnemyCamp>,
    //活跃任务包含收集、交付、营地讨伐、外派和城镇晋升试炼。
    #[serde(default)]
    pub active_quests: Vec<crate::quests::ActiveQuest>,
    //晋升时保留原建筑，庆典轨道运行到换装时间才切换外观。
    pub ceremonies: Vec<crate::campaigns_town::TownCeremony>,
    //战役结束时全城获得的持续加成。
    #[serde(default)]
    pub town_attack_bonus: f32,
    #[serde(default)]
    pub town_hp_bonus: f32,
    #[serde(default)]
    pub town_work_bonus: f32,
    #[serde(default)]
    pub town_morale_bonus: i32,
}

impl CampaignState {
    //城镇战斗加成来自实际获得的祝福，泰坦胜利单独结算心情。
    pub fn attack_mult(&self) -> f32 {
        1.0 + self.town_attack_bonus
    }

    pub fn move_speed_mult(&self) -> f32 {
        1.0
    }

}

//旗帜加成按所属城镇计算。
impl crate::town::TownState {
    //巧思之旗把道路移速增益从两成提高到六成。
    pub fn road_speed_bonus_mult(&self) -> f32 {
        if self.has_banner(TownBannerBuff::Cunning) { 3.0 } else { 1.0 }
    }

    //活力之旗将作物和树木生长时间缩短四分之一。
    pub fn crop_growth_mult(&self) -> f32 {
        if self.has_banner(TownBannerBuff::Vitality) { 1.0 / 0.75 } else { 1.0 }
    }

    //活力之旗使植物美观度翻倍。
    pub fn plant_appeal_mult(&self) -> f32 {
        if self.has_banner(TownBannerBuff::Vitality) { 2.0 } else { 1.0 }
    }

}

impl CampaignState {
    pub fn work_speed_mult(&self) -> f32 {
        1.0 + self.town_work_bonus
    }

    //全镇士气只计算已经生效的城镇奖励。
    pub fn morale_bonus(&self) -> i32 { self.town_morale_bonus }
}
