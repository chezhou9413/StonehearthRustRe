use crate::i18n as lang;
use std::collections::HashMap;

use glam::{IVec2, IVec3, Vec3};
use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceCategory, ResourceDef, ResourceId};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vanilla::constants::extract_material_tags;
use crate::vanilla::materials::{MaterialMask, MaterialRegistry};
use crate::vfs::ModVfs;

mod golem;
mod equipment;
pub(in crate::vanilla) use equipment::bonuses as equipment_bonuses;
pub use equipment::{EquipmentModels, GearBonuses, GearRecovery, HitEffect, Rebuke, WeaponHit};
mod attachments;
pub use attachments::{Attachments, Pavise, WorkTool};
mod gizmo;
pub use gizmo::{GizmoProjectile, SiegeGizmoSpec, SiegeSlot, TrapEffect, VolleySpec};
mod ward;
pub use ward::TitanWardSpec;
mod workshop;
pub use golem::{GolemJob, GolemSpec};
pub use workshop::WorkshopSpec;

//增益 buff 的只读展示：名称和效果说明（悬停显示）。
#[derive(Debug, Clone)]
pub struct BuffInfo {
    pub name: String,
    pub description: String,
}

//直接食用或从容器分装的食物。
#[derive(Debug, Clone)]
pub struct FoodSpec {
    pub diet: MaterialMask,
    //容器分出的实际餐食名称，整件食用沿用物品名称。
    pub serving_name: Option<String>,
    //餐盘、切片等单份模型，整件食用时沿用物品本身。
    pub serving_qb: Option<String>,
    //只有居民分餐使用动作，宠物直接取食或整件吃掉的物品不需要。
    pub serving_effect: Option<String>,
    pub servings: u16,
    pub stacks_per_serving: u16,
    pub satisfaction: f32,
    pub chair_satisfaction: f32,
    pub pet_satisfaction: f32,
    //席地与坐椅动作分别读取单份食物的循环次数，缺省时使用核心包规则。
    pub effect_loops: [Option<u8>; 2],
    pub quality_tier: u8,
    //单份食物的增益 buff（名称和效果说明），只读展示用，不参与进食规则。
    pub applied_buffs: Vec<BuffInfo>,
}

//ACE 饮料容器/单份饮料的只读展示数据，与进食系统完全隔离。
#[derive(Debug, Clone)]
pub struct DrinkSpec {
    pub servings: u16,
    pub stacks_per_serving: u16,
    pub satisfaction: f32,
    pub chair_satisfaction: f32,
    pub quality_tier: u8,
    pub applied_buffs: Vec<BuffInfo>,
}

impl ResourceDef {
    //用餐提示和日记展示居民真正吃到的那份食物。
    pub fn serving_name(&self) -> &str {
        self.meta.food.as_ref().and_then(|food| food.serving_name.as_deref()).unwrap_or(&self.display_name)
    }
}

//箱柜的容量、筛选和实物展示由储存组件指定。
#[derive(Debug, Clone)]
pub struct StorageSpec {
    pub decay_tags: Vec<String>,
    pub decay_rate: f32,
    pub capacity: usize,
    pub is_input_bin: bool,
    pub public: bool,
    pub sale_storage: bool,
    pub is_output_box: bool,
    pub is_pet_bowl: bool,
    pub single_filter: bool,
    pub filter_list: u16,
    pub limit_all: bool,
    pub default_filters: Option<Vec<u16>>,
    pub fixed_filter: bool,
    pub display: Option<StorageDisplay>,
}

//只读取声明展示内容的容器所用的骨架和待机动作。
#[derive(Debug, Clone)]
pub struct StorageDisplay {
    pub rig: String,
    pub idle: String,
}

// 灯具与照明附加属性（来自 stonehearth:lamp / stonehearth:firepit）
#[derive(Debug, Clone)]
pub struct LampSpec {
    pub light_policy: String,
    pub light_effect: Option<String>,
    pub light_origin: Vec3,
    pub light_radius: f32,
    pub is_firepit: bool,
}

//普通配件保留原始小数边界，植株直接按朝向取栽下后的碰撞范围。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub(crate) enum FixtureRegions {
    Boxes(Vec<(Vec3, Vec3)>),
    Plant(Box<[(Vec3, Vec3); 4]>),
}

//可放置家具与建筑配件属性。
#[derive(Debug, Clone)]
pub struct FurnitureSpec {
    pub placed_qb: String,
    pub placed_layers: Vec<String>,
    pub mount_offset: Vec3,
    pub mounted_qb: Option<String>,
    pub model_origin: Vec3,
    //没有骨架的偏心模型直接使用实体定义的挂点。
    pub static_pivot: bool,
    pub model_yaw: f32,
    pub placement_arrow_degrees: i32,
    pub wall_sign: bool,
    pub placeable_on_ground: bool,
    pub placeable_on_walls: bool,
    pub placeable_on_windows: bool,
    pub wall_mount_at_base: bool,
    pub is_window: bool,
    pub hide_placement_ui: bool,
    pub build_on_site: bool,
    //围栏段长度，以及是否为立柱或门。
    pub fence: Option<(i32, bool)>,
    pub planter_type: Option<usize>,
    pub hide_move_ui: bool,
    pub hide_undeploy_ui: bool,
    pub safety_point: bool,
    pub is_bed: bool,
    pub is_pet_bed: bool,
    pub pasture_bed: Option<super::pasture::PastureBed>,
    pub floor_decor: bool,
    pub priority_care: bool,
    pub sleeping_cover: u8,
    pub bed_score: f32,
    pub shelter_threshold: u8,
    pub is_chair: bool,
    pub is_table: bool,
    pub is_portal: bool,
    pub door: Option<super::fixtures::DoorSpec>,
    //门、窗与带攻城组件的围墙共用耐久和维修工时。
    pub barrier: Option<super::fixtures::FixtureDurability>,
    pub blocks_walk: bool,
    pub footprint: IVec3,
    pub collision_min: IVec3,
    pub collision_max: IVec3,
    //摆放检查保留各段碰撞盒及模型的体素旋转中心。
    pub(crate) regions: FixtureRegions,
    pub(crate) region_origin: Vec3,
    pub workshop: Option<WorkshopSpec>,
    //空桶等设备由装填选项指定操作职业，不一定带工作台组件。
    pub fill_job: Option<String>,
    pub refill_inputs: Vec<String>,
    pub portal_cut: Option<(IVec2, IVec2)>,
    //由实体 render_info 的 color_map 与 material_maps 合成的颜色替换和透明/发光样式。
    pub material_remap: Option<crate::color_map::MaterialRemap>,
}

//主手、护甲与职业服装的装备属性。
#[derive(Debug, Clone)]
pub struct EquipmentSpec {
    pub rebuke: Option<Rebuke>,
    pub on_hit: Option<WeaponHit>,
    pub melee: Vec<super::jobs::MeleeAction>,
    pub defenses: Vec<super::jobs::DefenseAction>,
    pub slot: String,
    pub healing: Option<super::jobs::HealingItem>,
    pub military_score: u32,
    pub equipped_qb: String,
    pub models: EquipmentModels,
    pub attachments: Attachments,
    pub ilevel: f32,
    pub no_drop: bool,
    pub destroy_on_drop: bool,
    pub bonuses: GearBonuses,
    pub recovery: Option<GearRecovery>,
    pub blocks_offhand: bool,
    pub blocks_helmet: bool,
    pub seasonal_values: [f32; 4],
    pub equip_effect: Option<String>,
    pub held_effect: Option<String>,
    pub roles: Vec<String>,
    pub equipment_types: Vec<String>,
    pub required_job_level: u8,
    pub base_damage: f32,
    pub range: f32,
    pub projectile: Option<super::jobs::FlightSpec>,
    pub base_armor: f32,
}

//草药师按动作次数完成一次用药，意志与生命分别结算。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConsumableHealSpec {
    pub work_units: u32,
    pub cures: super::medicine::Ranks,
    pub required_level: u8,
    pub doses: Box<[super::medicine::Dose; 4]>,
    //普通、精良、优秀和大师品质在装载时分别确定生命、意志恢复量。
    amounts: [[f32; 2]; 4],
}

impl ConsumableHealSpec {
    //倒地者只恢复意志，药效专长仅对生命值生效。
    pub fn effect(&self, quality: u8, downed: bool, multiplier: f32) -> f32 {
        let [health, guts] = self.amounts[usize::from(quality) - 1];
        if downed { guts } else { (health * multiplier).floor() }
    }
}

//商队出售的宠物与捕兽者收养的动物共用属性定义。
#[derive(Debug, Clone)]
pub struct PetSpec {
    pub profile: super::animal_products::PetDiet,
    pub models: Vec<String>,
}

//物品实体的数值和行为配置。
#[derive(Debug, Clone, Default)]
pub struct ItemMeta {
    pub pet: Option<PetSpec>,
    pub golem: Option<GolemSpec>,
    pub geomancy: Option<super::geomancy::Geomancy>,
    pub terrain_shape: Option<std::sync::Arc<super::geomancy::TerrainShape>>,
    pub summon_stone: bool,
    pub open_loot: bool,
    pub auto_patrol: bool,
    pub traveler_attraction: bool,
    pub player_market_stall: bool,
    pub reembark_version: Option<String>,
    pub town_bonus: Option<String>,
    pub marks_territory: bool,
    pub traveler_gift: bool,
    pub material_mask: MaterialMask,
    pub extra_tags: Vec<u16>,
    pub herb_properties: Option<Box<str>>,
    pub stockpile_mask: u128,
    pub input_filters: Vec<u16>,
    pub net_worth_gold: u32,
    pub has_gold_value: bool,
    pub counts_toward_net_worth: bool,
    pub appeal: f32,
    pub likeable: bool,
    pub max_stacks: u16,
    pub shop_buyable: bool,
    pub shop_sellable: bool,
    pub shopkeeper_level: u8,
    pub rarity: String,
    pub raw_category: String,
    pub variable_quality: bool,
    pub talisman_job: Option<String>,
    pub food: Option<FoodSpec>,
    //饮品按独立需求取用，不计入口粮。
    pub drink: Option<DrinkSpec>,
    pub decay: Option<Box<super::decay::DecaySpec>>,
    pub storage: Option<StorageSpec>,
    pub furniture: Option<FurnitureSpec>,
    pub equipment: Option<EquipmentSpec>,
    pub consumable_heal: Option<ConsumableHealSpec>,
    //增益类药剂（补药/灵药）的 buff（名称和效果说明）与治疗量，只读展示用。
    pub tonic_buffs: Vec<BuffInfo>,
    pub tonic_heal: Option<f32>,
    pub unlock_crop: Option<String>,
    pub siege_gizmo: Option<Box<SiegeGizmoSpec>>,
    pub turret_base: bool,
    //空炮座默认装填成哪种炮台（由装填绑定表反查），用于面板预览伤害、射程和弹药。
    pub turret_base_target: Option<ResourceId>,
    pub titan_ward: Option<Box<TitanWardSpec>>,
    pub lamp: Option<LampSpec>,
}

//先登记明确指定的实物和短键，再从其余实体中收录物品。
pub fn build_unified_resources(
    vfs: &ModVfs,
    registry: &ModRegistry,
    materials: &mut MaterialRegistry,
    item_order: &[String],
) -> crate::error::Result<ResourceCatalog> {
    let mut items: Vec<ResourceDef> = Vec::new();
    let mut key_to_id: HashMap<String, ResourceId> = HashMap::new();
    let mut uri_to_id: HashMap<String, ResourceId> = HashMap::new();
    let next_id = |index| u16::try_from(index).map(ResourceId).map_err(|_| {
        crate::error::AssetError::Definition(lang::tr("assets.vanilla.resource_id_limit").into())
    });

    //先读核心 Mod 的物品表，短键和扩展物品使用相同的目录。
    let doc = registry.load_merged_json(vfs, "sh_core:resources")?;
    let map = doc.get("resources").and_then(Value::as_object)
        .ok_or_else(|| crate::error::AssetError::Definition(lang::tr("assets.vanilla.sh_core_resources_missing_resourcees").into()))?;
    {
        let mut entries: Vec<(i32, &String, &Value)> = map
            .iter()
            .map(|(k, v)| (v.get("ordinal").and_then(|x| x.as_i64()).unwrap_or(100) as i32, k, v))
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));

        for (ord, key, val) in entries {
            let uri = val["uri"].as_str().unwrap_or(key);
            let id = next_id(items.len())?;
            let def = parse_item_alias(vfs, registry, materials, uri, key, ord, id)
                .ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.cannot_read_articles_models", &[format_args!("{uri}")])))?;
            if val["golem"] == true && (def.meta.golem.is_none() || def.meta.furniture.is_none()) {
                return Err(crate::error::AssetError::Definition(lang::trf("assets.vanilla.valid_definition_check_model_occupational", &[format_args!("{uri}")])));
            }
            if uri_to_id.insert(def.uri.clone(), id).is_some() {
                return Err(crate::error::AssetError::Definition(format!("基础物品 URI 重复，{}", def.uri)));
            }
            items.push(def);
        }
    }

    //种子、树苗和受精蛋都是实物，按完整别名区分不同物种。
    let fixed = items.len();
    let mut alias_list: Vec<_> = registry
        .aliases_iter()
        .filter_map(|(alias, path)| {
            if uri_to_id.contains_key(alias) { return None; }
            let tree_item = alias.contains(":trees:") && (alias.ends_with(":seed") || alias.ends_with(":sapling"));
            let regular = is_candidate_item_alias(alias, path);
            let hatchable = alias.ends_with(":egg:fertilized");
            (regular || tree_item || hatchable).then_some((hatchable, tree_item && !regular, alias))
        })
        .collect();
    alias_list.sort_unstable();

    let mut ord_seq = 1000i32;
    for (hatchable, tree_item, alias) in alias_list {
        ord_seq += 1;
        //种子、受精蛋以及同名短键使用完整标识，避免存档和交易混淆职业信物。
        let short = alias.rsplit(':').next().unwrap();
        let key = if tree_item || hatchable { alias } else { short };
        let id = next_id(items.len())?;
        if let Some(def) = parse_item_alias(vfs, registry, materials, alias, key, ord_seq, id) {
            items.push(def);
        } else if tree_item || hatchable {
            log::warn!("{}", lang::trf("assets.vanilla.cannot_read_articles_models", &[format_args!("{alias}")]));
        }
    }

    //按本局记录固定旧物品的位置，未出现的定义保留上面的确定性顺序并排在末尾。
    //在所有跨物品索引编译前完成排序，商店、燃料、工位和配方只接触最终编号。
    if !item_order.is_empty() {
        let rank: HashMap<_, _> = item_order.iter().enumerate().map(|(i, uri)| (uri.as_str(), i)).collect();
        items.sort_by_key(|d| rank.get(d.uri.as_str()).copied().unwrap_or(usize::MAX));
        for (i, uri) in item_order.iter().enumerate() {
            if items.get(i).is_none_or(|d| d.uri != *uri) {
                return Err(crate::error::AssetError::Definition(format!("物品目录第 {} 项缺失或重复，{uri}", i + 1)));
            }
        }
    }
    uri_to_id.clear();
    for (index, item) in items.iter_mut().enumerate() {
        let explicit = usize::from(item.id.0) < fixed;
        item.id = next_id(index)?;
        if key_to_id.contains_key(&item.key) {
            if explicit {
                return Err(crate::error::AssetError::Definition(format!("物品键 {} 与 {} 冲突", item.key, item.uri)));
            }
            item.key.clone_from(&item.uri);
        }
        if key_to_id.insert(item.key.clone(), item.id).is_some() || uri_to_id.insert(item.uri.clone(), item.id).is_some() {
            return Err(crate::error::AssetError::Definition(format!("物品标识重复，{}", item.uri)));
        }
    }
    super::decay::DecaySpec::bind(&mut items, &uri_to_id)?;
    materials.compile_storage_filters(&mut items)?;
    mark_traveler_gifts(vfs, registry, materials, &mut items);
    let required = |key: &str| key_to_id.get(key).copied()
        .ok_or_else(|| crate::error::AssetError::Definition(lang::trf("assets.vanilla.sh_core_resources_failure_register", &[format_args!("{key}")])));
    let (wood, stone, berry, fiber) = (required("wood")?, required("stone")?, required("berry")?, required("fiber")?);
    let hauling = crate::gameplay::HaulingRules::load(vfs, registry)?;
    let harvesting = crate::gameplay::HarvestRules::load(vfs, registry)?;
    let farming = crate::gameplay::FarmingRules::load(vfs, registry)?;
    let herding = crate::gameplay::HerdingRules::load(vfs, registry)?;
    let animal_work = crate::gameplay::AnimalWorkRules::load(vfs, registry)?;
    let careers = crate::gameplay::CareerRules::load(vfs, registry)?;
    Ok(ResourceCatalog::from_parts(items, key_to_id, uri_to_id, wood, stone, berry, fiber,
        hauling, harvesting, farming, herding, animal_work, careers))
}

//旅客礼物采用商店的过滤语义，类别满足其一，材质需全部满足。
fn mark_traveler_gifts(vfs: &ModVfs, registry: &ModRegistry, materials: &MaterialRegistry, items: &mut [ResourceDef]) {
    let extra = registry.load_merged_json(vfs, "stonehearth:traveler:additional_item_drops");
    let filters = registry.load_merged_json(vfs, "stonehearth:traveler:item_drop_filters");
    let (extra, filters) = match (extra, filters) {
        (Ok(a), Ok(b)) => (a, b),
        (Err(err), _) | (_, Err(err)) => {
            log::warn!("{}", lang::trf("assets.vanilla.passenger_gift_list_failed_read", &[format_args!("{err}")]));
            return;
        }
    };
    let (Some(additions), Some(rules)) = (extra["additional_items"].as_array(), filters.as_object()) else {
        log::warn!("{}", lang::tr("assets.vanilla.lack_items_filtering_conditions_passenger"));
        return;
    };
    for item in items.iter_mut().filter(|d| d.meta.shop_buyable) {
        let m = &mut item.meta;
        m.traveler_gift = additions.iter().any(|a| a.as_str() == Some(&item.uri))
            || rules.values().any(|rule| matches_shop_filter(rule, m, materials));
    }
}

//同组条件要求类别命中其一，材质全部命中，商店货单和旅客礼物共用。
pub(crate) fn matches_shop_filter(rule: &Value, m: &ItemMeta, materials: &MaterialRegistry) -> bool {
    rule["category"].as_array().is_none_or(|cats| cats.iter().any(|cat| cat.as_str() == Some(&m.raw_category)))
        && rule["material"].as_array().is_none_or(|tags| tags.iter().all(|tag| {
            tag.as_str().and_then(|s| materials.query_mask(s)).is_some_and(|(mask, extras)| {
                m.material_mask.contains_all(mask) && extras.iter().all(|id| m.extra_tags.contains(id))
            })
        }))
}

//破笛和可购买的宠物也可能位于怪物目录。
fn is_candidate_item_alias(alias: &str, path: &str) -> bool {
    if alias == "stonehearth:monsters:goblins:broken_flute" || alias.starts_with("stonehearth:pets:")
        || alias.starts_with("stonehearth:monsters:kobolds:loot:") || alias.contains(":monsters:golems:") {
        return true;
    }
    if alias.ends_with(":ghost")
        || alias.ends_with(":iconic")
        || alias.contains("cheat")
        || alias.contains("tombstone")
        || alias.contains("firepit_seat")
        || alias.contains("stall_progression")
        || alias.ends_with("_serving")
        || alias.contains(":serving")
        || alias.contains(":ui:")
    {
        return false;
    }
    let low = path.to_ascii_lowercase();
    if low.contains("_ghost.json")
        || low.contains("_iconic.json")
        || low.contains("/entities/monsters/")
        || low.contains("/entities/humans/")
        || low.contains("/entities/rabbits/")
        || low.contains("/entities/orcs/")
        || low.contains("/entities/goblins/")
        || low.contains("/entities/trees/")
        || low.contains("/entities/boulders/")
        || low.contains("/entities/crops/")
        || low.contains("/entities/abilities/")
    {
        return false;
    }
    low.contains("/entities/") || low.contains("/jobs/")
}

//读取放置、装备和机关数据，目录编号也用作机关弹药的稳定索引。
fn parse_item_alias(
    vfs: &ModVfs,
    registry: &ModRegistry,
    materials: &mut MaterialRegistry,
    alias: &str,
    short_key: &str,
    ord: i32,
    id: ResourceId,
) -> Option<ResourceDef> {
    let resolved = registry.resolve_uri(alias, "").ok()?;
    let root_path = registry.entity_json_path(&resolved).into_owned();
    let root_doc = registry.load_merged_json(vfs, alias).ok()?;

    //模型和相对引用始终使用同一形态的文件路径。
    let form = |kind: &str| {
        let uri = root_doc["components"]["stonehearth:entity_forms"][kind].as_str()?;
        let path = registry.resolve_uri(uri, &root_path).ok()?;
        Some((registry.load_merged_json(vfs, &path).ok()?, path))
    };
    let iconic = form("iconic_form");
    let ghost = form("ghost_form");
    let ghost_doc = ghost.as_ref().map(|(doc, _)| doc);

    //宝箱和幸运金罐只有场景模型和开箱命令，没有可搬走的背包实体。
    let open_loot = root_doc.pointer("/components/stonehearth:commands/commands").and_then(Value::as_array)
        .is_some_and(|list| list.iter().any(|cmd| cmd == "stonehearth:commands:open_loot"))
        && root_doc.pointer("/components/stonehearth:loot_drops/entries").is_some();
    let is_item = open_loot || root_doc.pointer("/entity_data/sh_core:creative").and_then(Value::as_bool) == Some(true)
        || root_doc
        .pointer("/entity_data/stonehearth:catalog/is_item")
        .and_then(|v| v.as_bool())
        .unwrap_or(false)
        || root_doc.pointer("/components/stonehearth:entity_forms").is_some()
        || root_doc.pointer("/components/stonehearth:equipment_piece").is_some()
        || root_doc.pointer("/components/stonehearth:promotion_talisman").is_some()
        || root_doc.pointer("/components/stonehearth:town_bonus_granter").is_some()
        || root_doc.pointer("/entity_data/stonehearth:food_container").is_some()
        || root_doc.pointer("/entity_data/stonehearth:food").is_some()
        || root_doc.pointer("/entity_data/stonehearth:consumable").is_some()
        || (root_doc.pointer("/entity_data/stonehearth:catalog/category").and_then(Value::as_str) == Some("pets")
            && root_doc.pointer("/entity_data/stonehearth:net_worth/shop_info/buyable").and_then(Value::as_bool) == Some(true));
    if !is_item {
        return None;
    }

    let root_qb = extract_qb_path(vfs, registry, &root_doc, &root_path);
    let placed_source = if root_qb.is_some() { Some((&root_doc, &root_path)) }
        else { ghost.as_ref().map(|(doc, path)| (doc, path)) };
    let placed_qb = root_qb.or_else(|| placed_source.and_then(|(doc, path)| extract_qb_path(vfs, registry, doc, path)));
    let render_scale = |doc: &Value| doc.pointer("/components/render_info/scale").and_then(Value::as_f64);
    let scale = render_scale(&root_doc).or_else(|| ghost_doc.and_then(render_scale)).unwrap_or(0.1) as f32;
    //物品模型默认每十个体素占一格，种子不能继承栽种后土堆的比例。
    let (qb_path, iconic_scale) = if let Some((doc, path)) = &iconic
        && let Some(qb) = extract_qb_path(vfs, registry, doc, path)
    {
        (qb, render_scale(doc).unwrap_or(0.1) as f32)
    } else {
        (placed_qb.clone()?, scale)
    };

    let icon_path = extract_icon(vfs, registry, &root_doc, &root_path)
        .or_else(|| ghost.as_ref().and_then(|(doc, path)| extract_icon(vfs, registry, doc, path)))
        .or_else(|| iconic.as_ref().and_then(|(doc, path)| extract_icon(vfs, registry, doc, path)));

    let raw_name = root_doc
        .pointer("/entity_data/stonehearth:catalog/display_name")
        .and_then(|v| v.as_str())
        .or_else(|| ghost_doc.and_then(|g| g.pointer("/entity_data/stonehearth:catalog/display_name").and_then(|v| v.as_str())))
        .unwrap_or(short_key);
    let display_name = resolve_text(raw_name);

    let raw_cat = root_doc
        .pointer("/entity_data/stonehearth:catalog/category")
        .and_then(|v| v.as_str())
        .or_else(|| ghost_doc.and_then(|g| g.pointer("/entity_data/stonehearth:catalog/category").and_then(|v| v.as_str())))
        .unwrap_or("uncategorized")
        .to_ascii_lowercase();

    let mut tag_strings = extract_material_tags(root_doc.pointer("/entity_data/stonehearth:catalog/material_tags"));
    if let Some(g) = ghost_doc {
        tag_strings.extend(extract_material_tags(g.pointer("/entity_data/stonehearth:catalog/material_tags")));
    }
    if !raw_cat.is_empty() {
        tag_strings.push(raw_cat.clone());
    }
    let (material_mask, extra_tags) = materials.compile_tags(tag_strings.iter().map(|s| s.as_str()));

    let pet = if raw_cat == "pets" {
        let profile = super::animal_products::pet_diet(alias, &root_doc, materials)
            .inspect_err(|err| log::warn!("{}", lang::trf("assets.vanilla.t_load_merchant_pet", &[format_args!("{err}")]))).ok()?;
        let models = if let Some(list) = root_doc.pointer("/components/model_variants/default/models/0/items").and_then(Value::as_array) {
            let mut models = Vec::new();
            for model in list {
                let path = registry.resolve_uri(model.as_str()?, &root_path).ok()?;
                if vfs.contains_file(&path) { models.push(path); }
            }
            if models.is_empty() { return None; }
            models
        } else { vec![qb_path.clone()] };
        Some(PetSpec { profile, models })
    } else { None };

    let nw_val = root_doc
        .pointer("/entity_data/stonehearth:net_worth/value_in_gold")
        .and_then(Value::as_u64);
    let rarity = root_doc
        .pointer("/entity_data/stonehearth:net_worth/rarity")
        .and_then(|v| v.as_str())
        .unwrap_or("common")
        .to_string();
    let shop_buyable = root_doc
        .pointer("/entity_data/stonehearth:net_worth/shop_info/buyable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let shop_sellable = root_doc
        .pointer("/entity_data/stonehearth:net_worth/shop_info/sellable")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let shopkeeper_level = root_doc
        .pointer("/entity_data/stonehearth:net_worth/shop_info/shopkeeper_level")
        .and_then(|v| v.as_u64())
        .unwrap_or(1) as u8;

    let appeal = super::appeal::entity_value(&root_doc);
    //仅将仍在使用且美观值为正的地面或墙面摆件列入个人偏好。
    let likeable = appeal > 0.0
        && root_doc.pointer("/entity_data/stonehearth:catalog/deprecated").and_then(Value::as_bool) != Some(true)
        && root_doc.pointer("/components/stonehearth:entity_forms").is_some_and(|forms| {
            forms["placeable_on_ground"] == true || forms["placeable_on_walls"] == true
        });
    let max_stacks = root_doc
        .pointer("/components/stonehearth:stacks/max_stacks")
        .and_then(|v| v.as_u64())
        .unwrap_or(1)
        .max(1) as u16;
    let talisman_job = root_doc
        .pointer("/components/stonehearth:promotion_talisman/job")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());

    let food = parse_food_spec(vfs, registry, &root_doc, max_stacks);
    let category = if food.is_some() { ResourceCategory::Food } else { infer_resource_category(&raw_cat, material_mask) };
    let equipment = parse_equipment_spec(vfs, registry, alias, &root_doc, &root_path, placed_qb.as_deref().unwrap_or(&qb_path))
        .inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.read_devices_failed", &[format_args!("{alias}"), format_args!("{e}")]))).ok()?;
    let geomancy = super::geomancy::Geomancy::read(&root_doc, ghost_doc);
    //地标的放置实体只有地形轮廓，搬运和待施法标记使用背包模型。
    let placed_qb = match &geomancy {
        Some(super::geomancy::Geomancy::Block { .. } | super::geomancy::Geomancy::Landmark { .. }) =>
            placed_qb.or_else(|| Some(qb_path.clone())),
        _ => placed_qb,
    };
    let mut furniture = parse_furniture_spec(&root_doc, ghost_doc, placed_qb, alias, open_loot);
    if let Some(spec) = &mut furniture {
        //同一外观的锅体、燃料和内容物共用枢轴，随机候选只解析一层。
        if let Some((doc, base)) = placed_source {
            spec.placed_layers = variant_models(doc, "default").iter().skip(1)
                .filter_map(|model| model_path(vfs, registry, base, model)).collect();
        }
        spec.material_remap = parse_material_remap(vfs, registry, &root_doc, ghost_doc, &root_path);
    }
    //床位由归属和睡眠系统管理，不向搬运任务开放普通仓位。
    let storage = if furniture.as_ref().is_some_and(|f| f.is_bed) { None }
        else { parse_storage_spec(vfs, registry, materials, &root_doc, &tag_strings)
            .inspect_err(|e| log::error!("{alias} 仓储分类读取失败，{e}")).ok()? };
    if let Some(spec) = &mut furniture {
        spec.is_window = spec.portal_cut.is_some() && spec.door.is_none() && tag_strings.iter().any(|t| t == "window");
        spec.wall_sign = spec.placeable_on_walls && tag_strings.iter().any(|t| t == "sign");
        if spec.wall_sign { spec.static_pivot = true; }
        //居中摆放的地面模型以正 Z 为正面。挂点、床椅和门窗已转到实体坐标，工位优先标操作侧。
        let centered = spec.placeable_on_ground && !spec.static_pivot && !spec.is_portal && !spec.is_chair && !spec.is_bed;
        let arrow = spec.workshop.as_ref().map(|w| w.placement_arrow_degrees).or_else(|| {
            root_doc.pointer("/components/mob/placement_arrow_degrees")
                .or_else(|| ghost_doc?.pointer("/components/mob/placement_arrow_degrees"))
                .and_then(Value::as_i64).map(|v| v as i32)
        });
        spec.placement_arrow_degrees = arrow.unwrap_or_else(|| {
            if spec.wall_sign { 0 } else { spec.model_yaw.to_degrees().round() as i32 + if centered { 180 } else { 0 } }
        }).rem_euclid(360);
        //机关和空炮座也带有防御标签，耐久由机关定义管理。
        let data = &root_doc["entity_data"];
        if spec.door.is_none() && (spec.is_window || tag_strings.iter().any(|t| t == "fence" || t == "defense"))
            && data.get("stonehearth:siege_object").is_some() && SiegeSlot::from_placement(data).is_none() {
            spec.barrier = Some(super::fixtures::FixtureDurability::read(&root_doc)
                .or_else(|| { log::error!("{alias} 围墙或窗户缺少有效生命值或维修工时"); None })?);
        }
        //原版使用材质标签区分栅栏与门，扩展包声明的连接长度优先。
        if spec.fence.is_none() && tag_strings.iter().any(|t| t == "fence" || t == "gate") {
            let span = spec.footprint.x.max(spec.footprint.z);
            spec.fence = Some((span, span == 1 || spec.door.is_some()));
        }
    }
    if let Some(spec) = &mut furniture && (spec.is_bed || spec.pasture_bed.is_some()) {
        for value in root_doc["components"]["stonehearth:mount"]["applied_buffs"].as_array().into_iter().flatten() {
            let Some(uri) = value.as_str() else { continue };
            let buff = registry.load_merged_json(vfs, uri)
                .inspect_err(|e| log::warn!("{}", lang::trf("assets.vanilla.bed_could_close_temporary_folder", &[format_args!("{alias}"), format_args!("{uri}"), format_args!("{e}")]))).ok()?;
            if buff["category"] == "sleeping_cover" {
                let rank = buff["rank"].as_u64().filter(|r| (1..=127).contains(r)).or_else(|| {
                    log::warn!("{}", lang::trf("assets.vanilla.bed_heating_level_invalid", &[format_args!("{alias}"), format_args!("{uri}")]));
                    None
                })?;
                spec.sleeping_cover = spec.sleeping_cover.max(rank as u8);
            }
        }
    }
    if let Some(spec) = &mut furniture
        && let Some(variant) = root_doc.pointer("/components/stonehearth:mount/mounted_model_variant").and_then(Value::as_str)
    {
        spec.mounted_qb = variant_qb_path(vfs, registry, &root_doc, &root_path, variant)
            .or_else(|| ghost.as_ref().and_then(|(doc, path)| variant_qb_path(vfs, registry, doc, path, variant)));
    }
    if let Some(spec) = &mut furniture && matches!(geomancy, Some(super::geomancy::Geomancy::Patch { .. })) {
        spec.blocks_walk = false;
    }
    let consumable_heal = parse_consumable_spec(&root_doc)
        .inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.access_medicines_failed", &[format_args!("{alias}"), format_args!("{e}")]))).ok()?;
    let (tonic_buffs, tonic_heal) = parse_tonic_display(vfs, registry, &root_doc);
    let unlock_crop = root_doc.pointer("/entity_data/stonehearth:consumable")
        .filter(|data| data["script"] == "stonehearth:consumables:scripts:unlock_crop")
        .and_then(|data| data["crop"].as_str())
        .map(str::to_owned);
    let golem = GolemSpec::read(&root_doc, vfs, registry);
    let siege_gizmo = if golem.is_none() {
        SiegeGizmoSpec::read(vfs, registry, &root_doc, alias, id, scale, furniture.as_ref())
            .inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.reader_failed", &[format_args!("{alias}"), format_args!("{e}")]))).ok()?.map(Box::new)
    } else { None };
    let titan_ward = TitanWardSpec::read(&root_doc, alias)
        .inspect_err(|e| log::error!("{}", lang::trf("assets.vanilla.read_guard_failed", &[format_args!("{alias}"), format_args!("{e}")]))).ok()?.map(Box::new);
    let lamp = parse_lamp_spec(&root_doc);
    let variable_quality = root_doc
        .pointer("/entity_data/stonehearth:item_quality/variable_quality")
        .and_then(|v| v.as_bool())
        .unwrap_or(false);

    Some(ResourceDef {
        tracked_object: false,
        id,
        key: short_key.to_owned(),
        uri: alias.to_string(),
        display_name,
        category,
        qb_path,
        icon_path,
        scale,
        iconic_scale,
        ordinal: ord,
        meta: ItemMeta {
            pet,
            golem,
            geomancy,
            terrain_shape: None,
            open_loot,
            summon_stone: root_doc.pointer("/entity_data/stonehearth:placement/tag")
                .and_then(Value::as_str) == Some("summon_stone"),
            auto_patrol: root_doc.pointer("/entity_data/stonehearth:town_patrol/auto_patrol").and_then(Value::as_bool).unwrap_or(false),
            traveler_attraction: root_doc.pointer("/components/stonehearth:traveler_attraction").is_some(),
            player_market_stall: root_doc.pointer("/components/stonehearth:player_market_stall").is_some(),
            marks_territory: root_doc.pointer("/entity_data/stonehearth:territory/marks_territory").and_then(Value::as_bool) == Some(true),
            reembark_version: root_doc.pointer("/entity_data/stonehearth:reembarkation/reembark_version")
                .and_then(Value::as_str).map(str::to_owned),
            town_bonus: root_doc.pointer("/components/stonehearth:town_bonus_granter/town_bonus_uri")
                .and_then(Value::as_str).map(str::to_owned),
            traveler_gift: false,
            material_mask,
            extra_tags,
            herb_properties: None,
            stockpile_mask: 0,
            input_filters: Vec::new(),
            net_worth_gold: nw_val.unwrap_or(0) as u32,
            has_gold_value: nw_val.is_some(),
            //规则：基础资源类（原木/石料/黏土/矿石/纤维）不计入城镇净值
            counts_toward_net_worth: raw_cat != "resources",
            appeal,
            likeable,
            max_stacks,
            shop_buyable,
            shop_sellable,
            shopkeeper_level,
            rarity,
            raw_category: raw_cat,
            variable_quality,
            talisman_job,
            food,
            drink: parse_drink_spec(vfs, registry, &root_doc, max_stacks),
            decay: super::decay::DecaySpec::read(vfs, registry, &root_doc, &root_path)
                .or_else(|| iconic.as_ref().and_then(|(doc, path)| super::decay::DecaySpec::read(vfs, registry, doc, path))),
            storage,
            furniture,
            equipment,
            consumable_heal,
            tonic_buffs,
            tonic_heal,
            unlock_crop,
            siege_gizmo,
            turret_base: false,
            turret_base_target: None,
            titan_ward,
            lamp,
        },
    })
}

fn infer_resource_category(raw_cat: &str, mask: MaterialMask) -> ResourceCategory {
    if mask.intersects(MaterialMask(MaterialMask::WOOD | MaterialMask::STOCKPILE_WOOD)) {
        ResourceCategory::Wood
    } else if mask.intersects(MaterialMask(MaterialMask::STONE | MaterialMask::ORE | MaterialMask::CLAY | MaterialMask::STOCKPILE_STONE | MaterialMask::STOCKPILE_ORE | MaterialMask::STOCKPILE_CLAY)) {
        ResourceCategory::Stone
    } else if mask.intersects(MaterialMask(MaterialMask::FIBER | MaterialMask::CLOTH | MaterialMask::THREAD | MaterialMask::LEATHER | MaterialMask::PELT)) {
        ResourceCategory::Fiber
    } else if raw_cat == "resources" {
        ResourceCategory::Stone
    } else {
        ResourceCategory::Other
    }
}

//宠物等使用 one_of 外观时，目录模型取第一个候选。
pub(super) fn extract_qb_path(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, base: &str) -> Option<String> {
    variant_qb_path(vfs, registry, doc, base, "default")
}

//摆放和使用状态按同一套规则解析模型的相对路径。
pub(super) fn variant_qb_path(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, base: &str, variant: &str) -> Option<String> {
    model_path(vfs, registry, base, variant_models(doc, variant).first()?)
}

//同一个外观可由多层模型组成，每一层也可单独声明候选模型。
fn variant_models<'a>(doc: &'a Value, variant: &str) -> &'a [Value] {
    match &doc["components"]["model_variants"][variant]["models"] {
        Value::Array(arr) => arr,
        model @ Value::String(_) => std::slice::from_ref(model),
        _ => &[],
    }
}

//单个随机模型组只取一个外观，不把整组候选叠到一起。
fn model_path(vfs: &ModVfs, registry: &ModRegistry, base: &str, model: &Value) -> Option<String> {
    let uri = match model {
        Value::String(s) => s.as_str(),
        Value::Object(obj) if obj.get("type").and_then(Value::as_str) == Some("one_of") => {
            model.pointer("/items/0")?.as_str()?
        }
        Value::Object(obj) => obj.get("value").and_then(|v| v.as_str())?,
        _ => return None,
    };
    let resolved = registry.resolve_uri(uri, base).ok()?;
    vfs.contains_file(&resolved).then_some(resolved)
}

pub(super) fn extract_icon(vfs: &ModVfs, registry: &ModRegistry, doc: &Value, base: &str) -> Option<String> {
    let icon = doc.pointer("/entity_data/stonehearth:catalog/icon").and_then(|v| v.as_str())?;
    let resolved = registry.resolve_uri(icon, base).ok()?;
    vfs.contains_file(&resolved).then_some(resolved)
}

//容器按单份食物的标签和热量结算，肉干等可直接食用的物品一次吃完整件。
fn parse_food_spec(vfs: &ModVfs, registry: &ModRegistry, root_doc: &Value, max_stacks: u16) -> Option<FoodSpec> {
    let serving;
    let meal_container = root_doc.pointer("/entity_data/stonehearth:food_container");
    let container = meal_container.or_else(|| root_doc.pointer("/entity_data/stonehearth_ace:pet_food_container"));
    let (doc, stacks_per, serving_qb) = if let Some(fc) = container {
        let uri = fc.get("food")?.as_str()?;
        let path = registry.resolve_uri(uri, "").ok()?;
        serving = registry.load_merged_json(vfs, uri).ok()?;
        let qb = extract_qb_path(vfs, registry, &serving, &registry.entity_json_path(&path));
        let amount = fc.get("stacks_per_serving").and_then(Value::as_u64).unwrap_or(1);
        (&serving, u16::try_from(amount).ok()?.max(1), qb)
    } else {
        (root_doc, max_stacks, None)
    };
    let fd = doc.pointer("/entity_data/stonehearth:food")?;
    let ground = fd.get("default")?;
    let seated = fd.get("stonehearth:sitting_on_chair").unwrap_or(ground);
    let satisfaction = ground.get("satisfaction")?.as_f64()? as f32;
    let chair_satisfaction = seated.get("satisfaction").and_then(Value::as_f64).map_or(satisfaction, |n| n as f32);
    let effect_loops = [ground, seated].map(|entry| entry.get("effect_loops")
        .and_then(Value::as_u64).and_then(|n| u8::try_from(n).ok()).filter(|n| *n > 0));
    let quality_tier = fd.get("quality").and_then(Value::as_u64).unwrap_or(1) as u8;
    let mut diet = MaterialMask::EMPTY;
    let mut pet_only = meal_container.is_none() && container.is_some();
    for tag in extract_material_tags(doc.pointer("/entity_data/stonehearth:catalog/material_tags")) {
        match tag.as_str() {
            "meat" => diet.0 |= MaterialMask::MEAT,
            "vegetarian" => diet.0 |= MaterialMask::VEGETARIAN,
            "pet_food" => pet_only = true,
            _ => {}
        }
    }
    //容器里不足一标准份的余量也能取一次。
    let servings = max_stacks.div_ceil(stacks_per);
    let serving_name = container.and_then(|_| doc.pointer("/entity_data/stonehearth:catalog/display_name"))
        .and_then(Value::as_str).map(resolve_text);
    //单份食物的增益 buff：读定义里的 display_name 并走游戏词典转中文，只读展示用。
    let applied_buffs = buff_display_names(vfs, registry,
        fd.get("applied_buffs").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|v| v.as_str()));
    Some(FoodSpec {
        diet,
        serving_name,
        serving_qb,
        serving_effect: meal_container.map(|fc| fc["effect"].as_str().unwrap_or_default().to_owned()),
        servings,
        stacks_per_serving: stacks_per,
        //宠物粮按实物份数扣减，但不向居民选餐和城镇余粮提供热量。
        satisfaction: if pet_only { 0.0 } else { satisfaction },
        chair_satisfaction: if pet_only { 0.0 } else { chair_satisfaction },
        pet_satisfaction: satisfaction,
        effect_loops,
        quality_tier,
        applied_buffs,
    })
}

//把 buff 描述里的简单 HTML 标记（<ul>/<li>/<br>/<i> 等）清成纯文本，供悬停提示显示。
fn clean_buff_desc(raw: &str) -> String {
    let s = resolve_text(raw);
    if s.is_empty() || s.contains("i18n(") { return String::new(); }
    s.replace("<br/>", "\n").replace("<br>", "\n")
        .replace("<ul>", "").replace("</ul>", "")
        .replace("<li>", "\n• ").replace("</li>", "")
        .replace("<i>", "").replace("</i>", "")
        .replace("<b>", "").replace("</b>", "")
        .replace("&nbsp;", " ")
        .lines().map(str::trim).filter(|l| !l.is_empty())
        .collect::<Vec<_>>().join("\n")
}

//把一组 buff 别名解析成中文显示名 + 游戏自带的中文效果说明，去重且保持顺序；读不到时回退到末段英文名。
fn buff_display_names<'a>(vfs: &ModVfs, registry: &ModRegistry, uris: impl Iterator<Item = &'a str>) -> Vec<BuffInfo> {
    let mut out: Vec<BuffInfo> = Vec::new();
    for uri in uris {
        let Ok(doc) = registry.load_merged_json(vfs, uri) else { continue; };
        let name = doc.get("display_name").and_then(Value::as_str).map(resolve_text)
            .filter(|s| !s.is_empty() && !s.contains("i18n("))
            .unwrap_or_else(|| uri.rsplit(':').next().unwrap_or(uri).to_owned());
        let name = name.trim().trim_start_matches(|c: char| c.is_whitespace() || c == '🍞' || c == '🍰').trim().to_owned();
        if name.is_empty() || out.iter().any(|b| b.name == name) { continue; }
        let description = doc.get("description").and_then(Value::as_str)
            .map(clean_buff_desc).unwrap_or_default();
        out.push(BuffInfo { name, description });
    }
    out
}

//草药师药剂（stonehearth:consumable 的 consumable_qualities）只读展示：普通品质档的 buff 中文名与治疗量。
fn parse_tonic_display(vfs: &ModVfs, registry: &ModRegistry, root_doc: &Value) -> (Vec<BuffInfo>, Option<f32>) {
    let Some(cons) = root_doc.pointer("/entity_data/stonehearth:consumable") else { return (Vec::new(), None) };
    let first = cons.get("consumable_qualities").and_then(Value::as_array)
        .and_then(|a| a.first());
    let uris = first.and_then(|r| r.get("buff")).and_then(Value::as_array)
        .into_iter().flatten().filter_map(|v| v.as_str());
    let buffs = buff_display_names(vfs, registry, uris);
    let heal = first.and_then(|r| r.get("health_healed")).and_then(Value::as_f64)
        .map(|v| v as f32).or_else(|| cons.get("health_healed").and_then(Value::as_f64).map(|v| v as f32))
        .filter(|&v| v > 0.0);
    (buffs, heal)
}

//解析 ACE 饮料容器(stonehearth_ace:drink_container)与单份饮料(stonehearth_ace:drink)。
//仅用于选中信息框展示，不影响任何游戏规则。
fn parse_drink_spec(vfs: &ModVfs, registry: &ModRegistry, root_doc: &Value, max_stacks: u16) -> Option<DrinkSpec> {
    let container = root_doc.pointer("/entity_data/stonehearth_ace:drink_container")?;
    let uri = container.get("drink")?.as_str()?;
    let serving = registry.load_merged_json(vfs, uri).ok()?;
    let dd = serving.pointer("/entity_data/stonehearth_ace:drink")?;
    let ground = dd.get("default")?;
    let satisfaction = ground.get("satisfaction")?.as_f64()? as f32;
    let chair_satisfaction = dd.get("stonehearth:sitting_on_chair")
        .and_then(|s| s.get("satisfaction")).and_then(Value::as_f64)
        .map_or(satisfaction, |n| n as f32);
    let quality_tier = dd.get("quality").and_then(Value::as_u64).unwrap_or(1).min(6) as u8;
    let stacks_per = container.get("stacks_per_serving").and_then(Value::as_u64).unwrap_or(1).max(1) as u16;
    let servings = max_stacks.div_ceil(stacks_per);
    let applied_buffs = buff_display_names(vfs, registry,
        dd.get("applied_buffs").and_then(Value::as_array).into_iter().flatten()
            .filter_map(|v| v.as_str()));
    Some(DrinkSpec {
        servings,
        stacks_per_serving: stacks_per,
        satisfaction,
        chair_satisfaction,
        quality_tier,
        applied_buffs,
    })
}

//读取箱柜自己的分类表，默认物资使用与手动选择相同的分类编号。
fn parse_storage_spec(vfs: &ModVfs, registry: &ModRegistry, materials: &mut MaterialRegistry, root_doc: &Value, tags: &[String])
    -> crate::error::Result<Option<StorageSpec>> {
    use super::materials::storage::DEFAULT;
    let Some(st) = root_doc.pointer("/components/stonehearth:storage") else { return Ok(None) };
    //花盆的内部产物槽由种植系统管理，不参与箱柜补货，也不需要加载隐藏分类表。
    if st["is_hidden"] == true && st["public"] == false && st["ignore_restock"] == true {
        return Ok(None);
    }
    let typ = st.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let cap = st.get("capacity").and_then(|v| v.as_u64()).unwrap_or(16) as usize;
    let public = st.get("public").and_then(Value::as_bool).unwrap_or(true);
    let parts = &root_doc["components"];
    let display = match (st["render_contents"].as_bool(), parts["render_info"]["animation_table"].as_str(),
        parts["effect_list"]["default"].as_str()) {
        (Some(true), Some(rig), Some(idle)) => Some(StorageDisplay {
            rig: rig.trim_start_matches('/').to_owned(), idle: idle.trim_start_matches('/').to_owned(),
        }),
        _ => None,
    };
    let single_filter = st["is_single_filter"] == true;
    let ace = registry.summaries().iter().any(|m| m.namespace == "stonehearth_ace");
    //出发车沿用堆场分类，独立启用萤火虫氏族时没有 ACE 的饮料扩展表。
    let path = match st["filter_list"].as_str().unwrap_or(DEFAULT) {
        "stonehearth_ace:ui:stockpile:filters:zone" if !ace => DEFAULT,
        DEFAULT if typ == "output_crate" && ace => "stonehearth_ace:ui:output_box:filters",
        path => path,
    };
    let filter_list = materials.storage_list(vfs, registry, path)?;
    let list = &materials.storage_lists[filter_list as usize];
    let default_filters = st["default_filter"].as_array().map(|tags| {
        list.indices.clone().zip(list.groups.iter().flat_map(|group| &group.categories))
            .filter_map(|(id, cat)| tags.iter().any(|s| s.as_str() == Some(&cat.filter_tag)).then_some(id))
            .collect::<Vec<_>>()
    });
    let fixed_filter = list.indices.is_empty() || st["show_filter"] == false
        || single_filter && list.indices.len() == 1 && default_filters.as_ref().is_some_and(|v| v.len() == 1);
    let decay_rate = st.get("decay_rate").map_or(1.0, |v| v.as_f64().unwrap_or(f64::NAN)) as f32;
    if !decay_rate.is_finite() || decay_rate < 0.0 {
        return Err(crate::error::AssetError::Definition("储物容器 decay_rate 必须是非负数".into()));
    }
    Ok(Some(StorageSpec {
        decay_tags: tags.to_vec(),
        decay_rate,
        display,
        capacity: cap,
        is_input_bin: typ == "input_crate",
        public,
        sale_storage: typ == "escrow" || public,
        is_output_box: typ == "output_crate",
        is_pet_bowl: tags.iter().any(|t| t == "pet_food_bowl"),
        single_filter,
        filter_list,
        limit_all: st["limit_all_filter"].as_bool().unwrap_or(ace || path != DEFAULT),
        default_filters,
        fixed_filter,
    }))
}

fn parse_lamp_spec(root_doc: &Value) -> Option<LampSpec> {
    let is_firepit = root_doc.pointer("/components/stonehearth:firepit").is_some();
    let lamp = root_doc.pointer("/components/stonehearth:lamp");
    if lamp.is_none() && !is_firepit {
        return None;
    }
    let light_policy = lamp
        .and_then(|l| l.get("light_policy"))
        .and_then(|v| v.as_str())
        .unwrap_or_else(|| if lamp.is_none() { "always_on" } else { "when_dark" })
        .to_string();
    let light_effect = lamp
        .and_then(|l| l.get("light_effect"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string());
    let light_origin = lamp
        .and_then(|l| extract_vec3(l.get("light_origin")))
        .unwrap_or(Vec3::ZERO);
    let light_radius = lamp.and_then(|l| l["light_radius"].as_f64()).unwrap_or(16.0) as f32;
    Some(LampSpec {
        light_policy,
        light_effect,
        light_origin,
        light_radius,
        is_firepit,
    })
}

//读取家具占地、用途和可操作的工位信息。
fn parse_furniture_spec(
    root_doc: &Value,
    ghost_doc: Option<&Value>,
    placed_qb: Option<String>,
    alias: &str,
    open_loot: bool,
) -> Option<FurnitureSpec> {
    let ef = &root_doc["components"]["stonehearth:entity_forms"];
    let qb = placed_qb?;
    let placeable_on_ground = open_loot || ef.get("placeable_on_ground").and_then(|v| v.as_bool()).unwrap_or(false);
    let placeable_on_walls = ef.get("placeable_on_walls").and_then(|v| v.as_bool()).unwrap_or(false);
    let is_portal = root_doc.pointer("/components/stonehearth:portal").is_some();
    if !placeable_on_ground && !placeable_on_walls && !is_portal {
        return None;
    }
    let model_origin = extract_vec3(root_doc.pointer("/components/mob/model_origin"))
        .or_else(|| ghost_doc.and_then(|g| extract_vec3(g.pointer("/components/mob/model_origin"))))
        .unwrap_or(Vec3::ZERO);
    let is_pet_bed = root_doc["entity_data"]["stonehearth:bed"]["pet"] == true;
    let pasture_bed = super::pasture::PastureBed::read(root_doc);
    let is_bed = !is_pet_bed && pasture_bed.is_none() && (root_doc.pointer("/entity_data/stonehearth:bed").is_some()
        || root_doc.pointer("/components/stonehearth:ownable_object/ownership_type").and_then(Value::as_str) == Some("bed"));
    let bed_score = root_doc
        .pointer("/entity_data/stonehearth:bed/shelter/score")
        .and_then(|v| v.as_f64())
        .unwrap_or(10.0) as f32;
    let is_chair = root_doc.pointer("/entity_data/stonehearth:chair").is_some();
    let is_table = root_doc.pointer("/entity_data/stonehearth:table").is_some()
        || alias.contains("table")
        || alias.contains("desk");
    let door = super::fixtures::DoorSpec::read(root_doc);
    let floor_decor = root_doc.pointer("/entity_data/stonehearth:floor_decor").is_some()
        || ghost_doc.is_some_and(|g| g.pointer("/entity_data/stonehearth:floor_decor").is_some());
    let blocks_walk = !is_portal && !placeable_on_walls && !floor_decor && !is_pet_bed && pasture_bed.is_none()
        && root_doc.pointer("/components/region_collision_shape").is_some_and(|s| s["region_collision_type"] != "none");
    let raw_regions = root_doc.pointer("/components/region_collision_shape/region")
        .or_else(|| ghost_doc.and_then(|g| g.pointer("/components/region_collision_shape/region")));
    let portal_cut = root_doc.pointer("/components/stonehearth:portal/cutter").and_then(portal_cut_bounds);
    let mut regions = if let Some((lo, hi)) = portal_cut {
        vec![(lo.extend(0).as_vec3(), hi.extend(1).as_vec3())]
    } else { region_boxes(raw_regions).collect() };
    if regions.is_empty() { regions.push((Vec3::ZERO, Vec3::ONE)); }
    let (min, max) = regions.iter().copied().reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b))).unwrap();
    let (collision_min, collision_max) = grid_box((min, max));
    let footprint = (max - min).ceil().as_ivec3();
    let workshop = WorkshopSpec::read(root_doc, (collision_min, collision_max));
    let options = root_doc.pointer("/entity_data/stonehearth_ace:transform_data/transform_options").and_then(Value::as_object);
    let refill_inputs = options.into_iter().flat_map(|o| o.values())
        .filter(|o| o["auto_request"] == true)
        .filter_map(|o| o["transform_ingredient_uri"].as_str().map(str::to_owned)).collect();
    let fill_job = options.and_then(|options| options.values().find_map(|option| {
            option["transform_ingredient_uri"].as_str()?;
            option["worker_required_job"].as_object()?.iter()
                .find(|(_, enabled)| enabled.as_bool() == Some(true)).map(|(job, _)| job.clone())
        }));
    //只读取作者显式指定的美术偏角，不根据家具类别猜测朝向。
    let model_yaw = root_doc.pointer("/components/mob/model_yaw_degrees")
        .or_else(|| ghost_doc?.pointer("/components/mob/model_yaw_degrees"))
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let region_origin = extract_vec3(root_doc.pointer("/components/mob/region_origin"))
        .or_else(|| ghost_doc.and_then(|g| extract_vec3(g.pointer("/components/mob/region_origin"))))
        .unwrap_or_else(|| ((min + max) * 0.5).with_y(0.0));

    Some(FurnitureSpec {
        placed_qb: qb,
        placed_layers: Vec::new(),
        mount_offset: extract_vec3(root_doc.pointer("/components/stonehearth:mount/mount_offset")).unwrap_or(Vec3::ZERO),
        mounted_qb: None,
        model_origin,
        static_pivot: model_origin != Vec3::ZERO && !is_portal
            && root_doc.pointer("/components/render_info/animation_table").is_none(),
        model_yaw: model_yaw.to_radians() as f32,
        placement_arrow_degrees: 0,
        wall_sign: false,
        placeable_on_ground,
        placeable_on_walls,
        placeable_on_windows: placeable_on_walls && ef["placeable_on_windows"] == true,
        wall_mount_at_base: ef["wall_mount_at_base"] == true,
        is_window: false,
        hide_placement_ui: open_loot || ef["hide_placement_ui"].as_bool().unwrap_or(false),
        build_on_site: ef["build_on_site"] == true,
        planter_type: root_doc.pointer("/components/stonehearth_ace:herbalist_planter/type").and_then(Value::as_str)
            .and_then(|name| ["decorative_planter", "herb_pot", "tree_pot", "herb_planter", "fungi_planter"]
                .iter().position(|&kind| kind == name)),
        fence: ghost_doc.and_then(|g| g.pointer("/entity_data/stonehearth_ace:fence_data"))
            .or_else(|| root_doc.pointer("/entity_data/stonehearth_ace:fence_data"))
            .map(|d| (d["length"].as_i64().unwrap_or(1).max(1) as i32, matches!(d["type"].as_str(), Some("end" | "gate")))),
        hide_move_ui: open_loot || ef["hide_move_ui"].as_bool().unwrap_or(false),
        hide_undeploy_ui: open_loot || ef["hide_undeploy_ui"].as_bool().unwrap_or(false),
        safety_point: root_doc["entity_data"]["stonehearth:safety_point"] == true,
        is_bed,
        is_pet_bed,
        pasture_bed,
        floor_decor,
        priority_care: root_doc.pointer("/entity_data/stonehearth:bed/priority_care").and_then(Value::as_bool).unwrap_or(false),
        sleeping_cover: 0,
        bed_score,
        shelter_threshold: root_doc.pointer("/entity_data/stonehearth:bed/shelter/contribution_threshold")
            .and_then(|v| v.as_u64()).unwrap_or(0) as u8,
        is_chair: is_chair && workshop.is_none(),
        is_table: is_table && workshop.is_none(),
        is_portal,
        barrier: door.as_ref().and_then(|d| d.durability),
        door,
        blocks_walk,
        footprint,
        collision_min,
        collision_max,
        regions: FixtureRegions::Boxes(regions),
        region_origin,
        workshop,
        fill_job,
        refill_inputs,
        portal_cut,
        material_remap: None,
    })
}

//读取放置实体、缺失时回退到 ghost 的调色板与材质表，供家具模型重着色和透明渲染。
fn parse_material_remap(
    vfs: &ModVfs,
    registry: &ModRegistry,
    root_doc: &Value,
    ghost_doc: Option<&Value>,
    root_path: &str,
) -> Option<crate::color_map::MaterialRemap> {
    let color_map = root_doc.pointer("/components/render_info/color_map").and_then(Value::as_str)
        .or_else(|| ghost_doc.and_then(|g| g.pointer("/components/render_info/color_map")).and_then(Value::as_str));
    let color_map = color_map?;
    let raw_maps = root_doc.pointer("/components/render_info/material_maps").and_then(Value::as_array)
        .or_else(|| ghost_doc.and_then(|g| g.pointer("/components/render_info/material_maps")).and_then(Value::as_array));
    let material_maps: Vec<String> = raw_maps.map(|maps| {
        maps.iter().filter_map(Value::as_str)
            .map(|path| registry.resolve_uri(path, root_path).unwrap_or_else(|_| path.to_owned()))
            .collect()
    }).unwrap_or_default();
    if material_maps.is_empty() {
        return None;
    }
    crate::color_map::MaterialRemap::build(vfs, registry, color_map, &material_maps)
        .inspect_err(|e| log::warn!("读取材质映射 {color_map} 失败: {e}"))
        .ok()
}

//装备军力按件取整，显式分值优先于物品等级和基础攻防。
pub(crate) fn equipment_military_score(doc: &Value) -> u32 {
    let ep = &doc["components"]["stonehearth:equipment_piece"];
    ep["military_score"].as_f64()
        .or_else(|| ep["ilevel"].as_f64().filter(|&n| n > 0.0))
        .unwrap_or_else(|| {
            let data = &doc["entity_data"];
            data["stonehearth:combat:weapon_data"]["base_damage"].as_f64().unwrap_or_default()
                + data["stonehearth:combat:armor_data"]["base_damage_reduction"].as_f64().unwrap_or_default()
        }).floor() as u32
}

//职业初始装备和可拾取装备共用原始装等，保留小数和负值的锁定含义。
pub(super) fn equipment_level(root_doc: &Value) -> f32 {
    root_doc.pointer("/components/stonehearth:equipment_piece/ilevel")
        .and_then(Value::as_f64).unwrap_or(0.0) as f32
}

//角色标签允许数组和以空白分隔的写法。
fn parse_equipment_spec(vfs: &ModVfs, registry: &ModRegistry, alias: &str, root_doc: &Value, root_path: &str,
    qb_path: &str) -> crate::error::Result<Option<EquipmentSpec>> {
    let Some(ep) = root_doc.pointer("/components/stonehearth:equipment_piece") else { return Ok(None) };
    let (mut bonuses, recovery) = equipment::bonuses(vfs, registry, ep)?;
    let mut attachments = Attachments::read(vfs, registry, alias, ep, &mut bonuses)?;
    attachments.quiver = matches!(ep["slot"].as_str(), Some("quiver_arrows" | "quiver_bolts"))
        || root_doc["entity_data"]["stonehearth:catalog"]["material_tags"].as_array()
            .is_some_and(|tags| tags.iter().any(|tag| tag == "quiver"));
    let (blocks_offhand, blocks_helmet) = (attachments.offhand, attachments.hood);
    let slot = ep.get("slot").and_then(|v| v.as_str()).unwrap_or("").to_string();
    let required_job_level = ep.get("required_job_level").and_then(|v| v.as_u64()).unwrap_or(0) as u8;
    let roles: Vec<String> = match &ep["roles"] {
        Value::String(names) => names.split_whitespace().map(str::to_owned).collect(),
        Value::Array(names) => names.iter().filter_map(Value::as_str).map(str::to_owned).collect(),
        _ => Vec::new(),
    };
    let wd = root_doc.pointer("/entity_data/stonehearth:combat:weapon_data");
    let stats = super::jobs::BattleItem::read(root_doc)?;
    let projectile = wd.and_then(|w| w.get("projectile_speed"))
        .map(|_| super::jobs::FlightSpec::read(root_doc, root_path)).transpose()?;
    Ok(Some(EquipmentSpec {
        rebuke: Rebuke::read(vfs, registry, root_doc, root_path)?,
        on_hit: WeaponHit::read(vfs, registry, root_doc, root_path)?,
        defenses: super::jobs::DefenseAction::read(root_doc)?,
        //可领用的主手靠职业标签识别。陷阱和怪物的内置部件使用各自骨架的动作。
        melee: if !roles.is_empty() && matches!(slot.as_str(), "mainhand" | "weapon") {
            super::jobs::MeleeAction::read(root_doc)?
        } else { Vec::new() },
        slot,
        healing: stats.healing,
        military_score: equipment_military_score(root_doc),
        equipped_qb: qb_path.to_string(),
        models: EquipmentModels::read(vfs, registry, root_doc, root_path),
        ilevel: equipment_level(root_doc),
        no_drop: ep["no_drop"] == true,
        destroy_on_drop: ep["destroy_on_drop"] == true,
        bonuses, recovery, blocks_offhand, blocks_helmet, attachments,
        seasonal_values: equipment::seasonal_values(ep, root_path)?,
        equip_effect: ep["equip_effect"].as_str().map(str::to_owned),
        equipment_types: ep["equipment_types"].as_array().into_iter().flatten()
            .filter_map(Value::as_str).map(str::to_owned).collect(),
        held_effect: root_doc["components"]["effect_list"]["default"].as_str().map(str::to_owned),
        roles,
        required_job_level,
        base_damage: stats.damage,
        range: stats.range,
        projectile,
        base_armor: stats.armor,
    }))
}

//空档沿用上一个有效档位，档内缺少的字段只从顶层继承。治疗脚本未写意志时默认一点。
fn parse_consumable_spec(root_doc: &Value) -> crate::error::Result<Option<ConsumableHealSpec>> {
    let Some(cons) = root_doc.pointer("/entity_data/stonehearth:consumable") else { return Ok(None) };
    if cons["equipped_only"] == true { return Ok(None); }
    let hp = cons.get("health_healed").and_then(|v| v.as_f64()).unwrap_or(0.0) as f32;
    let default_guts = if cons["script"] == "stonehearth:consumables:scripts:heal_target" { 1.0 } else { 0.0 };
    let guts = cons.get("guts_healed").and_then(Value::as_f64).unwrap_or(default_guts) as f32;
    let mut amounts = [[hp, guts]; 4];
    if let Some(table) = cons.get("consumable_qualities") {
        let invalid = || crate::error::AssetError::Definition(
            lang::tr("assets.vanilla.consumpable_qualities_shall_arrays_up").into());
        let rows = table.as_array().filter(|v| v.len() <= amounts.len()).ok_or_else(invalid)?;
        let mut current = [hp, guts];
        for (index, amount) in amounts.iter_mut().enumerate() {
            if let Some(row) = rows.get(index).filter(|v| !v.is_null()) {
                let row = row.as_object().ok_or_else(invalid)?;
                let read = |key: &str, base| match row.get(key) {
                    None => Ok(base),
                    Some(value) => value.as_f64().map(|v| v as f32)
                        .filter(|v| v.is_finite() && *v >= 0.0).ok_or_else(invalid),
                };
                current = [read("health_healed", hp)?, read("guts_healed", guts)?];
            }
            *amount = current;
        }
    }
    let cures = super::medicine::cures(&cons["cures_conditions"])?;
    if !amounts.iter().flatten().any(|&value| value > 0.0) && cures.iter().all(|&v| v == 0) { return Ok(None); }
    let mut doses = std::array::from_fn(|_| super::medicine::Dose::default());
    let mut row = &Value::Null;
    for (index, dose) in doses.iter_mut().enumerate() {
        if let Some(v) = cons["consumable_qualities"].get(index).filter(|v| !v.is_null()) { row = v; }
        *dose = super::medicine::Dose::read(cons, row)?;
    }
    Ok(Some(ConsumableHealSpec {
        work_units: cons.get("work_units").and_then(Value::as_u64).unwrap_or(1) as u32,
        required_level: u8::try_from(cons["required_level"].as_u64().unwrap_or(0))
            .map_err(|_| crate::error::AssetError::Definition(lang::tr("assets.vanilla.minimum_level_drug_use_must").into()))?,
        cures, doses: Box::new(doses),
        amounts,
    }))
}

//实体原点和碰撞区可以包含半格坐标。
pub(super) fn extract_vec3(v: Option<&Value>) -> Option<Vec3> {
    let obj = v?.as_object()?;
    Some(Vec3::new(
        obj.get("x").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        obj.get("y").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
        obj.get("z").and_then(|x| x.as_f64()).unwrap_or(0.0) as f32,
    ))
}

//门窗切口用二维矩形描述，上界不占格，墙厚由安装面决定。
fn portal_cut_bounds(cutter: &Value) -> Option<(IVec2, IVec2)> {
    let point = |v: &Value| -> Option<IVec2> {
        Some(IVec2::new(v["x"].as_i64()? as i32, v["y"].as_i64()? as i32))
    };
    let (mut min, mut max) = (IVec2::MAX, IVec2::MIN);
    for rect in cutter.as_array()? {
        min = min.min(point(&rect["min"])?);
        max = max.max(point(&rect["max"])?);
    }
    min.cmplt(max).all().then_some((min, max))
}

//工位操作点需要整组碰撞盒的外边界。
fn region_bounds(regions: &[(IVec3, IVec3)]) -> Option<(IVec3, IVec3)> {
    regions.iter().copied().reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b)))
}

//先保留原始的半开区间，薄地毯和挂毯在任一方向都不能退化成空盒。
pub(crate) fn region_boxes(v: Option<&Value>) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
    v.and_then(Value::as_array).into_iter().flatten().filter_map(|b| {
        let (lo, hi) = (extract_vec3(b.get("min"))?, extract_vec3(b.get("max"))?);
        lo.cmplt(hi).all().then_some((lo, hi))
    })
}

//按格心严格包含划分整数占格，半格边界在四个朝向上保持对称；未覆盖格心的薄盒按实际跨格取整。
pub(super) fn grid_box((lo, hi): (Vec3, Vec3)) -> (IVec3, IVec3) {
    let a = (lo + 0.5).floor();
    let b = (hi - 0.5).ceil();
    let inside = a.cmplt(b);
    let min = Vec3::select(inside, a, lo.floor()).as_ivec3();
    let max = Vec3::select(inside, b, hi.ceil()).as_ivec3();
    (min, max.max(min + IVec3::ONE))
}

//工位和捕猎区域直接使用整数格。
pub(super) fn collision_regions(v: Option<&Value>) -> Vec<(IVec3, IVec3)> {
    region_boxes(v).map(grid_box).collect()
}
