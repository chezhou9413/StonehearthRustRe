use sh_assets::i18n as lang;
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

//敌方实体营地类型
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
    //创造栏直接摆放的单座营地建筑：不派兵、不参与剧情，只作为可选中、可拆除的敌对建筑摆件。
    PlacedScenery,
}

impl CampKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::GoblinRaidCamp => lang::tr("sim.campaigns.sheik_goblin_plundered_camp"),
            Self::GoblinWolfOutpost => lang::tr("sim.campaigns.goblin_forward_wolf_cage_outpost"),
            Self::OgoInvasionCamp => lang::tr("sim.campaigns.front_barracks_ogo_army"),
            Self::KoboldOutpost => lang::tr("sim.campaigns.red_kiln_doghead_remote_post"),
            Self::OrcWarchiefFortress => lang::tr("sim.campaigns.old_khan_orc_fortress"),
            Self::Khan(_) => lang::tr("sim.campaigns.old_khan_challenge_camp"),
            Self::UndeadCrypt => lang::tr("sim.campaigns.tomb_dead_wilderness"),
            Self::Wild(kind) => kind.label(),
            Self::ForestWildsLair => lang::tr("sim.campaigns.ancient_forest_lair"),
            Self::TitanRift => lang::tr("sim.campaigns.corrupted_portal_campfire"),
            Self::Ruin(_) => lang::tr("sim.campaigns.ruins"),
            Self::PlacedScenery => "营地建筑",
        }
    }

    //生成该营地的 .qb 实体建筑群布局（核心建筑耐久高于外围栅栏与墓碑）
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
            Self::GoblinWolfOutpost | Self::Khan(_) | Self::UndeadCrypt | Self::Wild(_) | Self::Ruin(_) | Self::PlacedScenery => Vec::new(),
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
                (MonsterKind::GoblinChieftain, Some("i18n(sim.campaigns.gruk_goblin_chieftain)")),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::GoblinThief, None),
                (MonsterKind::Wolf, None),
            ],
            //前锋营地由战役根据驻地部件和编队生成。
            Self::GoblinWolfOutpost | Self::Khan(_) | Self::UndeadCrypt | Self::Wild(_) | Self::Ruin(_) | Self::PlacedScenery => Vec::new(),
            Self::OgoInvasionCamp => vec![
                (MonsterKind::OgoSkullbonker, Some("i18n(sim.campaigns.governor_ogre_ogo_cracker)")),
                (MonsterKind::Mountain, Some("i18n(sim.campaigns.mountain_ogo_war_beast)")),
                (MonsterKind::GoblinBannerman, Some("i18n(sim.campaigns.ogo_s_flag)")),
                (MonsterKind::GoblinWarMammoth, None),
                (MonsterKind::GoblinRaider, None),
                (MonsterKind::Wolf, None),
            ],
            Self::KoboldOutpost => vec![
                (MonsterKind::KoboldArcher, Some("i18n(sim.campaigns.red_dragon_head_shooter)")),
                (MonsterKind::KoboldArcher, None),
                (MonsterKind::KoboldWolf, None),
                (MonsterKind::KoboldWolf, None),
                (MonsterKind::OrcFootman, None),
                (MonsterKind::OrcThief, None),
            ],
            Self::OrcWarchiefFortress => vec![
                (MonsterKind::OrcWarchief, Some("i18n(sim.campaigns.old_khan_orc_warchief)")),
                (MonsterKind::OgreDestroyer, Some("i18n(sim.campaigns.attacking_city_giants)")),
                (MonsterKind::OrcKnight, Some("i18n(sim.campaigns.old_khan_s_shield_guard)")),
                (MonsterKind::OrcCleric, Some("i18n(sim.campaigns.old_khan_field_priest)")),
                (MonsterKind::OrcFootman, None),
                (MonsterKind::KoboldArcher, None),
            ],
            Self::ForestWildsLair => vec![
                (MonsterKind::Ent, Some("i18n(sim.campaigns.ancient_ent)")),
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
            Self::Khan(_) => unreachable!("{}", lang::tr("sim.campaigns.old_khan_s_team_sent")),
            Self::OgoInvasionCamp => MonsterKind::GoblinBannerman,
            Self::KoboldOutpost => MonsterKind::KoboldArcher,
            Self::OrcWarchiefFortress => MonsterKind::OrcFootman,
            Self::UndeadCrypt => MonsterKind::Skeleton,
            Self::Wild(_) => unreachable!("{}", lang::tr("sim.campaigns.field_camp_being_used_incident")),
            Self::ForestWildsLair => MonsterKind::Entling,
            Self::TitanRift => MonsterKind::CorruptBeetle,
            Self::Ruin(_) => unreachable!("{}", lang::tr("sim.campaigns.monuments_don_t_send_troops")),
            Self::PlacedScenery => unreachable!("{}", lang::tr("sim.campaigns.monuments_don_t_send_troops")),
        }
    }
}

//敌方堆场只登记货位和地面实物编号，拾取后原格可以继续使用。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct CampSlot {
    pub cell: glam::IVec3,
    pub item: Option<u32>,
}

//地图上的活跃敌方营地。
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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) store_slots: Vec<CampSlot>,
    //没有堆场的据点单独保管带回的物品。
    #[serde(default)]
    pub stolen_loot: Vec<crate::storage::CarriedItem>,
}

impl EnemyCamp {
    //按布局顺序寻找空位，散放在火塘旁的木料不占堆场。
    pub(crate) fn free_stores(&self) -> impl Iterator<Item = &CampSlot> {
        self.store_slots.iter().filter(|s| s.item.is_none())
    }

    //实体堆场满载或拆除后不能再上缴赃物，无堆场的特殊据点独立保管。
    pub(crate) fn can_receive_loot(&self) -> bool {
        match self.kind {
            CampKind::TitanRift | CampKind::ForestWildsLair | CampKind::UndeadCrypt => self.stolen_loot.len() < 32,
            _ => self.free_stores().next().is_some(),
        }
    }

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

//开局建城旗帜祝福（town_progression）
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
            Self::None => lang::tr("sim.campaigns.selected"),
            Self::Vitality => lang::tr("sim.campaigns.banner_vitality_crop_tree_growth"),
            Self::Strength => lang::tr("sim.campaigns.banner_strength_chance_double_mining"),
            Self::Cunning => lang::tr("sim.campaigns.banner_cunning_caravan_stock_gold"),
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
    //外派居民只保存在目标地图，战役快照和联机同步同时携带队伍与调度进度。
    pub(crate) expeditions: ironvoxel::WorldManager<ironvoxel::ecs::Dense<crate::Citizen>>,
    #[serde(default)]
    pub quest_storage: std::collections::BTreeMap<u32, crate::quests::QuestStorage>,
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
    //每个外派任务恰好持有一张地图，同一居民不能同时出现在城内与城外。
    pub(crate) fn valid_expeditions(&self, residents: &[crate::Citizen], links: &[crate::mod_maps::Link]) -> bool {
        use std::collections::HashSet;
        let mut people: HashSet<_> = residents.iter().map(|c| c.id).collect();
        let mut used = HashSet::new();
        for quest in &self.active_quests {
            let crate::QuestObjective::DispatchTimer { map, .. } = quest.objective else { continue };
            let Some(crew) = self.expeditions.get(map) else { return false };
            if map.0 != u64::from(quest.id) + 1 || !used.insert(map) || crew.is_empty()
                || crew.iter().any(|c| c.owner != quest.owner || !people.insert(c.id)) {
                return false;
            }
        }
        let mut entries = HashSet::new();
        for link in links {
            let Some(crew) = self.expeditions.get(link.map) else { return false };
            if !entries.insert((link.owner, &link.action)) || !used.insert(link.map)
                || crew.is_empty() || crate::mod_maps::map_id(crew[0].id) != link.map
                || crew.iter().any(|c| c.owner != link.owner || !people.insert(c.id)) {
                return false;
            }
        }
        used.len() == self.expeditions.iter().len()
    }

    //按队主的在线状态统计正在模拟和暂停的外派人数。
    pub fn expedition_counts(&self, players: &[crate::multiplayer::ConnectedPlayer]) -> (usize, usize, usize) {
        let mut active = 0;
        let mut sleeping = 0;
        for (_, crew) in self.expeditions.iter() {
            if crew.first().is_some_and(|c| players.iter().any(|p| p.player_id == c.owner && p.online)) {
                active += crew.len();
            } else {
                sleeping += crew.len();
            }
        }
        (self.expeditions.iter().len(), active, sleeping)
    }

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
