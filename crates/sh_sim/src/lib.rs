pub mod ai;
pub mod buffs;
mod bulletin;
pub mod build_scheduler;
pub mod animal_work;
mod wildlife;
mod pets;
mod pet_combat;
pub use pet_combat::attack_pose as companion_attack_pose;
pub use pets::PetState;
pub mod building;
mod blueprint_site;
pub use blueprint_site::TemplateFootprint;
mod blueprint_fixtures;
pub use blueprint_fixtures::FixtureSupply;
mod blueprint_restock;
pub use blueprint_restock::{RestockGap, RestockOrder, SiteRestock};
pub use work_supplies::material_stock;
pub mod calendar;
pub mod campaigns;
mod campaigns_quests;
mod campaigns_tribute;
mod campaigns_orcs;
pub use campaigns_tribute::TributeProgress;
pub use campaigns_quests::amberstone::{ClanDispatch, ClanHousing};
mod campaigns_town;
pub use campaigns_town::TownStep;
mod campaigns_raids;
mod campaigns_wild;
mod campaigns_crypt;
pub mod campaigns_titan;
pub mod campaigns_visitors;
mod campaigns_step;
pub mod affix;
pub mod ailments;
pub mod combat;
mod orders;
pub use orders::{PatrolRoute, TownOrders};
mod melee;
mod medicine;
pub mod mechanical;
mod encounter_ground;
pub mod promotion_pickup;
mod promotion_rules;
pub use promotion_rules::{PromotionRequest, PromotionRequirement};
pub mod installation;
mod ladders;
pub mod crafting;
pub mod dev_ops;
pub mod ecology;
pub mod embark;
pub mod entity;
mod equipment;
pub use equipment::GearOption;
mod attributes;
pub mod farming;
pub mod planters;
pub mod activities;
pub mod titles;
pub mod alterations;
pub mod firepit;
#[cfg(test)]
mod gameplay_tests;
pub mod gm;
mod harvest;
pub use harvest::HarvestBlock;
mod hauling;
pub use hauling::DeliveryLocation;
pub mod hydrology;
mod geomancy;
mod golems;
pub use golems::DeployedGolem;
mod job_benefits;
mod job_experience;
pub mod job_perks;
mod tonics;
pub use tonics::TonicSource;
pub mod jobs;
pub mod mining;
mod trapping;
pub mod multiplayer;
mod manual_control;
pub mod nav;
pub mod pathfinder;
pub mod quests;
pub mod reembark;
mod territory;
pub mod work_supplies;
pub mod resources;
pub mod save;
pub mod save_types;
pub mod scheduler;
pub mod shop;
pub mod storage;
mod stress_battle;
pub mod stress_world;
pub mod survival;
pub(crate) mod survival_tasks;
mod teleport;
mod vines;
pub mod town;
pub mod tutorial;
pub mod traveler;
pub mod voxel_world;
pub mod walk;
pub mod orbital;
pub mod world;
pub mod weather_events;
pub mod treasure;
pub mod world_gameplay;
mod player_trade;
pub mod world_mp_ops;
pub mod world_systems;

pub use building::{
    BuildWorkKind, ConstructionPhase, ConstructionSite, LadderCell, PlacedFurniture, ScaffoldCell,
    SiteFixture, SiteVoxel,
};
pub use calendar::{DayLighting, GameCalendar};
pub use campaigns::{
    AmberstoneStage, CampKind, CampProp, CampaignState, EnemyCamp, GoblinWarStage, OrcWarStage,
    TitanGaryStage, TownBannerBuff,
};
pub use combat::{
    CombatParty, CombatProjectile, EquippedGear, GearSlot, GearSlotItem,
    HostileUnit, MonsterKind, PARTY_COLORS, PARTY_COUNT, PARTY_NAMES, PartyOrder, ProjectileKind,
};
pub use crafting::{
    CraftOrder, CraftOrderMode, CraftPlan, CraftRequest, PlannedCraft,
    RecipeCategory, ResolvedIngredient, ResolvedRecipe, WorkshopQueue, roll_item_quality, workshop_matches,
};
pub use dev_ops::{DevAction, DevAttribute, DevUnit};
pub use ecology::{
    BulletinItem, BulletinKind, CritterKind, LivestockAnimal, LivestockKind, PastureZone, PetAttackAnim,
    PetCombat, ShopItemOffer, TownProgression, TownUpgradeChoiceSpec, TraderVisit, WeatherKind,
    WildCritter,
};
pub use quests::{
    ActiveQuest, QuestObjective, QuestRequirement, QuestRequirementKind, QuestReward,
    RequirementProgress,
};
pub use embark::{
    CitizenGender, EmbarkConfig, GameModeKind, KingdomKind,
    RosterMember, SiteRatings, TraitId, WorldMapPreview,
};
pub use entity::{
    APPEARANCE_PRESETS, AnimState, Citizen, CitizenRace, CitizenTask, HeldTool,
    HumanAppearanceSpec, OutfitStyle, PropKind, WorldProp,
};
pub use farming::{
    FarmPlotCell, FarmPlotState, FarmWorkKind, FarmZone, FarmZoneStats,
};
pub use jobs::{JobId, WorkOrderFlags};
mod mod_state;
pub mod mod_maps;
pub mod mod_components;
pub mod mod_labels;
mod mod_needs;
pub use mod_needs::ConsumeNeed;
pub mod mod_combat;
mod mod_work;
pub use mod_work::{ModActivity, WorkIssue};
pub use mod_state::{ModState, ModTimer};
pub use mining::{MiningCell, MiningZone, StandaloneLadder, TrappingZone};
pub use trapping::{PatrolAccess, TrapTarget};
pub use multiplayer::{
    BlueprintMode, BlueprintPayload, ChatMessage, ConnectedPlayer, ConnectionState, DEFAULT_SERVER_PORT,
    HostPlayerAction, MAX_MULTIPLAYER_PLAYERS, MapSignalPing, MultiplayerSettings, PLAYER_COLORS,
    PlayerCommand, PlayerId, PlayerSet, PlayerTradeOffer,
};
pub use reembark::{
    ReEmbarkCitizen, ReEmbarkCrew, ReEmbarkItem, export_reembark_crew, list_reembark_crews,
};
pub use resources::{
    CombatEffect, DroppedItem, HarvestKind, HarvestNode, SimEvent, StockpileFilter, StockpileSlot,
    StockpileZone, TownInventory,
};
pub use save::{
    SAVE_FORMAT_VERSION, SaveSlotMeta, delete_save_slot, list_save_slots, load_world_from_slot,
    prepare_save_payload, write_save_files_atomic,
};
pub use save_types::WorldDomainSnapshot;
pub use sh_assets::defs::{CropCatalog, CropDef, CropId, ResourceCatalog, ResourceCategory, ResourceDef, ResourceId};
pub use sh_assets::palette::{BiomeKind, Season};
pub use stress_world::{StressColonyInit, StressScenario};
pub use survival::{
    BubbleKind, DailyImmigrationReport, HungerLevel, MoodBand, ThoughtEntry,
    compute_town_morale, compute_town_net_worth,
};
pub use town::{GrowingSapling, MAX_TOWNS, TownState};
pub use traveler::Traveler;
pub use voxel_world::{CHUNK_SIZE, VoxelMaterial, VoxelRayHit, VoxelWorld};
pub use world::GameWorld;
