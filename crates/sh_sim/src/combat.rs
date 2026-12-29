use sh_assets::i18n::{self as lang, ExpectText as _};
use std::collections::{BTreeMap, VecDeque};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};


mod attributes;
pub(crate) use attributes::EnemyStats;
pub(crate) mod defense;

//战斗小队按红、蓝、绿、紫的顺序编号。
pub const PARTY_COUNT: usize = 4;

pub const PARTY_NAMES: [&str; PARTY_COUNT] = ["sim.combat.red_party", "sim.combat.blue_party", "sim.combat.green_party", "sim.combat.purple_party"];

pub const PARTY_COLORS: [[u8; 3]; PARTY_COUNT] = [
    [220, 68, 62],
    [64, 148, 232],
    [76, 196, 94],
    [176, 96, 224],
];

//单兵和小队共用的战术指令。
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum PartyOrder {
    #[default]
    None,
    Defend([f32; 3]),
    Attack([f32; 3]),
    Move([f32; 3]),
    Patrol([f32; 3]),
    //构件按营地编号和固定序号锁定，整营清剿不限定构件。
    Siege { camp: u32, part: Option<usize>, position: [f32; 3] },
    //点名猎物沿用目标编号，位置只在猎物可见时更新。
    Hunt([f32; 3]),
}

impl PartyOrder {
    //名册和战术面板共用命令名称。
    pub fn label(self) -> &'static str {
        match self {
            Self::None => lang::tr("sim.combat.stand_patrols"),
            Self::Defend(_) => lang::tr("sim.combat.flags_stationed_block_ropes"),
            Self::Attack(_) => lang::tr("sim.combat.attacking_flag_disposal_enemy"),
            Self::Move(_) => lang::tr("sim.combat.gathering_marches_overlooking_path"),
            Self::Patrol(_) => lang::tr("sim.combat.targeted_patrol"),
            Self::Siege { part: Some(_), .. } => lang::tr("sim.combat.attacks_buildings"),
            Self::Siege { part: None, .. } => lang::tr("sim.combat.clear_camp"),
            Self::Hunt(_) => lang::tr("sim.combat.hunt_target"),
        }
    }

    //固定旗帜取落点，跟随命令取目标位置。
    pub fn target_pos(self) -> Option<Vec3> {
        match self {
            Self::None => None,
            Self::Defend(p) | Self::Attack(p) | Self::Move(p) | Self::Patrol(p) | Self::Hunt(p) | Self::Siege { position: p, .. } => {
                Some(Vec3::from_array(p))
            }
        }
    }
}

//旗帜保存全队的共同目标，名册只保留还在执行该命令的成员及其落点。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatParty {
    pub index: u8,
    pub name: String,
    pub color_rgb: [u8; 3],
    pub order: PartyOrder,
    pub target_id: Option<u32>,
    pub patrol_leader: Option<u32>,
    pub(crate) destinations: BTreeMap<u32, Vec3>,
}

impl CombatParty {
    //区分点名集火和沿途迎敌的地面命令。
    pub fn order_label(&self) -> &'static str {
        if self.attack_target().is_some() { lang::tr("sim.combat.lock_attack") } else { self.order.label() }
    }

    //点名攻击跟随敌人，地面命令和护卫才显示队旗。
    pub fn attack_target(&self) -> Option<u32> {
        self.target_id.filter(|_| matches!(self.order, PartyOrder::Attack(_)))
    }

    //点名时让出敌人身上的拾取区域。
    pub fn banner_position(&self) -> Option<Vec3> {
        self.order.target_pos().filter(|_| self.attack_target().is_none()
            && !matches!(self.order, PartyOrder::Siege { .. } | PartyOrder::Hunt(_)))
    }

    //界面按实际仍在执行指令的人数显示队令进度。
    pub fn pending_count(&self) -> usize { self.destinations.len() }

    //按居民编号判断其是否仍受当前旗帜调度。
    pub fn has_order_for(&self, id: u32) -> bool { self.destinations.contains_key(&id) }

    //最后一人完成或离队时撤销公共旗帜。
    pub(crate) fn release_member(&mut self, id: u32) {
        if self.destinations.remove(&id).is_some() && self.destinations.is_empty() {
            self.clear_order();
        }
    }

    //撤旗时同时结束跟随目标和所有成员的行军。
    pub(crate) fn clear_order(&mut self) {
        self.order = PartyOrder::None;
        self.target_id = None;
        self.destinations.clear();
    }

    //新城镇的四支小队均从自由值勤开始。
    pub fn default_parties() -> [Self; PARTY_COUNT] {
        std::array::from_fn(|i| Self {
            index: i as u8,
            name: lang::tr(PARTY_NAMES[i]).to_string(),
            color_rgb: PARTY_COLORS[i],
            order: PartyOrder::None,
            target_id: None,
            patrol_leader: None,
            destinations: BTreeMap::new(),
        })
    }
}

//装备槽位编号同时用于存档和职业配装索引。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum GearSlot {
    MainHand = 0,
    Torso = 1,
    Helmet = 2,
    LeftArm = 3,
    Accessory = 4,
    Cape = 5,
    Tools = 6,
    Backpack = 7,
    BeeHat = 8,
    Pavise = 9,
    Boots = 10,
    Mask = 11,
    RightArm = 12,
}

impl GearSlot {
    pub const COUNT: usize = 13;

    //各槽位在装备掩码中沿用存档编号。
    pub const fn bit(self) -> u16 { 1 << self as u8 }

    pub const ALL: [Self; Self::COUNT] = [
        Self::MainHand, Self::Torso, Self::Helmet, Self::LeftArm, Self::Accessory, Self::Cape,
        Self::Tools, Self::Backpack, Self::BeeHat, Self::Pavise, Self::Boots, Self::Mask, Self::RightArm,
    ];

    //未知槽位不参与自动换装，避免将职业能力误作上衣。
    pub(crate) fn recognize(slot: &str) -> Option<Self> {
        match slot.to_ascii_lowercase().as_str() {
            "mainhand" | "weapon" => Some(Self::MainHand),
            "helmet" | "head" | "hat" => Some(Self::Helmet),
            "leftarm" | "shield" | "offhand" => Some(Self::LeftArm),
            "accessory" | "ring" | "circlet" | "quiver_arrows" | "quiver_bolts" => Some(Self::Accessory),
            "cape" => Some(Self::Cape),
            "tools" => Some(Self::Tools),
            "backpack" => Some(Self::Backpack),
            "beekeeping_hat" => Some(Self::BeeHat),
            "pavise_shield" => Some(Self::Pavise),
            "boots" => Some(Self::Boots),
            "mask" => Some(Self::Mask),
            "rightarm" => Some(Self::RightArm),
            "torso" | "armor" => Some(Self::Torso),
            _ => None,
        }
    }

    //预设随身装备默认穿在躯干。
    pub fn from_vanilla_slot(slot: &str) -> Self {
        Self::recognize(slot).unwrap_or(Self::Torso)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::MainHand => lang::tr("sim.combat.main_hand"),
            Self::Torso => lang::tr("sim.combat.torso"),
            Self::Helmet => lang::tr("sim.combat.head"),
            Self::LeftArm => lang::tr("sim.combat.off_hand"),
            Self::Accessory => lang::tr("sim.combat.accessories"),
            Self::Cape => lang::tr("sim.combat.cape"),
            Self::Tools => lang::tr("sim.combat.gear_tools"),
            Self::Backpack => lang::tr("sim.combat.gear_backpack"),
            Self::BeeHat => lang::tr("sim.combat.gear_beekeeping_hat"),
            Self::Pavise => lang::tr("sim.combat.gear_pavise_shield"),
            Self::Boots => lang::tr("sim.combat.gear_boots"),
            Self::Mask => lang::tr("sim.combat.gear_mask"),
            Self::RightArm => lang::tr("sim.combat.gear_rightarm"),
        }
    }
}

//槽位记录穿戴物、品质与玩家选择的附加能力，换装时随物品一并替换。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GearSlotItem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub affixes: Option<Box<crate::affix::Stats>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_id: Option<std::num::NonZeroU32>,
    pub resource: crate::ResourceId,
    pub arrow_mode: Option<sh_assets::vanilla::jobs::ArrowMode>,
    pub uri: String,
    pub key: String,
    pub name: String,
    pub equipped_qb: String,
    pub ilevel: f32,
    pub bonuses: sh_assets::vanilla::items::GearBonuses,
    pub blocks_offhand: bool,
    pub blocks_helmet: bool,
    pub(crate) pulse_remaining: Option<f32>,
    pub atk: f32,
    pub def: f32,
    pub range: f32,
    pub is_ranged: bool,
    pub quality: crate::storage::ItemQuality,
    pub maker: Option<u32>,
}

impl GearSlotItem {
    //随身装备和仓库领用的同一件物品使用相同的战力与挂点。
    pub(crate) fn from_resource(def: &sh_assets::defs::ResourceDef, quality: crate::storage::ItemQuality, maker: Option<u32>) -> Self {
        let eq = def.meta.equipment.as_ref().expect_text("sim.combat.equipment_definition_verified_loading");
        Self {
            resource: def.id, arrow_mode: None,
            uri: def.uri.clone(), key: def.key.clone(), name: def.display_name.clone(),
            equipped_qb: eq.equipped_qb.clone(),
            ilevel: eq.ilevel, bonuses: eq.bonuses, blocks_offhand: eq.blocks_offhand,
            blocks_helmet: eq.blocks_helmet,
            pulse_remaining: eq.recovery.map(|r| if r.immediate { 0.0 }
                else { r.minutes * crate::calendar::SIM_SECONDS_PER_HOUR / 60.0 }),
            atk: eq.base_damage, def: eq.base_armor, range: eq.range, is_ranged: eq.projectile.is_some(),
            quality, maker, component_id: None, affixes: None,
        }
    }
}

//快照只传到最后一个已占用的槽位，普通居民无需为整套扩展装备传空值。
fn write_slots<T: Serialize, S: serde::Serializer>(slots: &[Option<T>; GearSlot::COUNT], out: S) -> Result<S::Ok, S::Error> {
    let len = slots.iter().rposition(Option::is_some).map_or(0, |i| i + 1);
    slots[..len].serialize(out)
}

//槽号与装备类别一一对应，拒绝当前协议以外的槽号。
fn read_slots<'de, T: Deserialize<'de>, D: serde::Deserializer<'de>>(input: D) -> Result<[Option<T>; GearSlot::COUNT], D::Error> {
    let slots = Vec::<Option<T>>::deserialize(input)?;
    if slots.len() > GearSlot::COUNT {
        return Err(serde::de::Error::invalid_length(slots.len(), &"装备槽位数量超限"));
    }
    let mut slots = slots.into_iter();
    Ok(std::array::from_fn(|_| slots.next().flatten()))
}

//居民各部位的装备和攻防合计。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EquippedGear {
    #[serde(default, skip_serializing_if = "crate::affix::Stats::empty")]
    pub affixes: crate::affix::Stats,
    #[serde(skip)]
    pub(crate) stat_cache: crate::affix::Cache,
    pub preference: u8,
    //盾牌留在装备栏，部署状态只在交战中生效。
    #[serde(default)]
    pub deployed: bool,
    //按槽位指定款式，同款仍自动换用品质更高的实物。
    #[serde(default, serialize_with = "write_slots", deserialize_with = "read_slots")]
    pub selected: [Option<crate::ResourceId>; GearSlot::COUNT],
    //离职时归还实际领用的那一档品质。
    #[serde(default)]
    pub promotion_tool_quality: crate::storage::ItemQuality,
    pub promotion_tool_maker: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub promotion_component: Option<std::num::NonZeroU32>,
    pub bonuses: sh_assets::vanilla::items::GearBonuses,
    pub(crate) has_recovery: bool,
    pub weapon_name: Option<String>,
    pub weapon_atk: f32,
    pub armor_name: Option<String>,
    pub armor_def: f32,
    pub shield_name: Option<String>,
    pub shield_def: f32,
    #[serde(default, serialize_with = "write_slots", deserialize_with = "read_slots")]
    pub slots: [Option<GearSlotItem>; GearSlot::COUNT],
}

impl EquippedGear {
    //仅主手的关联物品可以占用副手。
    pub fn offhand_locked(&self) -> bool {
        self.slot(GearSlot::MainHand).is_some_and(|item| item.blocks_offhand)
    }

    //连帽服的占位件会挡住职业头盔和可领取的帽饰。
    pub fn helmet_locked(&self) -> bool {
        self.slot(GearSlot::Torso).is_some_and(|item| item.blocks_helmet)
    }

    //换装时汇总属性，移动、治疗和状态栏无需重复读取物品定义。
    pub fn sync_summary(&mut self) {
        self.bonuses = Default::default();
        self.affixes = Default::default();
        self.has_recovery = false;
        for item in self.slots.iter().flatten() {
            self.bonuses.combine(item.bonuses);
            if let Some(stats) = &item.affixes { self.affixes.add(stats); }
            self.has_recovery |= item.pulse_remaining.is_some();
        }
        if let Some(w) = &self.slots[GearSlot::MainHand as usize] {
            self.weapon_name = Some(w.name.clone());
            self.weapon_atk = w.atk;
        } else {
            self.weapon_name = None;
            self.weapon_atk = 0.0;
        }
        let torso = self.slots[GearSlot::Torso as usize].as_ref();
        let helm = self.slots[GearSlot::Helmet as usize].as_ref();
        if self.slot(GearSlot::Pavise).is_none() { self.deployed = false; }
        self.armor_name = torso.or(helm).map(|x| x.name.clone());
        self.armor_def = GearSlot::ALL.into_iter().filter(|slot| !matches!(slot, GearSlot::MainHand | GearSlot::LeftArm))
            .filter_map(|slot| self.slot(slot)).map(|item| item.def).sum();
        if let Some(s) = &self.slots[GearSlot::LeftArm as usize] {
            self.shield_name = Some(s.name.clone());
            self.shield_def = s.def;
        } else {
            self.shield_name = None;
            self.shield_def = 0.0;
        }
    }

    pub fn slot(&self, slot: GearSlot) -> Option<&GearSlotItem> {
        self.slots[slot as usize].as_ref()
    }

    pub fn equip_slot(&mut self, slot: GearSlot, item: GearSlotItem) -> Option<GearSlotItem> {
        let old = self.slots[slot as usize].replace(item);
        self.sync_summary();
        old
    }
}

//敌对单位和战役首领的种类。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum MonsterKind {
    // 哥布林战争线（goblin_war）
    GoblinRaider,
    GoblinThief,
    GoblinChieftain,
    GoblinWolfTrainer,
    GoblinNinjaThief,
    GoblinBannerman,
    GoblinWarMammoth,
    Wolf,
    GoblinWolf,
    GoblinWorker,
    GoblinGuard,
    GoblinMarauder,
    OgoSkullbonker,
    Mountain,
    // 老可汗兽人战争线（orc_war）
    OrcBrute,
    OrcFootman,
    OrcWorker,
    OrcKnight,
    OrcCleric,
    OrcThief,
    OrcWarchief,
    KoboldArcher,
    KoboldThief,
    KoboldWolf,
    OgreDestroyer,
    OgreTank,
    // 亡灵与墓穴线（ambient_threats -> undead）
    Skeleton,
    SkeletonGiant,
    Zombie,
    WolfSkeleton,
    Wight,
    Necromancer,
    // 野外自然威胁线（ambient_threats -> forest/avian/wilds）
    Entling,
    Ent,
    EntlingMage,
    StoneGolem,
    LittleStoneGolem,
    Alligator,
    AlligatorBonehide,
    Boar,
    Jacko,
    Ostrich,
    DuckDuck,
    Cougar,
    Zilla,
    MimicChest,
    // 终局腐化泰坦与腐化军团（titan_gary / corruption）
    CorruptWolf,
    CorruptZilla,
    CorruptHearthling,
    CorruptBeetle,
    TitanGary,
    BuildingTentacle,
    SnaringTentacle,
}

impl MonsterKind {
    //创造物品栏的怪物分类按这个全量列表遍历，序号和刷怪指令一一对应。
    pub const COUNT: usize = 53;
    pub const ALL: [Self; Self::COUNT] = [
        Self::GoblinRaider, Self::GoblinThief, Self::GoblinChieftain, Self::GoblinWolfTrainer,
        Self::GoblinNinjaThief, Self::GoblinBannerman, Self::GoblinWarMammoth, Self::Wolf,
        Self::GoblinWolf, Self::GoblinWorker, Self::GoblinGuard, Self::GoblinMarauder,
        Self::OgoSkullbonker, Self::Mountain, Self::OrcBrute, Self::OrcFootman,
        Self::OrcWorker, Self::OrcKnight, Self::OrcCleric, Self::OrcThief,
        Self::OrcWarchief, Self::KoboldArcher, Self::KoboldThief, Self::KoboldWolf,
        Self::OgreDestroyer, Self::OgreTank, Self::Skeleton, Self::SkeletonGiant,
        Self::Zombie, Self::WolfSkeleton, Self::Wight, Self::Necromancer,
        Self::Entling, Self::Ent, Self::EntlingMage, Self::StoneGolem,
        Self::LittleStoneGolem, Self::Alligator, Self::AlligatorBonehide, Self::Boar,
        Self::Jacko, Self::Ostrich, Self::DuckDuck, Self::Cougar, Self::Zilla,
        Self::MimicChest, Self::CorruptWolf, Self::CorruptZilla, Self::CorruptHearthling,
        Self::CorruptBeetle, Self::TitanGary, Self::BuildingTentacle, Self::SnaringTentacle,
    ];

    pub fn from_index(index: usize) -> Option<Self> {
        Self::ALL.get(index).copied()
    }

    //模组怪物沿用某个本体种类的行为规则，数值与外观由模组定义另行覆盖。
    pub fn from_mod_base(name: &str) -> Self {
        match name {
            "entling" => Self::Entling,
            "mimic_chest" | "loot_chest_fake" => Self::MimicChest,
            "boar" => Self::Boar,
            "cougar" => Self::Cougar,
            "zilla" => Self::Zilla,
            "alligator" => Self::Alligator,
            "alligator_bonehide" => Self::AlligatorBonehide,
            "wolf" | "bear" | "mire_hound" => Self::Wolf,
            "little_stone_golem" | "geode_imp" => Self::LittleStoneGolem,
            "stone_golem" | "basalt_warden" => Self::StoneGolem,
            "dragon" => Self::Zilla,
            "kobold_archer" => Self::KoboldArcher,
            "entling_mage" => Self::EntlingMage,
            _ => Self::Entling,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::GoblinRaider => lang::tr("sim.combat.goblin_raider"),
            Self::GoblinGuard => lang::tr("sim.combat.goblin_guard"),
            Self::GoblinMarauder => lang::tr("sim.combat.goblin_sapper"),
            Self::GoblinThief => lang::tr("sim.combat.goblin_thief"),
            Self::GoblinChieftain => lang::tr("sim.combat.goblin_chieftain"),
            Self::GoblinWolfTrainer => lang::tr("sim.combat.goblin_wolf_tamer"),
            Self::GoblinNinjaThief => lang::tr("sim.combat.night_coblin_ninja"),
            Self::GoblinBannerman => lang::tr("sim.combat.ogogoblin"),
            Self::GoblinWarMammoth => lang::tr("sim.combat.mammoth"),
            Self::Wolf => lang::tr("sim.combat.wild_wolf"),
            Self::GoblinWolf => lang::tr("sim.combat.goblin_wolf"),
            Self::GoblinWorker => lang::tr("sim.combat.goblin_worker"),
            Self::OgoSkullbonker => lang::tr("sim.combat.ogo_goblin_warlord"),
            Self::Mountain => lang::tr("sim.combat.ogre_mountain"),
            Self::OrcBrute => lang::tr("sim.combat.orc_brute"),
            Self::OrcFootman => lang::tr("sim.combat.orcs_reload_infantry"),
            Self::OrcWorker => lang::tr("sim.combat.orc_workers"),
            Self::OrcKnight => lang::tr("sim.combat.orc_shield_knight"),
            Self::OrcCleric => lang::tr("sim.combat.orc_field_priest"),
            Self::OrcThief => lang::tr("sim.combat.orcs_rob_thieves"),
            Self::OrcWarchief => lang::tr("sim.combat.old_khan_orc_warchief"),
            Self::KoboldArcher => lang::tr("sim.combat.kobold_archer"),
            Self::KoboldThief => lang::tr("sim.combat.kobold_thief"),
            Self::KoboldWolf => lang::tr("sim.combat.kobold_wolf"),
            Self::OgreDestroyer => lang::tr("sim.combat.ogre_destroyer"),
            Self::OgreTank => lang::tr("sim.combat.reload_ogre"),
            Self::Skeleton => lang::tr("sim.combat.skeleton"),
            Self::SkeletonGiant => lang::tr("sim.combat.giant_skeleton_general"),
            Self::Zombie => lang::tr("sim.combat.zombie"),
            Self::WolfSkeleton => lang::tr("sim.combat.wolf_skeleton"),
            Self::Wight => lang::tr("sim.combat.wight"),
            Self::Necromancer => lang::tr("sim.combat.necromancer"),
            Self::Entling => lang::tr("sim.combat.entling"),
            Self::Ent => lang::tr("sim.combat.ancient_ent"),
            Self::EntlingMage => lang::tr("sim.combat.entling_mage"),
            Self::StoneGolem => lang::tr("sim.combat.stone_golem"),
            Self::LittleStoneGolem => lang::tr("sim.combat.little_stone_puppet"),
            Self::Alligator => lang::tr("sim.combat.lizard_valanus"),
            Self::AlligatorBonehide => lang::tr("sim.combat.iguana"),
            Self::Boar => lang::tr("sim.combat.wild_boars"),
            Self::Jacko => lang::tr("sim.combat.darkwood_wolf"),
            Self::Ostrich => lang::tr("sim.combat.manic_ostrich"),
            Self::DuckDuck => lang::tr("sim.combat.ferocious_duck"),
            Self::Cougar => lang::tr("sim.combat.wild_cougar"),
            Self::Zilla => lang::tr("sim.combat.zilla"),
            Self::MimicChest => lang::tr("sim.combat.mimic_chest"),
            Self::CorruptWolf => lang::tr("sim.combat.corrupted_wolf"),
            Self::CorruptZilla => lang::tr("sim.combat.corrupt_zira_lizard"),
            Self::CorruptHearthling => lang::tr("sim.combat.corrupted_hearthling"),
            Self::CorruptBeetle => lang::tr("sim.combat.corrupt_vermin"),
            Self::TitanGary => lang::tr("sim.combat.corrupted_titan"),
            Self::BuildingTentacle => lang::tr("sim.combat.siege_tentacle"),
            Self::SnaringTentacle => lang::tr("sim.combat.twirling_tentacles"),
        }
    }

    pub fn i18n_key(self) -> &'static str {
        match self {
            Self::GoblinRaider => "monster.goblin_raider",
            Self::GoblinGuard => "monster.goblin_guard",
            Self::GoblinMarauder => "monster.goblin_marauder",
            Self::GoblinThief => "monster.goblin_thief",
            Self::GoblinChieftain => "monster.goblin_chieftain",
            Self::GoblinWolfTrainer => "monster.goblin_wolf_trainer",
            Self::GoblinNinjaThief => "monster.goblin_ninja_thief",
            Self::GoblinBannerman => "monster.goblin_bannerman",
            Self::GoblinWarMammoth => "monster.goblin_war_mammoth",
            Self::Wolf => "monster.wolf",
            Self::GoblinWolf => "monster.goblin_wolf",
            Self::GoblinWorker => "monster.goblin_worker",
            Self::OgoSkullbonker => "monster.ogo_skullbonker",
            Self::Mountain => "monster.mountain",
            Self::OrcBrute => "monster.orc_brute",
            Self::OrcFootman => "monster.orc_footman",
            Self::OrcWorker => "monster.orc_worker",
            Self::OrcKnight => "monster.orc_knight",
            Self::OrcCleric => "monster.orc_cleric",
            Self::OrcThief => "monster.orc_thief",
            Self::OrcWarchief => "monster.orc_warchief",
            Self::KoboldArcher => "monster.kobold_archer",
            Self::KoboldThief => "monster.kobold_thief",
            Self::KoboldWolf => "monster.kobold_wolf",
            Self::OgreDestroyer => "monster.ogre_destroyer",
            Self::OgreTank => "monster.ogre_tank",
            Self::Skeleton => "monster.skeleton",
            Self::SkeletonGiant => "monster.skeleton_giant",
            Self::Zombie => "monster.zombie",
            Self::WolfSkeleton => "monster.wolf_skeleton",
            Self::Wight => "monster.wight",
            Self::Necromancer => "monster.necromancer",
            Self::Entling => "monster.entling",
            Self::Ent => "monster.ent",
            Self::EntlingMage => "monster.entling_mage",
            Self::StoneGolem => "monster.stone_golem",
            Self::LittleStoneGolem => "monster.little_stone_golem",
            Self::Alligator => "monster.alligator",
            Self::AlligatorBonehide => "monster.alligator_bonehide",
            Self::Boar => "monster.boar",
            Self::Jacko => "monster.jacko",
            Self::Ostrich => "monster.ostrich",
            Self::DuckDuck => "monster.duckduck",
            Self::Cougar => "monster.cougar",
            Self::Zilla => "monster.zilla",
            Self::MimicChest => "monster.mimic_chest",
            Self::CorruptWolf => "monster.corrupt_wolf",
            Self::CorruptZilla => "monster.corrupt_zilla",
            Self::CorruptHearthling => "monster.corrupt_hearthling",
            Self::CorruptBeetle => "monster.corrupt_beetle",
            Self::TitanGary => "monster.titan_gary",
            Self::BuildingTentacle => "monster.building_tentacle",
            Self::SnaringTentacle => "monster.snaring_tentacle",
        }
    }

    pub fn localized_label(self) -> String {
        sh_assets::i18n::t_or(self.i18n_key(), self.label())
    }

    pub fn is_boss(self) -> bool {
        matches!(
            self,
            Self::GoblinChieftain
                | Self::OgoSkullbonker
                | Self::Mountain
                | Self::OrcWarchief
                | Self::Necromancer
                | Self::SkeletonGiant
                | Self::Ent
                | Self::CorruptZilla
                | Self::TitanGary
        )
    }

    //远程常规动作在出手帧生成独立的飞行实体。
    pub fn is_ranged(self) -> bool {
        matches!(
            self,
            Self::KoboldArcher | Self::KoboldThief | Self::CorruptHearthling
                | Self::TitanGary
        )
    }

    //触手留在出生点，由泰坦事件控制攻击和放人。
    pub fn is_tentacle(self) -> bool {
        matches!(self, Self::BuildingTentacle | Self::SnaringTentacle)
    }

    //风暴所属单位共用结界伤害、营地警戒和战后清场规则。
    pub fn is_titan_minion(self) -> bool {
        self.is_tentacle() || matches!(self, Self::CorruptBeetle | Self::CorruptHearthling | Self::CorruptWolf | Self::CorruptZilla)
    }

    //窃贼从堆场取走物资并带回营地。
    pub fn is_thief(self) -> bool {
        matches!(self, Self::GoblinThief | Self::GoblinNinjaThief | Self::OrcThief | Self::KoboldThief | Self::CorruptBeetle)
    }

    //没有常规主手动作的特殊怪物使用自己的接触距离。
    pub(crate) fn special_range(self) -> f32 {
        match self {
            Self::TitanGary => 24.0,
            Self::OgoSkullbonker
            | Self::OrcWarchief
            | Self::Ent
            | Self::OgreDestroyer | Self::OgreTank
            | Self::SkeletonGiant
            | Self::GoblinWarMammoth
            | Self::CorruptZilla => 3.2,
            Self::Alligator | Self::AlligatorBonehide | Self::Zilla => 2.6,
            _ => 2.1,
        }
    }

    //无普通主手的特殊攻击沿用各自的伤害。
    pub(crate) fn attack_damage(self) -> f32 {
        match self {
            Self::DuckDuck | Self::Ostrich | Self::LittleStoneGolem => 10.0,
            Self::Wolf | Self::GoblinWolf | Self::WolfSkeleton | Self::GoblinThief | Self::Jacko => 11.0,
            Self::GoblinRaider | Self::GoblinGuard | Self::GoblinWorker | Self::KoboldWolf | Self::Boar | Self::GoblinNinjaThief => 14.0,
            Self::Entling | Self::EntlingMage | Self::GoblinWolfTrainer | Self::GoblinMarauder
            | Self::GoblinBannerman | Self::Skeleton | Self::Cougar => 16.0,
            Self::Zombie | Self::KoboldArcher | Self::KoboldThief | Self::Alligator => 18.0,
            Self::OrcCleric => 19.0,
            Self::MimicChest | Self::AlligatorBonehide => 22.0,
            Self::Wight | Self::Zilla | Self::OrcThief => 24.0,
            Self::GoblinChieftain => 26.0,
            Self::OrcBrute | Self::Necromancer | Self::OrcKnight => 28.0,
            Self::OrcFootman | Self::OrcWorker | Self::CorruptWolf | Self::CorruptHearthling => 32.0,
            Self::StoneGolem => 34.0,
            Self::Ent | Self::SkeletonGiant => 38.0,
            Self::OgreDestroyer | Self::OgreTank | Self::Mountain | Self::GoblinWarMammoth => 44.0,
            Self::CorruptZilla => 48.0,
            Self::OgoSkullbonker => 52.0,
            Self::OrcWarchief => 62.0,
            Self::CorruptBeetle => 5.0,
            Self::TitanGary | Self::BuildingTentacle | Self::SnaringTentacle => 0.0,
        }
    }

    //模板未指定大小时沿用实体的渲染比例。
    pub fn render_scale(self) -> f32 {
        match self {
            Self::TitanGary => 3.0,
            Self::BuildingTentacle => 0.30,
            Self::SnaringTentacle | Self::GoblinWolf => 0.15,
            Self::CorruptZilla => 0.24,
            Self::SkeletonGiant => 0.22,
            Self::OgoSkullbonker | Self::LittleStoneGolem => 0.09,
            Self::Mountain => 0.25,
            Self::OrcWarchief => 0.17,
            Self::OgreDestroyer | Self::OgreTank | Self::Ent => 0.16,
            Self::StoneGolem | Self::GoblinChieftain | Self::AlligatorBonehide => 0.14,
            Self::Necromancer
            | Self::OrcBrute
            | Self::OrcKnight
            | Self::OrcFootman | Self::OrcWorker
            | Self::Zilla
            | Self::Alligator
            | Self::CorruptWolf => 0.12,
            Self::Wight | Self::MimicChest | Self::OrcCleric | Self::OrcThief | Self::Boar | Self::Jacko => 0.11,
            _ => 0.10,
        }
    }

    //同一类怪物用同一份调校文件读取生命、经验和掉落，避免随机匹配到同名变体。
    pub fn tuning_key(self) -> Option<&'static str> {
        Some(match self {
            Self::GoblinRaider => "goblins/thug/thug",
            Self::GoblinThief => "goblins/worker_thief/worker_thief",
            Self::GoblinChieftain => "goblins/raidcamp_miniboss/raidcamp_miniboss",
            Self::GoblinWolfTrainer => "goblins/wolf_trainer/wolf_trainer",
            Self::GoblinNinjaThief => "goblins/ninja_thief/ninja_thief",
            Self::GoblinGuard => "goblins/guard/guard",
            Self::GoblinMarauder | Self::GoblinBannerman => "goblins/marauder/marauder",
            Self::Wolf => "forest/scaled_wolf",
            Self::GoblinWolf => "goblins/wolf/wolf",
            Self::GoblinWorker => "goblins/worker/worker",
            Self::OgoSkullbonker => "goblins/ogo_boss/ogo_boss",
            Self::Mountain => "ogres/ogos_mountain/ogos_mountain_tuning",
            Self::OrcBrute | Self::OrcFootman => "orcs/footman",
            Self::OrcWorker => "orcs/worker",
            Self::OrcKnight => "orcs/knight",
            Self::OrcCleric => "orcs/cleric",
            Self::OrcThief => "orcs/thief",
            Self::OrcWarchief => "orcs/warchief_boss",
            Self::KoboldArcher => "kobolds/archer/kobold_archer",
            Self::KoboldThief => "kobolds/archer/kobold_thief",
            Self::KoboldWolf => "kobolds/wolf_tank/kobold_wolf",
            Self::OgreDestroyer => "ogres/door_breaker/ogre_door_breaker",
            Self::OgreTank => "ogres/tank/ogre_tank",
            Self::Skeleton => "undead/scaled_undead",
            Self::SkeletonGiant => "undead/skeleton_giants",
            Self::Zombie => "undead/medium_undead",
            Self::WolfSkeleton => "undead/wolf_skeleton",
            Self::Wight => "undead/insane_undead",
            Self::Necromancer => "undead/necromancer",
            Self::Entling => "forest/easy_entling",
            Self::Ent => "forest/giant_entling",
            Self::EntlingMage => "forest/entling_mage",
            Self::StoneGolem => "forest/medium_stone_golem",
            Self::LittleStoneGolem => "forest/little_stone_golem",
            Self::Alligator => "forest/medium_alligator",
            Self::AlligatorBonehide => "forest/giant_alligator",
            Self::Boar => "forest/scaled_boar",
            Self::Ostrich => "avian/scaled_ostrich",
            Self::DuckDuck => "avian/scaled_duckduck",
            Self::Zilla => "forest/zilla",
            Self::MimicChest => "evil/loot_chest_fake",
            Self::CorruptWolf => "corruption/wolf",
            Self::CorruptZilla => "corruption/zilla",
            Self::CorruptHearthling => "corruption/hearthling",
            Self::CorruptBeetle => "corruption/thief",
            Self::Cougar => "stonehearth:monsters:forest:cougar",
            Self::Jacko => "stonehearth:monsters:forest:jacko",
            Self::GoblinWarMammoth => "stonehearth:monsters:mammoth:mammoth",
            Self::TitanGary | Self::BuildingTentacle | Self::SnaringTentacle => return None,
        })
    }

    pub fn qb_path(self) -> &'static str {
        self.qb_path_for_biome(sh_assets::palette::BiomeKind::TEMPERATE)
    }

    //按群系选择模型，巨型树精与普通树精共用外观和骨架，体型由袭击模板决定。
    pub fn qb_path_for_biome(self, biome: sh_assets::palette::BiomeKind) -> &'static str {
        let desert = biome.base() == sh_assets::palette::BiomeKind::DESERT;
        match self {
            Self::GoblinRaider
            | Self::GoblinGuard
            | Self::GoblinMarauder
            | Self::OgoSkullbonker
            | Self::GoblinWorker
            | Self::GoblinThief
            | Self::GoblinChieftain
            | Self::GoblinWolfTrainer
            | Self::GoblinNinjaThief
            | Self::GoblinBannerman => {
                if desert {
                    "stonehearth/entities/monsters/goblins/goblin/goblin_desert/goblin_body_desert.qb"
                } else {
                    "stonehearth/entities/monsters/goblins/goblin/goblin_body.qb"
                }
            }
            Self::GoblinWolf => "stonehearth/entities/monsters/goblins/goblin_wolf/goblin_wolf.qb",
            Self::GoblinWarMammoth => {
                "stonehearth/entities/monsters/mammoth/mammoth/mammoth.qb"
            }
            Self::Wolf => {
                if desert {
                    "stonehearth/entities/monsters/forest/wolf/wolf_desert/wolf_desert.qb"
                } else {
                    "stonehearth/entities/monsters/forest/wolf/wolf.qb"
                }
            }
            Self::Mountain | Self::OgreDestroyer | Self::OgreTank => {
                "stonehearth/entities/monsters/ogres/ogre/ogre.qb"
            }
            Self::OrcBrute
            | Self::OrcFootman | Self::OrcWorker
            | Self::OrcKnight
            | Self::OrcCleric
            | Self::OrcThief => "stonehearth/entities/monsters/orcs/orc/male/orc_male.qb",
            Self::OrcWarchief => "stonehearth/entities/monsters/orcs/orc/female/orc_female.qb",
            Self::KoboldArcher | Self::KoboldThief => "stonehearth/entities/monsters/kobolds/kobold/kobold.qb",
            Self::KoboldWolf => "stonehearth/entities/monsters/kobolds/kobold_wolf/kobold_wolf.qb",
            Self::Skeleton | Self::SkeletonGiant => {
                "stonehearth/entities/monsters/undead/skeleton/male/skeleton.qb"
            }
            Self::Zombie => "stonehearth/entities/monsters/undead/zombie/male/zombie.qb",
            Self::WolfSkeleton => "stonehearth/entities/monsters/undead/wolf_skeleton/wolf_skeleton.qb",
            Self::Wight => "stonehearth/entities/monsters/undead/wight/wight.qb",
            Self::Necromancer => "stonehearth/entities/monsters/undead/necromancer/necromancer.qb",
            Self::Entling | Self::Ent => {
                if desert {
                    "stonehearth/entities/monsters/forest/entling/entling_desert/entling_desert.qb"
                } else {
                    "stonehearth/entities/monsters/forest/entling/entling.qb"
                }
            }
            Self::EntlingMage => "stonehearth/entities/monsters/forest/entling_mage/entling_mage.qb",
            Self::StoneGolem => {
                if desert {
                    "stonehearth/entities/monsters/forest/stone_golem/stone_golem_desert/stone_golem_desert.qb"
                } else {
                    "stonehearth/entities/monsters/forest/stone_golem/stone_golem.qb"
                }
            }
            Self::LittleStoneGolem => {
                if desert {
                    "stonehearth/entities/monsters/forest/little_stone_golem/stoneling_desert/stoneling_desert.qb"
                } else {
                    "stonehearth/entities/monsters/forest/little_stone_golem/little_stone_golem.qb"
                }
            }
            Self::Alligator => "stonehearth/entities/monsters/forest/alligator/alligator.qb",
            Self::AlligatorBonehide => {
                "stonehearth/entities/monsters/forest/alligator/alligator_bonehide/alligator_bonehide.qb"
            }
            Self::Boar => "stonehearth/entities/monsters/forest/boar/boar.qb",
            Self::Jacko => "stonehearth/entities/monsters/forest/jacko/jacko.qb",
            Self::Ostrich => "stonehearth/entities/monsters/avian/ostrich/ostrich.qb",
            Self::DuckDuck => "stonehearth/entities/monsters/avian/duckduck/duckduck.qb",
            Self::Cougar => "stonehearth/entities/monsters/forest/cougar/cougar.qb",
            Self::Zilla => "stonehearth/entities/monsters/forest/zilla/zilla.qb",
            Self::MimicChest => "stonehearth/entities/monsters/evil/loot_chest_fake/loot_chest_fake.qb",
            Self::CorruptWolf => "stonehearth/entities/corruption/corrupt_wolf/corrupt_wolf.qb",
            Self::CorruptZilla => "stonehearth/entities/corruption/corrupt_zilla/corrupt_zilla.qb",
            Self::CorruptHearthling => {
                "stonehearth/entities/corruption/corrupt_hearthling/corrupt_hearthling.qb"
            }
            Self::CorruptBeetle => "stonehearth/entities/corruption/corrupt_beetle/corrupt_beetle.qb",
            Self::TitanGary => "stonehearth/entities/titan/corrupt_squid/corrupt_squid.qb",
            Self::BuildingTentacle => "stonehearth/entities/corruption/building_tentacle/building_tentacle.qb",
            Self::SnaringTentacle => "stonehearth/entities/corruption/corrupt_tentacle_trap/tentacle_trap.qb",
        }
    }

    //返回怪物攻击骨骼动画完整播放窗口（秒），与客户端动作采样同步
    pub fn attack_anim_duration(self) -> f32 {
        match self {
            Self::KoboldArcher | Self::KoboldThief | Self::CorruptHearthling => 1.45,
            Self::Necromancer | Self::EntlingMage | Self::OrcCleric => 1.25,
            Self::TitanGary => 1.40,
            Self::GoblinChieftain
            | Self::OgoSkullbonker
            | Self::Mountain
            | Self::OrcWarchief
            | Self::OgreDestroyer | Self::OgreTank
            | Self::SkeletonGiant
            | Self::GoblinWarMammoth
            | Self::CorruptZilla
            | Self::Ent
            | Self::StoneGolem => 1.20,
            _ => 1.05,
        }
    }

    //战斗和渲染通过同一模板选取主手和盾牌。
    pub fn tuning(self, data: &sh_assets::vanilla::VanillaData) -> Option<&sh_assets::vanilla::MonsterTuningDef> {
        self.tuning_key().and_then(|key| data.monsters_gm.monsters.get(key))
    }
}

//从预编译的模板读取模型，保留离场前最后一帧的装备。
impl crate::GameWorld {
    //巨型野兽和亡灵按任务指定的比例显示，血条和骨骼挂点共用这个比例。
    pub fn hostile_scale(&self, m: &HostileUnit) -> f32 {
        if let Some(scale) = m.target_story(&self.towns).and_then(|s| s.gm.wave_members.get(&m.id)?.scale) {
            return scale;
        }
        if m.kind.is_tentacle() && let Some(data) = &self.resources.vanilla {
            return if m.kind == MonsterKind::SnaringTentacle { data.tentacles.trap.scale } else { data.tentacles.siege.scale };
        }
        self.resources.vanilla.as_ref().and_then(|data| m.tuning(data)?.scale)
            .unwrap_or_else(|| m.kind.render_scale())
    }

    //从主手与盾牌的实际装备中取出模型。
    pub fn hostile_gear(&self, m: &HostileUnit) -> impl Iterator<Item = (&str, &'static str)> {
        let id = m.id;
        self.resources.vanilla.as_deref().and_then(|data| m.tuning(data))
            .into_iter().flat_map(move |def| def.moves.attachments(id))
    }
}

//驻守范围以各自的出生点为圆心，夜间亡灵另有天亮离场的时刻。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Guard {
    pub leash: f32,
    pub leave: Option<f32>,
}

//只同步威胁和逃跑终点，未指定终点时在原地蜷缩。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EnemyPanic {
    pub threat: u32,
    pub destination: Option<IVec3>,
}

//创造物品栏刷出的自定义怪物附加设定：只影响这只怪，随存档保存。
//drops 存 (物品编号, 品级1~4, 数量)，击杀时按此落地。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DevMonsterCustom {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub menace: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub speed_mult: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attack_speed: Option<f32>,
    #[serde(default)]
    pub drops: Vec<(u16, u8, u16)>,
    //只有创造栏里手动配过掉落物才按固定列表额外掉落；旧存档没有该标记时视作未配置，仍走随机掉落表。
    #[serde(default)]
    pub drops_custom: bool,
    //记录创建来源，展示时仍须检查视野。
    #[serde(default)]
    pub dev_spawn: bool,
}

//世界中的活跃敌对怪物实体
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostileUnit {
    pub id: u32,
    pub kind: MonsterKind,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub hp: f32,
    pub max_hp: f32,
    pub(crate) stats: EnemyStats,
    pub attack_cd: f32,
    //锁定的居民或守护兽使用全局实体编号，索敌时分别查询各自的位置。
    pub target_citizen: Option<u32>,
    //远程起手到出手之间锁定原设施或剧情目标。
    pub siege_aim: Option<SiegeTarget>,
    //同一帧结算致命伤来源，受击时锁定的目标不一定是击败者。
    #[serde(skip)]
    pub defeated_by: Option<u32>,
    //出击部队主动逼近居民，驻军只守卫营地。
    #[serde(default)]
    pub raiding: bool,
    pub spawn_pos: [f32; 3],
    pub wave_id: u32,
    //按城镇生成的袭击优先寻找本城居民，其他事件仍可自由索敌。
    pub target_town: Option<u8>,
    #[serde(default)]
    pub camp_id: Option<u32>,
    //赶往施法格和施法前段保留同伴编号，治疗生效时释放。
    pub healing_target: Option<u32>,
    pub panic: Option<EnemyPanic>,
    #[serde(default)]
    pub custom_name: Option<String>,
    #[serde(default)]
    pub anim_time: f32,
    #[serde(default)]
    pub moving: bool,
    #[serde(default)]
    pub attack_anim_timer: f32,
    //实际动作和总时长随怪物同步，客机按同一剩余时间采样。
    pub melee_pose: Option<(crate::AnimState, f32)>,
    //记录这一次实际选中的动作音轨，客机无需重新抽取装备和技能。
    pub melee_sound: Option<u64>,
    pub(crate) gear_pulse: attributes::GearPulse,
    //同一外观的驻军、墓穴守卫和野外成员可以使用不同的装备与属性。
    pub(crate) template: Option<String>,
    pub(crate) guard: Option<Guard>,
    #[serde(default)]
    pub armor: f32,
    #[serde(default)]
    pub buffs: crate::buffs::BuffSet,
    #[serde(default)]
    pub carried_loot: Option<crate::storage::CarriedItem>,
    #[serde(default)]
    pub dev_custom: DevMonsterCustom,
    //攻击者命中后留下的中毒、灼烧、冰缓与易伤状态。
    #[serde(default)]
    pub ailments: crate::ailments::Ailments,
    #[serde(default)]
    pub swing_count: u8,
    #[serde(default)]
    pub patrol_timer: f32,
    //任务到期后沿实际通路撤出视野，读档时由仍在等待的任务重新选点。
    #[serde(skip)]
    pub(crate) retreat_goal: Option<IVec3>,
    #[serde(skip)]
    pub repath_timer: f32,
    #[serde(skip)]
    pub path: VecDeque<IVec3>,
}

impl ironvoxel::maps::Entity for HostileUnit {
    //敌人换行和阵亡时按永久编号更新战斗目标。
    fn entity_id(&self) -> u64 { u64::from(self.id) }
}

pub use sh_assets::vanilla::jobs::ProjectileKind;

impl HostileUnit {
    //展示特效按模板区分共享同一模型的敌人。
    pub fn template_key(&self) -> Option<&str> { self.template.as_deref() }

    //无建筑的兽群也只在各自的领地内追击。
    pub(crate) fn is_guard(&self) -> bool {
        !self.raiding && (self.camp_id.is_some() || self.guard.is_some())
    }

    //优先采用出场任务给出的模板。
    pub(crate) fn tuning_key(&self) -> Option<&str> {
        self.template.as_deref().or_else(|| self.kind.tuning_key())
    }

    //主手、伤害、招架和战利品由同一份实际模板决定。
    pub(crate) fn tuning<'a>(&self, data: &'a sh_assets::vanilla::VanillaData) -> Option<&'a sh_assets::vanilla::MonsterTuningDef> {
        self.tuning_key().and_then(|key| data.monsters_gm.monsters.get(key))
    }

    //防御生效期间暂停追击、移动和下一次出手。
    pub(crate) fn defending(&self) -> bool {
        self.attack_anim_timer > 0.0 && self.melee_pose.is_some_and(|(pose, _)| pose.is_defense())
    }

    //陷阱硬直与攻击共用动作时钟，剩余时间由房主同步。
    pub fn hit_stunned(&self) -> bool {
        self.attack_anim_timer > 0.0 && matches!(self.melee_pose, Some((crate::AnimState::CombatHit, _)))
    }
}

//同一城堡的门、龙王和蛋单独锁定。家具移动后原位置的进攻自动失效。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SiegeTarget {
    Fixture { id: u32, cell: IVec3 },
    Guardian(u32),
    Gate(u32),
    King(u32),
    Egg(u32),
    Nest(u32),
}

//动作与飞行实体共用目标。营地在列表中会移动，构件序号在本营地内保持不变。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CombatTarget {
    Monster(u32),
    Citizen(u32),
    Siege(SiegeTarget),
    Camp { id: u32, part: usize },
    Root(u32),
    Wildlife { id: u32, owner: u8 },
    //创造栏放出的战斗宠物（龙、能打架的动物）：按野生实体的编号锁定、扣血。
    Pet(u32),
}

//攻击来源独立于飞行模型。敌方武器的破甲倍率属于本次动作，箭塔使用机关自身的攻击力。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) enum ProjectileAttack {
    Archer,
    //同次施法共享候选名单，只有权威端在悬停结束时选敌。
    Skill {
        slot: usize, owner: u8, damage: f32, release: f32,
        #[serde(skip)] candidates: Option<std::sync::Arc<[u32]>>,
    },
    Enemy { pierce: f32 },
    Turret { damage: f32 },
    //发射后的机关可能已耗尽或毁坏，命中时仍使用原型号、品质及所属城镇。
    Gizmo {
        kind: crate::ResourceId,
        owner: u8,
        #[serde(default)]
        quality: crate::storage::ItemQuality,
        prepaid: bool,
    },
}

//在途飞行物按出手时确定的目标与外观独立推进。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CombatProjectile {
    pub id: u32,
    //中途加入时从正在播放的阶段接续粒子，避免在半空重放出手爆发。
    pub launched_at: f32,
    pub pos: [f32; 3],
    pub vel: [f32; 3],
    pub target: CombatTarget,
    //客机只播放同步的姿态与接触反馈，防御选择由房主或服务端推进。
    #[serde(skip)]
    pub(crate) defense: defense::FlightDefense,
    pub(crate) attack: ProjectileAttack,
    //发射时记录目标偏移，避免发射者离场或换装后轨迹跳动。
    pub target_height: f32,
    #[serde(default)]
    pub kind: ProjectileKind,
    #[serde(default)]
    pub shooter_id: u32,
    //发射时固定弹道，在途弹丸不再从射手或已耗尽的塔读取参数。
    #[serde(default)]
    pub rules: sh_assets::modifiers::Shot,
    #[serde(default)]
    pub pierced: Vec<u32>,
}

//累计等级从一开始，每个职业首次就职时的一级不计入升级次数。
pub(crate) fn career_level(history: &[u8]) -> u32 {
    1 + history.iter().map(|level| u32::from(level.saturating_sub(1))).sum::<u32>()
}

//按居民体质、当前耐力和所有职业累计提升的等级计算生命上限。
pub(crate) fn citizen_max_hp(body: u8, history: &[u8], rolls: crate::entity::AttributeRolls, bonus: f32) -> f32 {
    90.0 + career_level(history) as f32 * 10.0 + rolls.stamina(body, bonus)
}
