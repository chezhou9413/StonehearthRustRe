use sh_assets::i18n as lang;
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
        log::warn!("{}", lang::trf("sim.embark.kingdom_lack_toponymic_root", &[format_args!("{}", data.kingdom_uri)]));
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
            KingdomKind::Ascendancy => lang::tr("sim.embark.ascendancy"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.rayya_s_children"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.northern_alliance_2"),
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => lang::tr("sim.embark.kingdom_dominance"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.son_rhea"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.northern_alliance"),
        }
    }

    pub fn story_post_text(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => lang::tr("sim.embark.pioneers_carpenter_axes_farmers_determined"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.merchants_pottery_bearing_red_pottery"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.hunters_stoners_will_afraid_snow"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => lang::tr("sim.embark.specializing_wood_construction_productive_agricu"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.s_great_place_live_desert"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.he_s_good_bow_arrow"),
        }
    }

    pub fn quote(self) -> &'static str {
        match self {
            KingdomKind::Ascendancy => lang::tr("sim.embark.hammer_constant_heart_wilderness_will"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.sand_dunes_will_bury_their"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.cold_wind_grinds_arrows_campfire"),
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
            KingdomKind::Ascendancy => lang::tr("sim.embark.self_intended_carpenter_saw_oak"),
            KingdomKind::RayyasChildren => lang::tr("sim.embark.bring_own_pottery_knife_clay"),
            KingdomKind::NorthernAlliance => lang::tr("sim.embark.slicing_rocksmith_stone_body_polar"),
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

    pub fn default_town_names(self) -> [&'static str; 5] {
        match self {
            KingdomKind::Ascendancy => [lang::tr("sim.embark.oak_creek"), lang::tr("sim.embark.morning_fireplace"), lang::tr("sim.embark.green_grass_highlands"), lang::tr("sim.embark.white_rock"), lang::tr("sim.embark.emerald_guard")],
            KingdomKind::RayyasChildren => [lang::tr("sim.embark.oasis_gold_sand"), lang::tr("sim.embark.ta_hong_fair"), lang::tr("sim.embark.sunset_merchant"), lang::tr("sim.embark.amber_springs"), lang::tr("sim.embark.new_moon_valley")],
            KingdomKind::NorthernAlliance => [lang::tr("sim.embark.frozen_quest"), lang::tr("sim.embark.auroral_heater"), lang::tr("sim.embark.white_wolf_s_mouth"), lang::tr("sim.embark.glacier_outpost"), lang::tr("sim.embark.rindong_harbor")],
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
            GameModeKind::Peaceful => lang::tr("sim.embark.peace_model"),
            GameModeKind::Normal => lang::tr("sim.embark.normal_mode"),
            GameModeKind::Hard => lang::tr("sim.embark.difficult_mode"),
        }
    }

    pub fn story_phrase(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => lang::tr("sim.embark.journey_peace_quiet_focus_architecture"),
            GameModeKind::Normal => lang::tr("sim.embark.process_opportunity_unknown_standards"),
            GameModeKind::Hard => lang::tr("sim.embark.scarcity_resources_frightful_survival_test"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            GameModeKind::Peaceful => lang::tr("sim.embark.focus_town_planning_design_construction"),
            GameModeKind::Normal => lang::tr("sim.embark.original_edition_recommends_balanced_experience"),
            GameModeKind::Hard => lang::tr("sim.embark.increased_scarcity_field_resources_testing"),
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
            LoadoutKind::FoodForDays => lang::tr("sim.embark.adequate_rations_food_days"),
            LoadoutKind::MerchantCaravan => lang::tr("sim.embark.mercant_caravan"),
            LoadoutKind::MoneySolvesAllProblems => lang::tr("sim.embark.money_solves_all"),
            LoadoutKind::HuntingParty => lang::tr("sim.embark.hunting_party"),
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            LoadoutKind::FoodForDays => lang::tr("sim.embark.farmer_s_shovel_rich_fruit"),
            LoadoutKind::MerchantCaravan => lang::tr("sim.embark.carrying_basic_materials_multi_purpose"),
            LoadoutKind::MoneySolvesAllProblems => lang::tr("sim.embark.carry_gold_coins_rare_silk"),
            LoadoutKind::HuntingParty => lang::tr("sim.embark.northern_alliance_s_classic_expedition"),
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

    pub fn items(self) -> Vec<LoadoutItemSpec> {
        match self {
            LoadoutKind::FoodForDays => vec![
                LoadoutItemSpec { name: lang::tr("sim.embark.farmer_s_shovel"), icon_path: "stonehearth/data/loadouts/images/items/farmer_hoe.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.berries"), icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 20, drop_resource_key: Some("berry") },
                LoadoutItemSpec { name: lang::tr("sim.embark.basket_carrots"), icon_path: "stonehearth/data/loadouts/images/items/carrot_basket.png", amount: 10, drop_resource_key: Some("carrot") },
                LoadoutItemSpec { name: lang::tr("sim.embark.rabbit_dry"), icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 10, drop_resource_key: Some("stonehearth:rabbit_jerky") },
            ],
            LoadoutKind::MerchantCaravan => vec![
                LoadoutItemSpec { name: lang::tr("sim.embark.hunter_s_knife"), icon_path: "stonehearth/data/loadouts/images/items/trapper_knife.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.guard_sword"), icon_path: "stonehearth/data/loadouts/images/items/wooden_sword.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.herbal_pharmacist_s_staff"), icon_path: "stonehearth/data/loadouts/images/items/herbalist_staff.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.berries"), icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 10, drop_resource_key: Some("berry") },
            ],
            LoadoutKind::MoneySolvesAllProblems => vec![
                LoadoutItemSpec { name: lang::tr("sim.embark.weasel_hammer"), icon_path: "stonehearth/data/loadouts/images/items/weaver_spindle.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.berries"), icon_path: "stonehearth/data/loadouts/images/items/berry_basket.png", amount: 12, drop_resource_key: Some("berry") },
                LoadoutItemSpec { name: lang::tr("sim.embark.rabbit_dry"), icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 6, drop_resource_key: Some("stonehearth:rabbit_jerky") },
            ],
            LoadoutKind::HuntingParty => vec![
                LoadoutItemSpec { name: lang::tr("sim.embark.hunter_s_bow"), icon_path: "stonehearth/data/loadouts/images/items/archer_bow.png", amount: 2, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.chef_s_wooden_spoon"), icon_path: "stonehearth/data/loadouts/images/items/cook_spoon.png", amount: 1, drop_resource_key: None },
                LoadoutItemSpec { name: lang::tr("sim.embark.rabbit_dry"), icon_path: "stonehearth/data/loadouts/images/items/jerky.png", amount: 15, drop_resource_key: Some("stonehearth:rabbit_jerky") },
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
            CitizenGender::Male => lang::tr("sim.embark.men"),
            CitizenGender::Female => lang::tr("sim.embark.women"),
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
            TraitId::GreenThumb => lang::tr("sim.embark.green_thumb"),
            TraitId::PackMule => lang::tr("sim.embark.he_s_heavyweight"),
            TraitId::Featherweight => lang::tr("sim.embark.he_s_light_swallow"),
            TraitId::Optimistic => lang::tr("sim.embark.s_very_optimistic"),
            TraitId::Courageous => lang::tr("sim.embark.courageless"),
            TraitId::Gourmand => lang::tr("sim.embark.food_eating"),
            TraitId::PassionFarmer => lang::tr("sim.embark.love_farming"),
            TraitId::PassionCarpenter => lang::tr("sim.embark.i_love_carpentry"),
            TraitId::PassionWorker => lang::tr("sim.embark.hard_work"),
            TraitId::PassionMason => lang::tr("sim.embark.i_love_stone"),
            TraitId::HeartOfACrafter => lang::tr("sim.embark.heart_craftsman"),
            TraitId::AnimalCompanion => lang::tr("sim.embark.friends_animals"),
            TraitId::Stoic => lang::tr("sim.embark.stay_strong"),
            TraitId::Excitable => lang::tr("sim.embark.passions"),
            TraitId::Gregarious => lang::tr("sim.embark.let_s_talk_together"),
            TraitId::NightOwl => lang::tr("sim.embark.nightcat"),
        }
    }

    //开局面板和居民卡使用同一组特质说明。
    pub fn description(self) -> &'static str {
        match self {
            TraitId::GreenThumb => lang::tr("sim.embark.s_fun_harvest_plants_clean"),
            TraitId::PackMule => lang::tr("sim.embark.wearing_faster_moving_faster"),
            TraitId::Featherweight => lang::tr("sim.embark.increase_speed_movement_multiply_speed"),
            TraitId::Optimistic => lang::tr("sim.embark.s_easy_see_good_side"),
            TraitId::Courageous => lang::tr("sim.embark.i_m_proud_here_defend"),
            TraitId::Gourmand => lang::tr("sim.embark.i_m_glad_i_m"),
            TraitId::PassionFarmer => lang::tr("sim.embark.i_love_farming_i_ll"),
            TraitId::PassionCarpenter => lang::tr("sim.embark.i_love_carpenters_i_ll"),
            TraitId::PassionWorker => lang::tr("sim.embark.enjoying_all_kinds_chores_makes"),
            TraitId::PassionMason => lang::tr("sim.embark.s_more_fun_stoner_than"),
            TraitId::HeartOfACrafter => lang::tr("sim.embark.s_lot_success_when_make"),
            TraitId::AnimalCompanion => lang::tr("sim.embark.he_came_town_faithful_little"),
            TraitId::Stoic => lang::tr("sim.embark.s_calm_less_extreme_pleasure"),
            TraitId::Excitable => lang::tr("sim.embark.easier_get_excited_faster_change"),
            TraitId::Gregarious => lang::tr("sim.embark.i_like_talking_people_i"),
            TraitId::NightOwl => lang::tr("sim.embark.likes_spend_night_night_rest"),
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
    //开局生成和手动切换时同步种族限定的性别。
    pub fn set_race(&mut self, race: CitizenRace, data: &VanillaData) {
        self.race = race;
        if race.female_only(data) {
            self.gender = CitizenGender::Female;
            self.face_hair = 0;
            self.option_locks.face_hair = false;
        }
    }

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

    //按选定的种族计算开局属性。
    pub fn initial_attributes(&self, resources: &sh_assets::defs::ResourceCatalog) -> [u8; 3] {
        self.race.attributes(resources, [self.mind, self.body, self.spirit])
    }

    //名册预览使用与落营相同的身体属性。
    pub fn computed_move_speed(&self, resources: &sh_assets::defs::ResourceCatalog) -> f32 {
        let effects = crate::entity::TraitEffects::collect(resources, &self.traits, &self.extra_traits);
        Self::move_speed_for_body(self.initial_attributes(resources)[1]) * effects.speed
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
            kingdom: *KingdomKind::ALL.get(kingdom as usize).ok_or(lang::tr("sim.embark.royal_number_invalid"))?,
            biome: resources.biomes.get(biome as usize).ok_or(lang::tr("sim.embark.eco_number_invalid"))?.kind,
            game_mode: *GameModeKind::ALL.get(mode as usize).ok_or(lang::tr("sim.embark.difficulty_number_invalid"))?,
            starting_season: *Season::ALL.get(season as usize).ok_or(lang::tr("sim.embark.season_number_invalid"))?,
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
            town_name: lang::tr("sim.embark.oak_creek").to_string(),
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
        let roles = [lang::tr("sim.embark.farmer"), lang::tr("sim.embark.carpenter_apprentice"), lang::tr("sim.embark.land_masons"), lang::tr("sim.embark.lumberjacks"), lang::tr("sim.embark.logistics_porters")];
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
            let race = if profile.residents.is_empty() { profile.race } else {
                profile.residents[self.next_u32() as usize % profile.residents.len()]
            };
            m.set_race(race, v);
            m.name = lang::resolve_text(&profile.names[self.next_u32() as usize % profile.names.len()]);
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
                self.town_name = lang::resolve_text(&profile.towns[self.next_u32() as usize % profile.towns.len()]);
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
        const MALE_FIRST: &[&str] = &["sim.embark.alan", "sim.embark.thomas", "sim.embark.gareth", "sim.embark.lucas", "sim.embark.oliver", "sim.embark.robin", "sim.embark.martin", "sim.embark.silas", "sim.embark.brandon", "sim.embark.henry"];
        const FEMALE_FIRST: &[&str] = &["sim.embark.lillian", "sim.embark.emily", "sim.embark.clara", "sim.embark.marta", "sim.embark.eve", "sim.embark.rosa", "sim.embark.helen", "sim.embark.freya", "sim.embark.nora", "sim.embark.sophie"];
        const LAST_NAMES: &[&str] = &["sim.embark.oaks", "sim.embark.valley", "sim.embark.rock_hammer", "sim.embark.mak_ho", "sim.embark.morningstar", "sim.embark.pinewood", "sim.embark.warmer", "sim.embark.river", "sim.embark.anvil", "sim.embark.kimmy"];

        let gender = gender.unwrap_or_else(|| if (self.next_u32() & 1) == 0 {
            CitizenGender::Male
        } else {
            CitizenGender::Female
        });
        let first_pool = match gender {
            CitizenGender::Male => MALE_FIRST,
            CitizenGender::Female => FEMALE_FIRST,
        };
        let f = lang::tr(first_pool[(self.next_u32() as usize) % first_pool.len()]);
        let l = lang::tr(LAST_NAMES[(self.next_u32() as usize) % LAST_NAMES.len()]);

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
            name: lang::trf("sim.embark.full_name", &[format_args!("{f}"), format_args!("{l}")]),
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
            0 => lang::tr("sim.embark.we_re_gonna_make"),
            1 => lang::tr("sim.embark.rare"),
            2 => lang::tr("sim.embark.medium"),
            3 => lang::tr("sim.embark.mong_hak"),
            _ => lang::tr("sim.embark.s_so_sad"),
        }
    }

    pub fn wildlife_word(self) -> &'static str {
        match self.wildlife {
            0 => lang::tr("sim.embark.s_cold"),
            1 => lang::tr("sim.embark.rare_2"),
            2 => lang::tr("sim.embark.common"),
            3 => lang::tr("sim.embark.rich_3"),
            _ => lang::tr("sim.embark.rich_2"),
        }
    }

    pub fn mineral_word(self) -> &'static str {
        match self.minerals {
            0 => lang::tr("sim.embark.lack"),
            1 => lang::tr("sim.embark.rare"),
            2 => lang::tr("sim.embark.less"),
            3 => lang::tr("sim.embark.common"),
            _ => lang::tr("sim.embark.rich"),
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
            _ if center_elev < 0 => (lang::tr("sim.embark.empty"), lang::tr("sim.embark.s_ground_here_please_choose")),
            (Climate::Desert, TerrainKind::Water) => (
                lang::tr("sim.embark.oasis_desert"),
                lang::tr("sim.embark.most_precious_oasis_dry_sand"),
            ),
            (Climate::Desert, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                lang::tr("sim.embark.red_rock_peak"),
                lang::tr("sim.embark.high_temperature_red_rock_peaks"),
            ),
            (Climate::Desert, TerrainKind::Mountains) => (
                lang::tr("sim.embark.red_sand_canyon"),
                lang::tr("sim.embark.layer_rock_sandy_cliffs_rich"),
            ),
            (Climate::Desert, TerrainKind::Foothills) => (
                lang::tr("sim.embark.red_earth"),
                lang::tr("sim.embark.desert_middle_nowhere_taking_account"),
            ),
            (Climate::Desert, TerrainKind::Plains) => (
                lang::tr("sim.embark.guangjishahara"),
                lang::tr("sim.embark.smooth_wide_sand_gold_sand"),
            ),
            (Climate::Arctic, TerrainKind::Water) => (
                lang::tr("sim.embark.frozen_glacier_lake"),
                lang::tr("sim.embark.cold_winds_polar_ice_lakes"),
            ),
            (Climate::Arctic, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                lang::tr("sim.embark.polar_snow_peaks"),
                lang::tr("sim.embark.scattered_snow_rock_huge_deposits"),
            ),
            (Climate::Arctic, TerrainKind::Mountains) => (
                lang::tr("sim.embark.hyuk_mu_ice_mountain"),
                lang::tr("sim.embark.steep_cold_snowhills_rock_mineral"),
            ),
            (Climate::Arctic, TerrainKind::Foothills) => (
                lang::tr("sim.embark.frozen_earth_hills"),
                lang::tr("sim.embark.shoals_basalts_interwoven_combining_wood"),
            ),
            (Climate::Arctic, TerrainKind::Plains) => (
                lang::tr("sim.embark.tundra_snow"),
                lang::tr("sim.embark.broad_flat_tundra_cuisine_woodland"),
            ),
            (Climate::Temperate, TerrainKind::Water) => (
                lang::tr("sim.embark.lakes_waters"),
                lang::tr("sim.embark.near_banks_clear_lakes_water"),
            ),
            (Climate::Temperate, TerrainKind::Mountains) if center_elev >= self.peak_threshold => (
                lang::tr("sim.embark.mountain_danger"),
                lang::tr("sim.embark.high_stairwell_rock_peaks_bare"),
            ),
            (Climate::Temperate, TerrainKind::Mountains) => (
                lang::tr("sim.embark.terrain_rock_mountain"),
                lang::tr("sim.embark.s_lot_rocks_veins_mountains"),
            ),
            (Climate::Temperate, TerrainKind::Foothills) => (
                lang::tr("sim.embark.steps_hills"),
                lang::tr("sim.embark.high_grass_steps_intersect_foot"),
            ),
            (Climate::Temperate, TerrainKind::Plains) => (
                lang::tr("sim.embark.open_plain"),
                lang::tr("sim.embark.broad_flat_steps_grassland_woodland"),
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
