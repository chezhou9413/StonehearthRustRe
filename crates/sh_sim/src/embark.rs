use glam::IVec2;
use sh_assets::palette::{BiomeKind, Climate, BiomePalette, Season};

use crate::entity::{CitizenRace, HumanAppearanceSpec, OutfitStyle};
use crate::voxel_world::{
    FEAT_W, FEATURE_BLOCK_SIZE, FeatureCell, SETTLEMENT_WIDTH, TerrainKind,
    VanillaWorldBlueprint,
};
use sh_assets::map_options::MapSettings;
use sh_assets::vanilla::VanillaData;

mod landing;
mod kingdoms;
mod props;
mod population;
mod guest;
pub use guest::GuestMember;
pub(crate) use population::{adapt_traits, distribution, roll_attributes, roll_traits};

//三大可游玩派系（优势王国 / 瑞亚之子 / 北方联盟）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KingdomKind {
    Ascendancy,
    RayyasChildren,
    NorthernAlliance,
}

//从 1 到 100 取随机数，分别以小于 40 和小于 80 判定前缀与后缀。
pub fn generate_town_name(data: &sh_assets::vanilla::KingdomStartConfig, mut rng: impl FnMut() -> u32) -> String {
    let [prefix, base, suffix] = &data.town_pieces;
    if prefix.is_empty() || base.is_empty() || suffix.is_empty() {
        log::warn!("王国 {} 缺少地名词根", data.kingdom_uri);
        return "Defaultville".into();
    }
    let before = &prefix[rng() as usize % prefix.len()];
    let root = &base[rng() as usize % base.len()];
    let after = &suffix[rng() as usize % suffix.len()];
    let mut name = if rng() % 100 < 39 { format!("{before} {root}") } else { root.clone() };
    if rng() % 100 < 79 { name.push_str(after); }
    name
}

impl KingdomKind {
    pub const ALL: [KingdomKind; 3] = [
        KingdomKind::Ascendancy,
        KingdomKind::RayyasChildren,
        KingdomKind::NorthernAlliance,
    ];

    pub fn label(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "优势王国 (The Ascendancy)",
            KingdomKind::RayyasChildren => "瑞亚之子 (Rayya's Children)",
            KingdomKind::NorthernAlliance => "北方联盟 (Northern Alliance)",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "优势王国",
            KingdomKind::RayyasChildren => "瑞亚之子",
            KingdomKind::NorthernAlliance => "北方联盟",
        }
    }

    pub fn story_post_text(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "的开拓者们带着木匠斧与农夫锄，决心在荒野中筑起繁荣温暖的木石城镇。",
            KingdomKind::RayyasChildren => "的商队与陶匠们背负红陶与典籍，渴望在广袤大地上重现古老贸易绿洲的荣光。",
            KingdomKind::NorthernAlliance => "的猎手与石匠们不畏风雪，誓要在峻岭寒原间点燃不灭的壁炉火光。",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "擅长木石建造与丰产农业，科技树均衡全面，专属温带田园交响配乐。",
            KingdomKind::RayyasChildren => "精于陶土建筑、贸易商队与沙漠生存，专属大漠丝路风情配乐。",
            KingdomKind::NorthernAlliance => "精于弓箭狩猎、石艺建造与极地御寒，拥有北境猎队专属物资与极地史诗配乐。",
        }
    }

    pub fn quote(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "“只要一柄木锤与一颗恒心，荒野终将长出万家灯火。”",
            KingdomKind::RayyasChildren => "“沙丘会掩埋足迹，唯有陶器与契约能穿越千年。”",
            KingdomKind::NorthernAlliance => "“寒风磨砺箭锋，篝火凝聚众志。”",
        }
    }

    pub fn preferred_biome(self) -> BiomeKind {
        match self {
            KingdomKind::Ascendancy => BiomeKind::TEMPERATE,
            KingdomKind::RayyasChildren => BiomeKind::DESERT,
            KingdomKind::NorthernAlliance => BiomeKind::ARCTIC,
        }
    }

    pub fn card_image(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "stonehearth/data/kingdoms/images/ascendancy_400x300.png",
            KingdomKind::RayyasChildren => "rayyas_children/data/images/rayyas_children_400x300.png",
            KingdomKind::NorthernAlliance => "northern_alliance/data/images/northern_alliance_300x400.png",
        }
    }

    pub fn story_board_image(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "stonehearth/data/kingdoms/images/story_board_image.png",
            KingdomKind::RayyasChildren => "rayyas_children/data/images/story_board_image.png",
            KingdomKind::NorthernAlliance => "northern_alliance/data/images/story_board_image.png",
        }
    }

    //各派系默认推荐开局物资包（北方联盟默认首位为猎队）。
    pub fn default_loadout(self) -> LoadoutKind {
        match self {
            KingdomKind::NorthernAlliance => LoadoutKind::HuntingParty,
            KingdomKind::Ascendancy | KingdomKind::RayyasChildren => LoadoutKind::FoodForDays,
        }
    }

    //各派系对应的默认工人装束风格。
    pub fn default_outfit_style(self) -> OutfitStyle {
        match self {
            KingdomKind::Ascendancy => OutfitStyle::JobDefault,
            KingdomKind::RayyasChildren => OutfitStyle::RayyaDesert,
            KingdomKind::NorthernAlliance => OutfitStyle::Northern,
        }
    }

    //各派系开局自带基础信物、原料与属性偏向摘要。
    pub fn starting_specialty(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => "自带木匠锯 + 橡木×2 · 意志≥2 · 温带作物",
            KingdomKind::RayyasChildren => "自带陶工刀 + 陶土×2 · 心智≥2 · 沙漠作物与商路",
            KingdomKind::NorthernAlliance => "自带石匠凿 + 原石×2 · 体魄≥2 · 极地猎队与弓手狩猎",
        }
    }

    //各派系人口预设肤色分布（优势王国偏白/麦/棕，瑞亚之子偏麦/深棕，北方联盟偏白/麦）。
    pub fn preferred_skin_pool(self) -> &'static [u8] {
        match self {
            KingdomKind::Ascendancy => &[0, 0, 1, 2],
            KingdomKind::RayyasChildren => &[1, 1, 2],
            KingdomKind::NorthernAlliance => &[0, 0, 1],
        }
    }

    //各派系人口发色倾向（北方联盟更多金/红/银白，瑞亚之子更多黑/棕）。
    pub fn preferred_hair_pool(self) -> &'static [u8] {
        match self {
            KingdomKind::Ascendancy => &[0, 1, 2, 3, 4, 5],
            KingdomKind::RayyasChildren => &[0, 0, 1, 1, 3],
            KingdomKind::NorthernAlliance => &[1, 2, 3, 4, 4, 5],
        }
    }

    pub fn default_town_names(self) -> &'static [&'static str] {
        match self {
            KingdomKind::Ascendancy => &["橡木溪谷", "晨光壁炉", "青草高地", "白桦镇", "翡翠岗"],
            KingdomKind::RayyasChildren => &["金沙绿洲", "陶红集市", "日落商驿", "琥珀泉", "新月谷"],
            KingdomKind::NorthernAlliance => &["霜松堡", "极光暖炉", "白狼隘口", "冰川哨站", "凛冬港"],
        }
    }
}

//三大游戏难度模式（和平 / 普通 / 困难）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum GameModeKind {
    Peaceful,
    Normal,
    Hard,
}

impl GameModeKind {
    pub const ALL: [GameModeKind; 3] = [GameModeKind::Peaceful, GameModeKind::Normal, GameModeKind::Hard];

    pub fn label(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => "和平模式",
            GameModeKind::Normal => "普通模式",
            GameModeKind::Hard => "困难模式",
        }
    }

    pub fn story_phrase(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => "宁静祥和、专注建筑与田园牧歌的旅程",
            GameModeKind::Normal => "充满机遇与未知考验的标准开拓征程",
            GameModeKind::Hard => "资源稀缺、步步惊心的严酷生存试炼",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => "专注规划城镇、设计与建造梦幻房屋、体验四季农耕，无严酷压迫。",
            GameModeKind::Normal => "原版推荐平衡体验，资源分布均衡，适合完整体验开拓建城节奏。",
            GameModeKind::Hard => "野外资源更稀缺，考验选址眼光、仓储规划与居民分工调度效率。",
        }
    }

    pub fn card_image(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => "stonehearth/data/game_mode/peaceful/peaceful.png",
            GameModeKind::Normal => "stonehearth/data/game_mode/normal/normal.png",
            GameModeKind::Hard => "stonehearth/data/game_mode/hard/hard.png",
        }
    }

}

//开局物资包（Loadout）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum LoadoutKind {
    FoodForDays,
    MerchantCaravan,
    MoneySolvesAllProblems,
    HuntingParty,
}

#[derive(Debug, Clone, Copy)]
pub struct LoadoutItemSpec {
    pub name: &'static str,
    pub icon_path: &'static str,
    pub amount: usize,
    pub drop_resource_key: Option<&'static str>,
}

impl LoadoutKind {
    pub const ALL: [LoadoutKind; 4] = [
        LoadoutKind::FoodForDays,
        LoadoutKind::MerchantCaravan,
        LoadoutKind::MoneySolvesAllProblems,
        LoadoutKind::HuntingParty,
    ];

    pub fn key(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => "food_for_days",
            LoadoutKind::MerchantCaravan => "merchant_caravan",
            LoadoutKind::MoneySolvesAllProblems => "money_solves_all_problems",
            LoadoutKind::HuntingParty => "hunting_party",
        }
    }

    pub fn from_key(key: &str) -> Self {
        match key {
            "merchant_caravan" => LoadoutKind::MerchantCaravan,
            "money_solves_all_problems" => LoadoutKind::MoneySolvesAllProblems,
            "hunting_party" => LoadoutKind::HuntingParty,
            _ => LoadoutKind::FoodForDays,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => "充足口粮 (Food for Days)",
            LoadoutKind::MerchantCaravan => "商队行囊 (Merchant Caravan)",
            LoadoutKind::MoneySolvesAllProblems => "万贯家财 (Money Solves All)",
            LoadoutKind::HuntingParty => "北境猎队 (Hunting Party)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => "携带农夫铁锄与丰厚果蔬口粮，落地即可开垦良田，稳步发展。",
            LoadoutKind::MerchantCaravan => "携带整套基础建材与多功能护卫装备，适合快速建造工坊与民居。",
            LoadoutKind::MoneySolvesAllProblems => "携带 100 枚金币与珍稀丝绸纤维，奠定富足商镇的起点。",
            LoadoutKind::HuntingParty => "北方联盟经典远征配置，携带复合弓、石料木材与充沛补给。",
        }
    }

    pub fn seal_image(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => "stonehearth/data/loadouts/images/food_for_days/seal.png",
            LoadoutKind::MerchantCaravan => "stonehearth/data/loadouts/images/merchant_caravan/seal.png",
            LoadoutKind::MoneySolvesAllProblems => "stonehearth/data/loadouts/images/money_solves_all_problems/seal.png",
            LoadoutKind::HuntingParty => "northern_alliance/data/loadouts/images/hunting_party/seal.png",
        }
    }

    pub fn splash_image(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => "stonehearth/data/loadouts/images/food_for_days/splash.png",
            LoadoutKind::MerchantCaravan => "stonehearth/data/loadouts/images/merchant_caravan/splash.png",
            LoadoutKind::MoneySolvesAllProblems => "stonehearth/data/loadouts/images/money_solves_all_problems/splash.png",
            LoadoutKind::HuntingParty => "northern_alliance/data/loadouts/images/hunting_party/splash.png",
        }
    }

    pub fn starting_gold(self) -> u32 {
        match self {
            LoadoutKind::FoodForDays => 10,
            LoadoutKind::MerchantCaravan => 20,
            LoadoutKind::MoneySolvesAllProblems => 100,
            LoadoutKind::HuntingParty => 20,
        }
    }

    pub fn items(self) -> &'static [LoadoutItemSpec] {
        match self {
            LoadoutKind::FoodForDays => &[
                LoadoutItemSpec { name: "农夫铁锄", icon_path: "stonehearth/data/loadouts/images/items/farmer_hoe.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "浆果篮", icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 20, drop_resource_key: Some("berry") },
                LoadoutItemSpec { name: "胡萝卜篮", icon_path: "stonehearth/data/loadouts/images/items/carrot_basket.png", amount: 10, drop_resource_key: Some("carrot") },
                LoadoutItemSpec { name: "兔肉干", icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 10, drop_resource_key: Some("stonehearth:rabbit_jerky") },
            ],
            LoadoutKind::MerchantCaravan => &[
                LoadoutItemSpec { name: "猎人小刀", icon_path: "stonehearth/data/loadouts/images/items/trapper_knife.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "护卫木剑", icon_path: "stonehearth/data/loadouts/images/items/wooden_sword.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "草药师法杖", icon_path: "stonehearth/data/loadouts/images/items/herbalist_staff.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "浆果篮", icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 10, drop_resource_key: Some("berry") },
            ],
            LoadoutKind::MoneySolvesAllProblems => &[
                LoadoutItemSpec { name: "织布纺锤", icon_path: "stonehearth/data/loadouts/images/items/weaver_spindle.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "浆果篮", icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 12, drop_resource_key: Some("berry") },
                LoadoutItemSpec { name: "兔肉干", icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 6, drop_resource_key: Some("stonehearth:rabbit_jerky") },
            ],
            LoadoutKind::HuntingParty => &[
                LoadoutItemSpec { name: "猎手长弓", icon_path: "stonehearth/data/loadouts/images/items/archer_bow.png", amount: 2, drop_resource_key: None },
                LoadoutItemSpec { name: "厨师木勺", icon_path: "stonehearth/data/loadouts/images/items/cook_spoon.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: "兔肉干", icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 15, drop_resource_key: Some("stonehearth:rabbit_jerky") },
            ],
        }
    }
}

//居民性别
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum CitizenGender {
    Male,
    Female,
}

impl CitizenGender {
    pub fn label(self) -> &'static str {
        match self {
            CitizenGender::Male => "男",
            CitizenGender::Female => "女",
        }
    }
}

//开局可选的居民特质。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum TraitId {
    GreenThumb,
    PackMule,
    Featherweight,
    Optimistic,
    Courageous,
    Gourmand,
    PassionFarmer,
    PassionCarpenter,
    PassionWorker,
    PassionMason,
    HeartOfACrafter,
    AnimalCompanion,
    Stoic,
    Excitable,
    Gregarious,
    NightOwl,
}

impl TraitId {
    pub const ALL: [TraitId; 16] = [
        TraitId::GreenThumb,
        TraitId::PackMule,
        TraitId::Featherweight,
        TraitId::Optimistic,
        TraitId::Courageous,
        TraitId::Gourmand,
        TraitId::PassionFarmer,
        TraitId::PassionCarpenter,
        TraitId::PassionWorker,
        TraitId::PassionMason,
        TraitId::HeartOfACrafter,
        TraitId::AnimalCompanion,
        TraitId::Stoic,
        TraitId::Excitable,
        TraitId::Gregarious,
        TraitId::NightOwl,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TraitId::GreenThumb => "绿拇指",
            TraitId::PackMule => "负重健将",
            TraitId::Featherweight => "身轻如燕",
            TraitId::Optimistic => "乐观开朗",
            TraitId::Courageous => "英勇无畏",
            TraitId::Gourmand => "美食家",
            TraitId::PassionFarmer => "热爱农耕",
            TraitId::PassionCarpenter => "热爱木工",
            TraitId::PassionWorker => "勤劳苦干",
            TraitId::PassionMason => "热爱石艺",
            TraitId::HeartOfACrafter => "匠人之心",
            TraitId::AnimalCompanion => "动物之友",
            TraitId::Stoic => "沉稳坚毅",
            TraitId::Excitable => "热情洋溢",
            TraitId::Gregarious => "合群善谈",
            TraitId::NightOwl => "夜猫子",
        }
    }

    //开局面板和居民卡使用同一组特质说明。
    pub fn description(self) -> &'static str {
        match self {
            TraitId::GreenThumb => "收获植物、打理农田和摆放盆栽时会感到快乐。",
            TraitId::PackMule => "负重时走得更快，移动速度提高 25%。",
            TraitId::Featherweight => "平时移动速度提高 10%，负重时速度再乘以 75%。",
            TraitId::Optimistic => "容易看到事情的好的一面，基础心情提高 6 点。",
            TraitId::Courageous => "为保卫城镇出力时会感到自豪。",
            TraitId::Gourmand => "为美味的熟食欢欣，也会嫌弃粗糙的饭菜。",
            TraitId::PassionFarmer => "热爱耕种，担任农夫会更开心。",
            TraitId::PassionCarpenter => "酷爱木工，担任木匠会更开心。",
            TraitId::PassionWorker => "享受各种杂活，担任工人会更开心。",
            TraitId::PassionMason => "迷恋雕琢石材，担任石匠会更开心。",
            TraitId::HeartOfACrafter => "亲手做出东西后很有成就感，长时间没做东西就会手痒。",
            TraitId::AnimalCompanion => "带着一只忠实的小动物伙伴来到城镇。",
            TraitId::Stoic => "心境平稳，较少陷入极端的喜悦或沮丧。",
            TraitId::Excitable => "容易激动，心情会更快地随遭遇变化。",
            TraitId::Gregarious => "喜欢和人聊天，长时间没说话会感到孤独。",
            TraitId::NightOwl => "喜欢在夜间活动，白天休息。",
        }
    }

    pub fn icon_path(self) -> &'static str {
        match self {
            TraitId::GreenThumb => "stonehearth/data/traits/green_thumb/green_thumb_trait.png",
            TraitId::PackMule => "stonehearth/data/traits/pack_mule/pack_mule_trait.png",
            TraitId::Featherweight => "stonehearth/data/traits/featherweight/featherweight_trait.png",
            TraitId::Optimistic => "stonehearth/data/traits/optimistic/optimistic_trait.png",
            TraitId::Courageous => "stonehearth/data/traits/courageous/courageous_trait.png",
            TraitId::Gourmand => "stonehearth/data/traits/gourmand/gourmand_trait.png",
            TraitId::PassionFarmer => "stonehearth/data/traits/passion_farmer/passion_farmer_trait.png",
            TraitId::PassionCarpenter => "stonehearth/data/traits/passion_carpenter/passion_carpenter_trait.png",
            TraitId::PassionWorker => "stonehearth/data/traits/passion_worker/passion_worker_trait.png",
            TraitId::PassionMason => "stonehearth/data/traits/passion_mason/passion_mason_trait.png",
            TraitId::HeartOfACrafter => "stonehearth/data/traits/heart_of_a_crafter/heart_of_a_crafter_trait.png",
            TraitId::AnimalCompanion => "stonehearth/data/traits/animal_companion/animal_companion_trait.png",
            TraitId::Stoic => "stonehearth/data/traits/stoic/stoic_trait.png",
            TraitId::Excitable => "stonehearth/data/traits/excitable/excitable_trait.png",
            TraitId::Gregarious => "stonehearth/data/traits/gregarious/gregarious_trait.png",
            TraitId::NightOwl => "stonehearth/data/traits/night_owl/night_owl_trait.png",
        }
    }

    pub fn uri(self) -> &'static str {
        match self {
            TraitId::GreenThumb => "stonehearth:traits:green_thumb",
            TraitId::PackMule => "stonehearth:traits:pack_mule",
            TraitId::Featherweight => "stonehearth:traits:featherweight",
            TraitId::Optimistic => "stonehearth:traits:optimistic",
            TraitId::Courageous => "stonehearth:traits:courageous",
            TraitId::Gourmand => "stonehearth:traits:gourmand",
            TraitId::PassionFarmer => "stonehearth:traits:passion_farmer",
            TraitId::PassionCarpenter => "stonehearth:traits:passion_carpenter",
            TraitId::PassionWorker => "stonehearth:traits:passion_worker",
            TraitId::PassionMason => "stonehearth:traits:passion_mason",
            TraitId::HeartOfACrafter => "stonehearth:traits:heart_of_a_crafter",
            TraitId::AnimalCompanion => "stonehearth:traits:animal_companion",
            TraitId::Stoic => "stonehearth:traits:stoic",
            TraitId::Excitable => "stonehearth:traits:excitable",
            TraitId::Gregarious => "stonehearth:traits:gregarious",
            TraitId::NightOwl => "stonehearth:traits:night_owl",
        }
    }
}

//重掷时保留的姓名和外观选项。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RosterLocks {
    pub name: bool,
    pub hair: bool,
    pub face_hair: bool,
    pub skin_color: bool,
    pub hair_color: bool,
}

impl RosterLocks {
    pub const ALL: Self = Self {
        name: true,
        hair: true,
        face_hair: true,
        skin_color: true,
        hair_color: true,
    };

    pub fn any_appearance_locked(self) -> bool {
        self.hair || self.face_hair || self.skin_color || self.hair_color
    }

    //名册只检查这一名居民实际可更换的外观项。
    pub fn all_appearance_locked(self, gender: CitizenGender) -> bool {
        self.hair && (gender == CitizenGender::Female || self.face_hair) && self.skin_color && self.hair_color
    }
}

//开局名册中可编辑的居民。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RosterMember {
    pub name: String,
    pub role: String,
    pub race: CitizenRace,
    pub outfit_style: OutfitStyle,
    pub gender: CitizenGender,
    pub hair_style: u8,
    #[serde(default)]
    pub face_hair: u8,
    #[serde(default)]
    pub skin_color: u8,
    #[serde(default)]
    pub hair_color: u8,
    #[serde(default)]
    pub eye_color: u8,
    pub mind: u8,
    pub body: u8,
    pub spirit: u8,
    pub traits: Vec<TraitId>,
    pub extra_traits: Vec<String>,
    pub locked: bool,
    pub option_locks: RosterLocks,
}

impl RosterMember {
    //将发型、胡须、肤色、发色、瞳色与性别压缩编码为统一外观编号。
    pub fn appearance_id(&self) -> usize {
        HumanAppearanceSpec {
            is_female: self.gender == CitizenGender::Female,
            hair_style: self.hair_style,
            face_hair: self.face_hair,
            skin_color: self.skin_color,
            hair_color: self.hair_color,
            eye_color: self.eye_color,
        }
        .encode()
    }

    //基础移速只由体魄决定，常驻和负重倍率由居民特质结算。
    pub fn move_speed_for_body(body: u8) -> f32 {
        2.95 + body as f32 * 0.115
    }

    //出发前显示空手时的常驻移速，尚未计入入城后获得的职业效果。
    pub fn computed_move_speed(&self, resources: &sh_assets::defs::ResourceCatalog) -> f32 {
        let effects = crate::entity::TraitEffects::collect(resources, &self.traits, &self.extra_traits);
        Self::move_speed_for_body(self.body) * effects.speed
    }
}

// 开局完整配置（贯穿 故事板 -> 小人选择 -> 物资包 -> 选址大地图 -> 异步加载）
#[derive(Debug, Clone)]
pub struct EmbarkConfig {
    pub kingdom: KingdomKind,
    pub kingdom_profile: Option<u8>,
    pub biome: BiomeKind,
    pub starting_season: Season,
    pub game_mode: GameModeKind,
    pub loadout: LoadoutKind,
    pub loadout_key: String,
    pub roster_kingdom: Option<KingdomKind>,
    pub world_seed: u32,
    pub map_options: MapSettings,
    pub landing_norm: [f32; 2],
    pub town_name: String,
    pub roster: Vec<RosterMember>,
    pub colony_scale: usize,
    pub banner_buff_idx: u8,
    pub reembark_crew: Option<crate::reembark::ReEmbarkCrew>,
    prime_traits: std::collections::HashSet<String>,
    guest_rolls: Vec<guest::GuestRoll>,
    rng: u32,
}

impl EmbarkConfig {
    //只有新开局需要抽取居民，读档和客机入房直接恢复名册。
    pub fn new(seed: u32, default_colony_scale: usize) -> Self {
        let mut cfg = Self::settings(seed, default_colony_scale);
        cfg.init_roster();
        cfg
    }

    //世界生成前按同一套编号表校验存档和联机快照。
    pub fn from_snapshot(seed: u32, town_name: String, landing_norm: [f32; 2], map_options: MapSettings,
        kingdom: u8, biome: u8, mode: u8, season: u8, resources: &sh_assets::defs::ResourceCatalog) -> Result<Self, &'static str> {
        Ok(Self {
            kingdom: *KingdomKind::ALL.get(kingdom as usize).ok_or("王国编号无效")?,
            biome: resources.biomes.get(biome as usize).ok_or("生态编号无效")?.kind,
            game_mode: *GameModeKind::ALL.get(mode as usize).ok_or("难度编号无效")?,
            starting_season: *Season::ALL.get(season as usize).ok_or("季节编号无效")?,
            landing_norm,
            map_options,
            town_name,
            ..Self::settings(seed, 7)
        })
    }

    //初始化开局选项，名册由调用方填充。
    fn settings(seed: u32, default_colony_scale: usize) -> Self {
        Self {
            kingdom: KingdomKind::Ascendancy,
            kingdom_profile: None,
            biome: BiomeKind::TEMPERATE,
            starting_season: BiomeKind::TEMPERATE.default_season(),
            game_mode: GameModeKind::Normal,
            loadout: LoadoutKind::FoodForDays,
            loadout_key: LoadoutKind::FoodForDays.key().to_string(),
            roster_kingdom: None,
            world_seed: seed,
            map_options: MapSettings::new(),
            landing_norm: [0.5, 0.5],
            town_name: "橡木溪谷".to_string(),
            roster: Vec::new(),
            colony_scale: default_colony_scale.clamp(5, 50),
            banner_buff_idx: 0,
            reembark_crew: None,
            prime_traits: Default::default(),
            guest_rolls: Vec::new(),
            rng: seed.wrapping_mul(1664525).wrapping_add(1013904223),
        }
    }

    //同步更新当前选择的物资包键与内置枚举。
    pub fn set_loadout(&mut self, key: &str) {
        self.loadout_key = key.to_string();
        self.loadout = LoadoutKind::from_key(key);
    }

    //未指定地图的开局使用王国推荐的生态和季节。
    pub fn apply_kingdom(
        &mut self,
        kingdom: KingdomKind,
        vanilla: Option<&sh_assets::vanilla::VanillaData>,
    ) {
        self.select_biome(kingdom.preferred_biome());
        self.starting_season = vanilla
            .map(|v| v.ecology.biome(self.biome).default_starting_season)
            .unwrap_or_else(|| self.biome.default_season());
        self.apply_kingdom_to_party(kingdom, vanilla);
    }

    //故事书中单独重选王国时保留玩家选定的地图、季节和难度。
    pub fn apply_kingdom_to_party(
        &mut self,
        kingdom: KingdomKind,
        vanilla: Option<&sh_assets::vanilla::VanillaData>,
    ) {
        self.choose_party(kingdom, None, vanilla);
    }

    //切换派系时同时更新名册来源，避免沿用相同基础王国的另一支居民。
    pub(super) fn choose_party(&mut self, kingdom: KingdomKind, profile: Option<u8>, vanilla: Option<&VanillaData>) {
        self.kingdom = kingdom;
        self.kingdom_profile = profile;
        let kidx = KingdomKind::ALL.iter().position(|&k| k == kingdom).unwrap_or(0);
        if let Some(first_pack) = vanilla.and_then(|v| v.ecology.loadouts_by_kingdom[kidx].first()) {
            self.set_loadout(&first_pack.key);
        } else {
            let def_lo = kingdom.default_loadout();
            self.set_loadout(def_lo.key());
        }
        self.reroll_town_name(vanilla);
        self.rebuild_roster_for_kingdom(vanilla);
    }

    //进入名册页或开局加载前确保名册属性、姓名与服饰匹配当前派系。
    pub fn ensure_roster_matches_kingdom(&mut self, vanilla: Option<&sh_assets::vanilla::VanillaData>) {
        if self.roster_kingdom != Some(self.kingdom) || self.roster.is_empty() {
            self.rebuild_roster_for_kingdom(vanilla);
        }
    }

    //按当前派系属性池、姓名库与默认服装重建未锁定的开局名册。
    pub fn rebuild_roster_for_kingdom(&mut self, vanilla: Option<&sh_assets::vanilla::VanillaData>) {
        if self.roster.is_empty() {
            self.init_roster();
        }
        self.prime_traits.clear();
        let default_outfit = self.kingdom.default_outfit_style();
        for i in 0..self.roster.len() {
            if self.roster[i].locked {
                continue;
            }
            let role = self.roster[i].role.clone();
            let mut m = self.roll_slot(i, &role, None, vanilla);
            m.outfit_style = default_outfit;
            self.roster[i] = m;
        }
        self.roster_kingdom = Some(self.kingdom);
    }

    fn next_u32(&mut self) -> u32 {
        self.rng = self.rng.wrapping_mul(1664525).wrapping_add(1013904223);
        self.rng
    }

    pub fn init_roster(&mut self) {
        self.roster.clear();
        let roles = ["开拓农夫", "木匠学徒", "工地泥瓦匠", "伐木能手", "后勤搬运工"];
        for role in roles {
            let member = self.roll_member(role);
            self.roster.push(member);
        }
    }

    //重掷属性并将已锁定的选项保留到同一居民位置（传入数据时按派系属性分配区间与姓名库生成）。
    pub fn reroll_one_with_vanilla(&mut self, idx: usize, vanilla: Option<&sh_assets::vanilla::VanillaData>) {
        let Some(old) = self.roster.get(idx) else { return };
        if old.locked { return; }
        let locks = old.option_locks;
        let role = old.role.clone();
        let gender = locks.any_appearance_locked().then_some(old.gender);
        let mut next = self.roll_slot(idx, &role, gender, vanilla);
        let old = &self.roster[idx];
        if locks.name { next.name.clone_from(&old.name); }
        if locks.hair { next.hair_style = old.hair_style; }
        if locks.face_hair { next.face_hair = old.face_hair; }
        if locks.skin_color { next.skin_color = old.skin_color; }
        if locks.hair_color { next.hair_color = old.hair_color; }
        next.option_locks = locks;
        self.roster[idx] = next;
    }

    //全队重掷（带派系配置）。
    pub fn reroll_unlocked_with_vanilla(&mut self, vanilla: Option<&sh_assets::vanilla::VanillaData>) {
        for i in 0..self.roster.len() {
            self.reroll_one_with_vanilla(i, vanilla);
        }
        self.roster_kingdom = Some(self.kingdom);
    }

    //按派系的属性分配、肤色偏好和姓名库生成居民。
    pub fn roll_member_for_gender_vanilla(
        &mut self,
        role: &str,
        gender: Option<CitizenGender>,
        vanilla: Option<&sh_assets::vanilla::VanillaData>,
    ) -> RosterMember {
        let mut m = self.roll_member_for_gender(role, gender, vanilla);
        m.outfit_style = self.kingdom.default_outfit_style();
        let Some(v) = vanilla else { return m };
        let kidx = KingdomKind::ALL.iter().position(|&k| k == self.kingdom).unwrap_or(0);
        if let Some(profile) = self.profile(v) {
            m.race = profile.race.into();
            m.name = profile.names[self.next_u32() as usize % profile.names.len()].clone();
            return m;
        }
        let kc = &v.ecology.kingdoms[kidx];
        let pool = match m.gender {
            CitizenGender::Male => &kc.male_names,
            CitizenGender::Female => &kc.female_names,
        };
        if !pool.is_empty() {
            let given = &pool[(self.next_u32() as usize) % pool.len()];
            if !kc.surnames.is_empty() {
                let surname = &kc.surnames[(self.next_u32() as usize) % kc.surnames.len()];
                m.name = format!("{given} {surname}");
            } else {
                m.name = given.clone();
            }
        }
        if !kc.preferred_skin_indices.is_empty() {
            m.skin_color = kc.preferred_skin_indices[(self.next_u32() as usize) % kc.preferred_skin_indices.len()];
        }
        m
    }

    //外观骰子只改变当前性别模型上尚未锁定的选项。
    pub fn reroll_appearance(&mut self, idx: usize) {
        if self.roster.get(idx).is_none_or(|m| m.locked) {
            return;
        }
        let locks = self.roster[idx].option_locks;
        let is_female = self.roster[idx].gender == CitizenGender::Female;
        let skin_pool = self.kingdom.preferred_skin_pool();
        let hair_pool = self.kingdom.preferred_hair_pool();
        if !locks.hair {
            let max_h = if is_female { HumanAppearanceSpec::FEMALE_HAIR_COUNT } else { HumanAppearanceSpec::MALE_HAIR_COUNT } as u32;
            self.roster[idx].hair_style = (self.next_u32() % max_h) as u8;
        }
        if !locks.face_hair {
            self.roster[idx].face_hair = if is_female {
                0
            } else {
                (self.next_u32() % HumanAppearanceSpec::MALE_FACE_HAIR_COUNT as u32) as u8
            };
        }
        if !locks.skin_color {
            self.roster[idx].skin_color = skin_pool[(self.next_u32() as usize) % skin_pool.len()];
        }
        if !locks.hair_color {
            self.roster[idx].hair_color = hair_pool[(self.next_u32() as usize) % hair_pool.len()];
        }
        self.roster[idx].eye_color = (self.next_u32() % HumanAppearanceSpec::EYE_COLOR_COUNT as u32) as u8;
    }

    //开局与商店产地使用同一组王国地名词根。
    pub fn reroll_town_name(&mut self, vanilla: Option<&sh_assets::vanilla::VanillaData>) {
        if let Some(v) = vanilla {
            if let Some(profile) = self.profile(v) {
                self.town_name = profile.towns[self.next_u32() as usize % profile.towns.len()].clone();
                return;
            }
            self.town_name = generate_town_name(&v.ecology.kingdoms[self.kingdom as usize], || self.next_u32());
            return;
        }
        let names = self.kingdom.default_town_names();
        let idx = (self.next_u32() as usize) % names.len();
        self.town_name = names[idx].to_string();
    }

    //生成一名随机居民。
    pub fn roll_member(&mut self, role: &str) -> RosterMember {
        self.roll_member_for_gender(role, None, None)
    }

    //保留外观时沿用原性别，使模型和姓名使用一致的取样范围。
    fn roll_member_for_gender(
        &mut self,
        role: &str,
        gender: Option<CitizenGender>,
        vanilla: Option<&sh_assets::vanilla::VanillaData>,
    ) -> RosterMember {
        const MALE_FIRST: &[&str] = &["艾伦", "托马斯", "加雷斯", "卢卡斯", "奥利弗", "罗宾", "马丁", "赛拉斯", "布兰登", "亨利"];
        const FEMALE_FIRST: &[&str] = &["莉莉安", "艾米莉", "克拉拉", "玛尔塔", "伊芙", "罗莎", "海伦", "芙蕾雅", "诺拉", "索菲"];
        const LAST_NAMES: &[&str] = &["橡木", "溪谷", "石锤", "麦穗", "晨星", "松林", "暖炉", "河畔", "铁砧", "金麦"];

        let gender = gender.unwrap_or_else(|| if (self.next_u32() & 1) == 0 {
            CitizenGender::Male
        } else {
            CitizenGender::Female
        });
        let first_pool = match gender {
            CitizenGender::Male => MALE_FIRST,
            CitizenGender::Female => FEMALE_FIRST,
        };
        let f = first_pool[(self.next_u32() as usize) % first_pool.len()];
        let l = LAST_NAMES[(self.next_u32() as usize) % LAST_NAMES.len()];

        let dist = population::distribution(self.kingdom, vanilla);
        let (mind, body, spirit) = roll_attributes(dist, || self.next_u32());
        let is_female = gender == CitizenGender::Female;
        let hair_max = if is_female { HumanAppearanceSpec::FEMALE_HAIR_COUNT } else { HumanAppearanceSpec::MALE_HAIR_COUNT } as u32;
        //默认尽量生成有发型的居民（光头留给玩家微调或低概率出现）。
        let hair_style = 1 + (self.next_u32() % (hair_max - 1)) as u8;
        let face_hair = if is_female || self.next_u32() % 10 < 5 {
            0
        } else {
            (self.next_u32() % HumanAppearanceSpec::MALE_FACE_HAIR_COUNT as u32) as u8
        };
        let skin_pool = self.kingdom.preferred_skin_pool();
        let hair_pool = self.kingdom.preferred_hair_pool();
        let skin_color = skin_pool[(self.next_u32() as usize) % skin_pool.len()];
        let hair_color = hair_pool[(self.next_u32() as usize) % hair_pool.len()];
        let eye_color = (self.next_u32() % HumanAppearanceSpec::EYE_COLOR_COUNT as u32) as u8;

        let (traits, extra_traits) = self.starting_traits(gender, vanilla);

        RosterMember {
            name: format!("{f}·{l}"),
            role: role.to_string(),
            race: CitizenRace::Human,
            outfit_style: self.kingdom.default_outfit_style(),
            gender,
            hair_style,
            face_hair,
            skin_color,
            hair_color,
            eye_color,
            mind,
            body,
            spirit,
            traits,
            extra_traits,
            locked: false,
            option_locks: RosterLocks::default(),
        }
    }

    //切换群系时重新使用该群系的地图预设。
    pub fn select_biome(&mut self, biome: BiomeKind) {
        if self.biome != biome { self.map_options.clear(); }
        self.biome = biome;
    }
}

//默认地图沿用原有中心点，其他尺寸将落地区完整限制在选址图内。
pub(crate) fn landing_offset(norm: [f32; 2], side: usize, rows: usize) -> IVec2 {
    let origin = |t: f32, cells: usize| {
        let cell = ((t.clamp(0.0, 1.0) * cells as f32) as usize).min(cells - 1);
        let start = (cell * FEATURE_BLOCK_SIZE + FEATURE_BLOCK_SIZE / 2) as i32 - (side / 2) as i32;
        if side == SETTLEMENT_WIDTH { start } else { start.clamp(0, (cells * FEATURE_BLOCK_SIZE - side) as i32) }
    };
    IVec2::new(origin(norm[0], FEAT_W), origin(norm[1], rows))
}

//用零到四格表示落点的资源丰度。
#[derive(Debug, Clone, Copy)]
pub struct SiteRatings {
    pub terrain_label: &'static str,
    pub terrain_desc: &'static str,
    pub vegetation: u8,
    pub wildlife: u8,
    pub minerals: u8,
    pub flat_score: u8,
}

impl SiteRatings {
    pub fn veg_word(self) -> &'static str {
        match self.vegetation {
            0 => "寸草不生",
            1 => "稀疏",
            2 => "适中",
            3 => "茂密",
            _ => "郁郁葱葱",
        }
    }

    pub fn wildlife_word(self) -> &'static str {
        match self.wildlife {
            0 => "荒凉",
            1 => "稀少",
            2 => "常见",
            3 => "丰富",
            _ => "繁盛",
        }
    }

    pub fn mineral_word(self) -> &'static str {
        match self.minerals {
            0 => "匮乏",
            1 => "稀疏",
            2 => "较少",
            3 => "常见",
            _ => "富饶",
        }
    }
}

//从世界蓝图生成选址地图的等高线预览。
pub struct WorldMapPreview {
    pub width: usize,
    pub height: usize,
    pub side: usize,
    pub rgba: Vec<u8>,
    heights: Vec<i32>,
    kinds: Vec<TerrainKind>,
    land: Vec<TerrainKind>,
    forest: Vec<u8>,
    biome: BiomeKind,
    peak_threshold: i32,
}

//平原、丘陵和山地的兽群权重来自选址地图。
pub(crate) fn wildlife_density(plains: f32, hills: f32, mountains: f32) -> f32 {
    plains + hills * 1.1 + mountains * 0.1
}

impl WorldMapPreview {
    //选址图与落地使用同一份植被、地形定义和种子。
    pub fn generate(cfg: &EmbarkConfig, palette: &BiomePalette, resources: &sh_assets::defs::ResourceCatalog) -> Result<Self, String> {
        let bp = VanillaWorldBlueprint::generate(cfg, resources)?;
        let biome = bp.biome;
        let profile = bp.profile;
        let w = FEAT_W;
        let h = bp.rows;
        let mut heights = bp.elevation_map.clone();
        let mut kinds = vec![TerrainKind::Plains; w * h];
        let mut forest = vec![0u8; w * h];
        let mut rgba = vec![0u8; w * h * 4];

        for i in 0..w * h {
            let feat = bp.feature_map[i];
            let elev = bp.elevation_map[i];
            if feat == FeatureCell::Void {
                heights[i] = -1;
            } else if feat.is_water() {
                kinds[i] = TerrainKind::Water;
                let depth = if matches!(feat, FeatureCell::WaterDeep) {
                    profile.water_depth[1]
                } else {
                    profile.water_depth[0]
                };
                heights[i] = elev - depth;
            } else {
                kinds[i] = bp.terrain_kind_of(elev);
                forest[i] = feat.forest_density();
            }
        }

        //按地形高度、水域和植被绘制选址地图。
        let tree_rgb: [u8; 3] = match biome.climate {
            Climate::Temperate => [38, 72, 44],
            Climate::Desert => [94, 122, 58],
            Climate::Arctic => [46, 86, 84],
        };
        let plains_max = profile.plains_max();
        let hill_base = profile.hill_base();

        for py in 0..h {
            for px in 0..w {
                let i = px + py * w;
                let elev = bp.elevation_map[i];
                let feat = bp.feature_map[i];
                let kind = kinds[i];
                let left_i = px.saturating_sub(1) + py * w;
                let up_i = px + py.saturating_sub(1) * w;
                let contour = bp.elevation_map[i] != bp.elevation_map[left_i]
                    || bp.elevation_map[i] != bp.elevation_map[up_i]
                    || feat.is_water() != bp.feature_map[left_i].is_water()
                    || feat.is_water() != bp.feature_map[up_i].is_water();

                if feat == FeatureCell::Void {
                    rgba[i * 4..i * 4 + 4].copy_from_slice(&[216, 233, 245, 255]);
                    continue;
                }
                let mut rgb = match kind {
                    TerrainKind::Water => match feat {
                        FeatureCell::WaterDeep if biome.slot >= 3 => palette.water_deep,
                        _ if biome.slot >= 3 => palette.water_shallow,
                        FeatureCell::WaterDeep => [16, 152, 224],
                        _ => [28, 191, 255],
                    },
                    TerrainKind::Plains => {
                        if elev < plains_max {
                            palette.dirt
                        } else {
                            palette.grass
                        }
                    }
                    TerrainKind::Foothills => {
                        if elev <= hill_base {
                            palette.grass_hills
                        } else {
                            palette.grass_hills_edge_1
                        }
                    }
                    TerrainKind::Mountains => palette.rock_layers[profile.rock_layer_index(elev)],
                };

                //在地图上叠加树冠，绿洲和冰湖周围沿岸聚林。
                let fd = forest[i];
                if fd > 0 && !contour {
                    let pat = ((px * 7 + py * 13) ^ (px * 3)) & 7;
                    let draw_tree = match fd {
                        4 => pat < 6,
                        3 => pat < 5,
                        2 => pat < 3,
                        _ => pat < 2,
                    };
                    if draw_tree {
                        rgb = tree_rgb;
                    }
                }

                if contour {
                    rgb = [
                        (rgb[0] as f32 * 0.74) as u8,
                        (rgb[1] as f32 * 0.74) as u8,
                        (rgb[2] as f32 * 0.74) as u8,
                    ];
                }

                let idx = i * 4;
                rgba[idx] = rgb[0];
                rgba[idx + 1] = rgb[1];
                rgba[idx + 2] = rgb[2];
                rgba[idx + 3] = 255;
            }
        }

        let peak_threshold = profile.foothills_max() + profile.mountains.step_size * 3;
        Ok(Self {
            width: w,
            height: h,
            side: bp.width(),
            rgba,
            heights,
            kinds,
            land: bp.elevation_map.iter().map(|&height| bp.terrain_kind_of(height)).collect(),
            forest,
            biome,
            peak_threshold,
        })
    }

    //预览框和实际建图共用落点舍入与边界约束。
    pub fn bounds(&self, norm: [f32; 2]) -> [[f32; 2]; 2] {
        let start = landing_offset(norm, self.side, self.height).as_vec2();
        let size = glam::Vec2::new(self.width as f32, self.height as f32) * FEATURE_BLOCK_SIZE as f32;
        [(start / size).to_array(), ((start + glam::Vec2::splat(self.side as f32)) / size).to_array()]
    }

    //评估所选落脚点周边区域的地形类型（平原/丘陵/山地/山峰/水域）与 0..=4 级资源评价
    pub fn evaluate_site(&self, norm: [f32; 2]) -> SiteRatings {
        let cx = (norm[0].clamp(0.0, 1.0) * self.width as f32) as i32;
        let cy = (norm[1].clamp(0.0, 1.0) * self.height as f32) as i32;
        let center_idx = (cx as usize).min(self.width - 1) + (cy as usize).min(self.height - 1) * self.width;
        let center_kind = self.kinds[center_idx];
        let center_elev = self.heights[center_idx];

        let mut plains = 0usize;
        let mut foothills = 0usize;
        let mut mountains = 0usize;
        //资源评分使用水体覆盖前的原始海拔。
        let mut forest_sum = 0usize;
        let mut total = 0usize;

        for dy in -4..=4 {
            for dx in -4..=4 {
                let x = cx + dx;
                let y = cy + dy;
                if x < 0 || y < 0 || x >= self.width as i32 || y >= self.height as i32 {
                    continue;
                }
                let idx = x as usize + y as usize * self.width;
                total += 1;
                if self.heights[idx] < 0 { continue; }
                forest_sum += usize::from(self.forest[idx] != 0);
                match self.land[idx] {
                    TerrainKind::Water => unreachable!(),
                    TerrainKind::Plains => plains += 1,
                    TerrainKind::Foothills => foothills += 1,
                    TerrainKind::Mountains => mountains += 1,
                }
            }
        }
        let t = total.max(1) as f32;
        let plains_r = plains as f32 / t;
        let hill_r = foothills as f32 / t;
        let mtn_r = mountains as f32 / t;
        let forest_avg = forest_sum as f32 / t;

        let (terrain_label, terrain_desc) = match (self.biome.climate, center_kind) {
            _ if center_elev < 0 => ("虚空", "这里没有地面，请选择邻近的岛屿落营。"),
            (Climate::Desert, TerrainKind::Water) => (
                "沙漠绿洲",
                "干热沙原中极为珍贵的绿洲水域，临近水岸利于引水农耕与采集仙人掌果。",
            ),
            (Climate::Desert, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                "赤岩高峰",
                "高耸风化的赤红岩峰，富含陶土、铜锡铁矿与石脉，易守难攻但林木稀少。",
            ),
            (Climate::Desert, TerrainKind::Mountains) => (
                "红砂峡谷",
                "层叠赤石崖壁与砂岩台地，矿藏与黏土储量丰厚，适合发展瑞亚陶艺与采矿。",
            ),
            (Climate::Desert, TerrainKind::Foothills) => (
                "赤土台地",
                "地势错落的沙漠低丘，兼顾红陶黏土、石料矿脉与开阔商道营地。",
            ),
            (Climate::Desert, TerrainKind::Plains) => (
                "广袤沙原",
                "平坦开阔的金色沙地与金合欢稀疏林地，利于规划大型沙漠集市与陶房。",
            ),
            (Climate::Arctic, TerrainKind::Water) => (
                "冰川冻湖",
                "寒风拂过的极地冰湖，湖岸林木与野生鹿群较集中，但冬季严寒刺骨。",
            ),
            (Climate::Arctic, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                "极地雪峰",
                "覆雪玄武岩险峰，蕴藏巨量矿石与建筑石材，是北境要塞的天然屏障。",
            ),
            (Climate::Arctic, TerrainKind::Mountains) => (
                "玄武冰山",
                "陡峭冷峻的雪岩山地，石料与矿脉极为充沛，适合北境石匠依托岩壁筑城。",
            ),
            (Climate::Arctic, TerrainKind::Foothills) => (
                "冻土丘陵",
                "覆雪冷杉与玄武岩阶地交织，兼顾木材、矿脉与野生猎物。",
            ),
            (Climate::Arctic, TerrainKind::Plains) => (
                "雪原苔原",
                "宽阔平坦的霜雪苔原与针叶林地，开局最易铺开营地与暖炉聚落。",
            ),
            (Climate::Temperate, TerrainKind::Water) => (
                "湖泊水域",
                "紧邻清澈湖岸，水源与野生动植物丰富，落脚点将自动选在临水高地。",
            ),
            (Climate::Temperate, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                "险峻山峰",
                "高耸的阶梯岩峰，裸露岩层蕴含海量石料与矿藏，适合打造要塞山城。",
            ),
            (Climate::Temperate, TerrainKind::Mountains) => (
                "层岩山地",
                "多级岩阶山地，石材与矿脉极为充沛，但建城平地与林木相对紧俏。",
            ),
            (Climate::Temperate, TerrainKind::Foothills) => (
                "阶梯丘陵",
                "高台草阶与山脚交错，兼具开阔建城台地、林木与石料矿藏，攻守平衡。",
            ),
            (Climate::Temperate, TerrainKind::Plains) => (
                "开阔平原",
                "宽广平坦的阶梯草甸与林地，土壤肥沃、建城空间极佳，最适合稳步扩张。",
            ),
        };

        //按树木密度、丘陵和山地分布估计林木、兽群和矿藏。
        let score = |density: f32| (density * 4.0).round().clamp(0.0, 4.0) as u8;
        let veg = score(forest_avg * 1.25);
        let wild = score(wildlife_density(plains_r, hill_r, mtn_r));
        let min = score(plains_r * 0.1 + hill_r * 0.4 + mtn_r);
        let flat_score = ((plains_r * 5.0).round().clamp(1.0, 5.0)) as u8;

        SiteRatings {
            terrain_label,
            terrain_desc,
            vegetation: veg,
            wildlife: wild,
            minerals: min,
            flat_score,
        }
    }
}
