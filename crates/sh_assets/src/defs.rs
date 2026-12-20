use std::collections::HashMap;
use std::sync::Arc;

use serde_json::Value;

use crate::error::AssetError;
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::palette::{BiomeKind, Season};
use crate::vanilla::constants::parse_duration_hours;
use crate::vanilla::items::{ItemMeta, build_unified_resources};
use crate::vanilla::materials::MaterialRegistry;
use crate::vanilla::treasure::{LootTable, TableReader};
use crate::vfs::ModVfs;

mod fields;
mod pollination;
mod fertilizer;
pub use fertilizer::Fertilizer;
pub mod planters;
pub use pollination::{GiantCrop, Pollinator};
mod renewal;
pub use fields::FieldLayout;
pub use renewal::CropRenewal;

// 资源物品大类（兼容旧堆场简类，完整分类由 MaterialMask 承担）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResourceCategory {
    Wood,
    Stone,
    Food,
    Fiber,
    Other,
}

impl ResourceCategory {
    pub fn from_str_loose(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "wood" => Self::Wood,
            "stone" => Self::Stone,
            "fiber" => Self::Fiber,
            "food" => Self::Food,
            _ => Self::Other,
        }
    }
}

// 数据驱动资源 ID（2 字节 Copy 句柄，热路径 O(1) 零分配索引）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct ResourceId(pub u16);

//物品的资源定义同时保留摆放后的实体和入库前的物品形态。
#[derive(Debug, Clone)]
pub struct ResourceDef {
    //只给组件定义能匹配的实物保留搬运前的编号。
    pub tracked_object: bool,
    pub id: ResourceId,
    pub key: String,
    pub uri: String,
    pub display_name: String,
    pub category: ResourceCategory,
    pub qb_path: String,
    pub icon_path: Option<String>,
    //实体比例用于摆放后的模型，物品比例与上面的物品模型配套。
    pub scale: f32,
    pub iconic_scale: f32,
    pub ordinal: i32,
    pub meta: ItemMeta,
}

//合并实体别名和模组补丁后的物品目录。
#[derive(Debug, Clone)]
pub struct ResourceCatalog {
    pub hauling: crate::gameplay::HaulingRules,
    pub harvesting: crate::gameplay::HarvestRules,
    pub farming: crate::gameplay::FarmingRules,
    pub herding: crate::gameplay::HerdingRules,
    pub animal_work: crate::gameplay::AnimalWorkRules,
    pub careers: crate::gameplay::CareerRules,
    pub native: std::sync::Arc<crate::native::NativeMods>,
    pub mod_work: Vec<crate::native::WorkPlan>,
    pub fuels: crate::fuel::Catalog,
    pub biomes: Vec<crate::biomes::Biome>,
    pub map_options: Vec<crate::map_options::MapOption>,
    pub mod_schedule: crate::native::automation::Schedule,
    pub mechanical: crate::mechanical::Catalog,
    pub encounters: crate::encounters::Catalog,
    pub components: crate::components::Catalog,
    pub needs: Vec<crate::needs::Need>,
    pub water: crate::water::Catalog,
    pub fixtures: crate::fixtures::Catalog,
    pub activities: crate::activities::Catalog,
    pub titles: crate::titles::Catalog,
    pub habitats: crate::habitats::Catalog,
    pub abilities: crate::abilities::Catalog,
    pub creatures: crate::vanilla::monsters_gm::Creatures,
    pub definition_stamp: u64,
    pub active_mods: Vec<crate::mod_manager::ModVersion>,
    pub event_rules: crate::event_rules::RuleBook,
    pub settlement_events: Vec<crate::settlement_events::EventNode>,
    pub items: Vec<ResourceDef>,
    key_to_id: HashMap<String, ResourceId>,
    uri_to_id: HashMap<String, ResourceId>,
    pub wood: ResourceId,
    pub stone: ResourceId,
    pub berry: ResourceId,
    pub fiber: ResourceId,
    pub vanilla: Option<Arc<crate::vanilla::VanillaData>>,
}

impl ResourceCatalog {
    //内置群系沿用界面名称，扩展群系通过各自的词典显示。
    pub fn biome_label(&self, biome: BiomeKind) -> &str {
        if biome.slot < 3 { biome.label() } else {
            &self.vanilla.as_ref().expect("群系目录已加载").ecology.biome(biome).display_name
        }
    }

    //所有物品共用本次加载的材质索引。
    pub fn load_with_materials(
        vfs: &ModVfs,
        registry: &ModRegistry,
        materials: &mut MaterialRegistry,
    ) -> crate::error::Result<Self> {
        build_unified_resources(vfs, registry, materials)
    }

    //合并编译后的实物目录与派工规则，供模拟和客户端共用。
    pub fn from_parts(
        items: Vec<ResourceDef>,
        key_to_id: HashMap<String, ResourceId>,
        uri_to_id: HashMap<String, ResourceId>,
        wood: ResourceId,
        stone: ResourceId,
        berry: ResourceId,
        fiber: ResourceId,
        hauling: crate::gameplay::HaulingRules,
        harvesting: crate::gameplay::HarvestRules,
        farming: crate::gameplay::FarmingRules,
        herding: crate::gameplay::HerdingRules,
        animal_work: crate::gameplay::AnimalWorkRules,
        careers: crate::gameplay::CareerRules,
    ) -> Self {
        Self {
            hauling,
            harvesting,
            farming,
            herding,
            animal_work,
            careers,
            items,
            key_to_id,
            uri_to_id,
            wood,
            stone,
            berry,
            fiber,
            vanilla: None,
            native: Default::default(),
            mod_work: Vec::new(),
            fuels: Default::default(),
            biomes: Vec::new(),
            map_options: Vec::new(),
            mod_schedule: Default::default(),
            mechanical: Default::default(),
            encounters: Default::default(),
            components: Default::default(),
            needs: Vec::new(),
            water: Default::default(),
            fixtures: Default::default(),
            activities: Default::default(),
            titles: Default::default(),
            habitats: Default::default(),
            abilities: Default::default(),
            creatures: Default::default(),
            definition_stamp: 0,
            active_mods: Vec::new(),
            settlement_events: Vec::new(),
            event_rules: Default::default(),
        }
    }

    #[inline]
    pub fn get(&self, id: ResourceId) -> &ResourceDef {
        &self.items[id.0 as usize]
    }

    pub fn find(&self, key_or_uri: &str) -> Option<ResourceId> {
        self.key_to_id
            .get(key_or_uri)
            .or_else(|| self.uri_to_id.get(key_or_uri))
            .copied()
    }

    pub fn ids(&self) -> impl Iterator<Item = ResourceId> {
        (0..self.items.len()).map(|i| ResourceId(i as u16))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

// 数据驱动作物 ID（2 字节 Copy 句柄，支持任意数量外部 Mod 扩展作物）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
pub struct CropId(pub u16);

// 单个作物的 JSON 数据定义（从 all_crops.json + initial_crops.json + *_crop.json 加载）
#[derive(Debug, Clone)]
pub struct CropDef {
    pub id: CropId,
    pub key: String,
    pub uri: String,
    pub display_name: String,
    pub description: String,
    pub icon_path: Option<String>,
    //作物在田时按实体价值逐株计分。
    pub field_worth: f64,
    pub field_appeal: f32,
    pub stage_qb_paths: Vec<String>,
    pub mature_models: Vec<String>,
    pub pollinatable: bool,
    pub giant: Option<GiantCrop>,
    pub rot_qb_path: Option<String>,
    pub stage_duration: f32,
    off_season_rate: f32,
    pub preferred_seasons: Vec<Season>,
    pub preferred_by_biome: HashMap<BiomeKind, Vec<Season>>,
    pub drop_resource: ResourceId,
    pub stacks_per_harvest: u16,
    //每清理一株独立抽一次，附产物不占用农夫手里的收获篮。
    pub harvest_loot: Option<LootTable>,
    //留株采收使用独立的结果期，休眠季和落果季由作物定义指定。
    pub renewal: Option<CropRenewal>,
    //收获后从指定的生长阶段重新计时，不需要再次播种。
    pub post_harvest_stage: Option<u8>,
    pub level_requirement: u8,
    pub is_initial_default: bool,
    //空产物阶段的下标，成熟后没有模型变化的阶段也逐次计时。
    pub rot_stage: Option<u8>,
    pub model_scale: f32,
    //仅在作物显式指定模型原点离地高度时覆盖渲染器的根部对齐。
    pub ridge_y_offset: Option<f32>,
    pub ordinal: i32,
}

impl CropDef {
    #[inline]
    pub fn mature_stage(&self) -> u8 {
        self.stage_qb_paths.len().saturating_sub(1) as u8
    }

    #[inline]
    pub fn is_preferred_season(&self, season: Season) -> bool {
        self.preferred_seasons.is_empty() || self.preferred_seasons.contains(&season)
    }

    #[inline]
    pub fn is_preferred_in_biome(&self, biome: BiomeKind, season: Season) -> bool {
        match self.preferred_by_biome.get(&biome).or_else(|| self.preferred_by_biome.get(&biome.base())) {
            Some(list) => list.contains(&season),
            //没有配置该群系的适宜季时全年正常生长。
            None => true,
        }
    }

    #[inline]
    pub fn growth_rate(&self, season: Season) -> f32 {
        if self.is_preferred_season(season) {
            1.0
        } else {
            self.off_season_rate
        }
    }

    #[inline]
    pub fn growth_rate_in_biome(&self, biome: BiomeKind, season: Season) -> f32 {
        if self.is_preferred_in_biome(biome, season) {
            1.0
        } else {
            self.off_season_rate
        }
    }
}

// 全量作物注册表（读取 stonehearth:farmer:all_crops 并自动融合所有 Mod mixintos）
#[derive(Debug, Clone)]
pub struct CropCatalog {
    pub items: Vec<CropDef>,
    pub scoring: crate::vanilla::farming::FieldScoring,
    pub underfarm: Option<Underfarm>,
    pub layouts: Vec<FieldLayout>,
    pub pollinators: std::collections::BTreeMap<String, Pollinator>,
    pub fertilizers: std::collections::BTreeMap<ResourceId, Fertilizer>,
    pub planters: Option<planters::Planters>,
    key_to_id: HashMap<String, CropId>,
}

//矿洞种植单独声明地面和作物限制，按作物编号直接查询播种资格。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Underfarm {
    pub allow_disable_harvest: bool,
    pub max_side: u8,
    pub dirt: bool,
    pub rock: bool,
    pub allowed: Vec<bool>,
}

//存档和联机共用目录身份检查，已生成的宝箱还引用营地和财富门槛。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CatalogKeys {
    building_materials: Vec<(String, ResourceId, u32, Vec<ResourceId>)>,
    mechanical: crate::mechanical::Catalog,
    encounters: crate::encounters::Catalog,
    fuels: crate::fuel::Catalog,
    biomes: Vec<(String, crate::palette::Climate)>,
    #[serde(default)] kingdoms: Vec<(String, u8)>,
    map_stamp: u64,
    minerals: Vec<(String, String)>,
    skills: Vec<(String, String)>,
    statuses: Vec<String>,
    components: crate::components::Catalog,
    needs: Vec<crate::needs::Need>,
    water: crate::water::Catalog,
    fixtures: crate::fixtures::Catalog,
    activities: crate::activities::Catalog,
    titles: crate::titles::Catalog,
    habitats: crate::habitats::Catalog,
    work: Vec<(String, String, u32, u8, crate::native::WorkPlan)>,
    occupations: Vec<(String, bool, bool)>,
    resources: Vec<(String, String)>,
    crops: Vec<(String, String)>,
    renewal_seasons: Vec<(CropId, [bool; 4])>,
    underfarm: Option<Underfarm>,
    layouts: Vec<FieldLayout>,
    golems: Vec<(ResourceId, crate::vanilla::items::GolemJob)>,
    flora: Vec<String>,
    treasures: Vec<ResourceId>,
    camp_tiers: Vec<(String, u32, String)>,
}

//只固定营地宝箱的身份，已有档位的掉落内容仍可通过模组调整。
fn camp_tiers(resources: &ResourceCatalog) -> impl Iterator<Item = (&str, u32, &str)> {
    resources.vanilla.iter().flat_map(|data| &data.treasure.camps).flat_map(|(key, camp)| {
        camp.tiers.iter().map(move |(&threshold, tier)| (key.as_str(), threshold, tier.uri.as_str()))
    })
}

//在途工作还保留工位与领料进度，配料顺序改变时不能接续旧批次。
fn work_keys(resources: &ResourceCatalog) -> impl Iterator<Item = (&str, &str, u32, u8, &crate::native::WorkPlan)> {
    resources.native.hooks(crate::native::Point::Work).iter().zip(&resources.mod_work).map(|(h, plan)| {
        let w = h.def.work.as_ref().unwrap();
        (h.def.id.as_str(), h.def.subject.as_str(), w.ticks.get(), w.min_level, plan)
    })
}

impl CatalogKeys {
    //同时保留短键和完整 URI，防止同名物品被另一个模组替换。
    pub fn capture(resources: &ResourceCatalog, crops: &CropCatalog) -> Self {
        Self {
            building_materials: resources.vanilla.iter().flat_map(|v| &v.construction.rules)
                .map(|r| (r.tag.clone(), r.id, r.stacks, r.candidates.clone())).collect(),
            skills: resources.abilities.skills.iter().map(|s| (s.id.clone(), s.job.clone())).collect(),
            statuses: resources.abilities.statuses.iter().map(|s| s.id.clone()).collect(),
            components: resources.components.clone(),
            mechanical: resources.mechanical.clone(),
            encounters: resources.encounters.clone(),
            needs: resources.needs.clone(),
            water: resources.water.clone(),
            fixtures: resources.fixtures.clone(),
            activities: resources.activities.clone(),
            titles: resources.titles.clone(),
            habitats: resources.habitats.clone(),
            fuels: resources.fuels.clone(),
            biomes: resources.biomes.iter().map(|b| (b.id.clone(), b.kind.climate)).collect(),
            kingdoms: resources.vanilla.iter().flat_map(|d| &d.kingdoms).map(|p| (p.id.clone(), p.base)).collect(),
            map_stamp: resources.native.map_stamp(&resources.map_options),
            minerals: resources.vanilla.iter().flat_map(|data| &data.landmarks.minerals)
                .map(|m| (m.tag.clone(), m.kind.clone())).collect(),
            work: work_keys(resources).map(|(id, job, ticks, level, plan)| {
                (id.to_owned(), job.to_owned(), ticks, level, plan.clone())
            }).collect(),
            occupations: resources.vanilla.as_ref().map(|v| v.jobs.extensions.clone()).unwrap_or_default(),
            resources: resources.items.iter().map(|r| (r.key.clone(), r.uri.clone())).collect(),
            crops: crops.items.iter().map(|c| (c.key.clone(), c.uri.clone())).collect(),
            renewal_seasons: crops.renewal_seasons().collect(),
            underfarm: crops.underfarm.clone(),
            layouts: crops.layouts.clone(),
            golems: resources.items.iter().filter_map(|r| Some((r.id, r.meta.golem?.job))).collect(),
            flora: resources.vanilla.iter().flat_map(|data| &data.landmarks.flora).map(|f| f.node.uri.clone()).collect(),
            treasures: resources.items.iter().filter(|r| r.meta.open_loot).map(|r| r.id).collect(),
            camp_tiers: camp_tiers(resources).map(|(key, n, uri)| (key.to_owned(), n, uri.to_owned())).collect(),
        }
    }

    //只为第一个差异拼接说明，目录一致时不分配字符串。
    pub fn check(&self, resources: &ResourceCatalog, crops: &CropCatalog) -> Result<(), String> {
        let building = resources.vanilla.iter().flat_map(|v| &v.construction.rules)
            .map(|r| (&r.tag, r.id, r.stacks, &r.candidates));
        if !self.building_materials.iter().map(|(tag, id, n, ids)| (tag, *id, *n, ids)).eq(building) {
            return Err("建材标签、顺序、每件格数或适用物品不一致，请恢复相同的建材定义。".into());
        }
        if self.mechanical != resources.mechanical {
            return Err("机械端口、动力或自动生产配方已变化，请恢复相同的机械定义。".into());
        }
        if self.encounters != resources.encounters {
            return Err("模组商人或交付委托已变化，请恢复相同的剧情定义。".into());
        }
        if !self.biomes.iter().map(|(id, c)| (id, c)).eq(resources.biomes.iter().map(|b| (&b.id, &b.kind.climate))) {
            return Err("群系标识、顺序或气候原型不一致".into());
        }
        if self.minerals.iter().map(|(tag, kind)| (tag, kind)).ne(resources.vanilla.iter()
            .flat_map(|data| &data.landmarks.minerals).map(|m| (&m.tag, &m.kind))) {
            return Err("矿石材质或开采类别已变化，请恢复对应的地形定义。".into());
        }
        if self.kingdoms.iter().map(|(id, base)| (id, *base)).ne(resources.vanilla.iter()
            .flat_map(|v| &v.kingdoms).map(|k| (&k.id, k.base))) {
            return Err("王国标识、基础王国或顺序不一致".into());
        }
        if self.map_stamp != resources.native.map_stamp(&resources.map_options) {
            return Err("地图选项或生成器已变化，请恢复建图时的模组和加载顺序。".into());
        }
        if self.fuels != resources.fuels { return Err("工位燃料定义不一致，无法恢复已装填的工位".into()); }
        check_order("技能", &self.skills, resources.abilities.skills.iter().map(|s| (&s.id, &s.job)))?;
        if self.needs != resources.needs {
            return Err("居民需求、消耗品或顺序发生变化，请恢复相同的需求定义。".into());
        }
        if self.water != resources.water {
            return Err("水利设备或灌溉定义已变化，请恢复对应的模组定义。".into());
        }
        if self.habitats != resources.habitats {
            return Err("畜种顺序或动物栖息地定义已变化，请恢复对应的模组定义。".into());
        }
        if self.fixtures != resources.fixtures {
            return Err("配件安装限制或表现状态已变化，请恢复对应的模组定义。".into());
        }
        if self.activities != resources.activities {
            return Err("设施操作或供餐规则已变化，请恢复对应的模组定义。".into());
        }
        if self.titles != resources.titles {
            return Err("称号与声望规则已变化，请恢复对应的模组定义。".into());
        }
        if self.statuses.iter().ne(resources.abilities.statuses.iter().map(|s| &s.id)) {
            return Err("状态定义或顺序已变化，请恢复对应的战斗定义。".into());
        }
        //旧记录只覆盖已写字段。允许调整默认值或增加字段，已有字段的类型必须一致。
        for (id, old) in &self.components {
            let Some(new) = resources.components.get(id) else { return Err(format!("缺少实体组件 {id}")); };
            if old.entity != new.entity || old.automatic != new.automatic || old.subject != new.subject
                || old.defaults.numbers.keys().any(|key| !new.defaults.numbers.contains_key(key))
                || old.defaults.texts.keys().any(|key| !new.defaults.texts.contains_key(key)) {
                return Err(format!("实体组件 {id} 的绑定或字段类型已变化，请恢复对应的组件定义。"));
            }
        }
        if self.work.iter().map(|(id, job, ticks, level, plan)| (id.as_str(), job.as_str(), *ticks, *level, plan)).ne(work_keys(resources)) {
            return Err("模组工作目录、职业要求、工位或用料不同，请恢复相同的工作定义与加载顺序。".to_owned());
        }
        if self.occupations.iter().ne(resources.vanilla.iter().flat_map(|v| &v.jobs.extensions)) {
            return Err("扩展职业的标识或工种发生变化，请恢复相同的职业定义。".to_owned());
        }
        check_order("物品", &self.resources, resources.items.iter().map(|r| (&r.key, &r.uri)))?;
        if self.treasures.iter().copied().ne(resources.items.iter().filter(|r| r.meta.open_loot).map(|r| r.id))
            || self.camp_tiers.iter().map(|(key, n, uri)| (key.as_str(), *n, uri.as_str())).ne(camp_tiers(resources))
        {
            return Err("可开启的宝藏或营地奖励档位已变化，请恢复对应的宝箱与营地定义。".to_owned());
        }
        if self.flora.iter().ne(resources.vanilla.iter().flat_map(|data| &data.landmarks.flora).map(|f| &f.node.uri)) {
            return Err("地标植物的物种或顺序发生变化，请使用相同的地标定义。".to_owned());
        }
        //工种决定已部署实体的骨架和可执行任务，重载时不能沿用旧工种的进行中任务。
        if self.golems.iter().copied().ne(resources.items.iter().filter_map(|r| Some((r.id, r.meta.golem?.job)))) {
            return Err("魔像的物品标识或工作类型发生变化，请使用相同的魔像定义。".to_owned());
        }
        check_order("作物", &self.crops, crops.items.iter().map(|c| (&c.key, &c.uri)))?;
        if self.renewal_seasons.iter().copied().ne(crops.renewal_seasons()) {
            return Err("多年生作物或结果季已变化，请恢复对应的种植定义。".into());
        }
        if self.underfarm != crops.underfarm {
            return Err("地下农田的地面或选种限制已变化，请恢复对应的种植定义。".into());
        }
        if self.layouts != crops.layouts {
            return Err("农田布局或选种限制已变化，请恢复对应的种植定义。".into());
        }
        Ok(())
    }
}

//左侧是存档、客机或重载前的目录，右侧是准备使用的目录。
fn check_order<'a>(
    kind: &str,
    recorded: &[(String, String)],
    mut current: impl Iterator<Item = (&'a String, &'a String)>,
) -> Result<(), String> {
    for (i, (key, uri)) in recorded.iter().enumerate() {
        let Some((now, path)) = current.next() else {
            return Err(format!("缺少{kind} #{i}「{key}」({uri})"));
        };
        if now != key || path != uri {
            return Err(format!("{kind} #{i} 从「{key}」({uri}) 变为「{now}」({path})"));
        }
    }
    if let Some((key, uri)) = current.next() {
        return Err(format!("多出{kind} #{}「{key}」({uri})", recorded.len()));
    }
    Ok(())
}

//种植清单支持布尔键值表和字符串数组，禁用项不计入可选范围。
pub(crate) fn collect_initial_crops(value: &Value, keys: &mut impl Extend<String>) {
    match value {
        Value::Object(entries) => keys.extend(entries.iter().filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(k, _)| k.clone())),
        Value::Array(entries) => keys.extend(entries.iter().filter_map(Value::as_str).map(str::to_owned)),
        _ => {}
    }
}

impl CropCatalog {
    //休眠株没有计时器，重载和读档时必须保持同样的结果季。
    fn renewal_seasons(&self) -> impl Iterator<Item = (CropId, [bool; 4])> + '_ {
        self.items.iter().filter_map(|c| Some((c.id, c.renewal?.duration.map(|d| d.is_some()))))
    }

    //把播种门槛、成熟产物和生长周期编译成农夫与服务端共用的作物表。
    pub(crate) fn load(reader: &TableReader<'_>,
        constants: &crate::vanilla::constants::VanillaConstants) -> crate::error::Result<Self> {
        let (vfs, registry, resources) = (reader.vfs, reader.registry, reader.resources);
        let mut initial_keys: std::collections::HashSet<String> = std::collections::HashSet::new();
        let init_doc = registry.load_merged_json(vfs, "stonehearth:farmer:initial_crops")?;
        if let Some(map) = init_doc.get("crops_by_kingdom").and_then(|v| v.as_object())
        {
            for list in map.values() { collect_initial_crops(list, &mut initial_keys); }
        }

        let mut candidates: Vec<(i32, String, String, u8, bool)> = Vec::new();
        let doc = registry.load_merged_json(vfs, "stonehearth:farmer:all_crops")?;
        {
            let map = doc["crops"].as_object()
                .ok_or_else(|| AssetError::Definition("stonehearth:farmer:all_crops 缺少 crops 对象".into()))?;
            for (key, val) in map {
                if key == "fallow" {
                    continue;
                }
                let crop_uri = val["crop_type"].as_str()
                    .ok_or_else(|| AssetError::Definition(format!("作物 {key} 缺少 crop_type")))?;
                if crop_uri == "fallow" {
                    continue;
                }
                let ord = val.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(50) as i32;
                let lv = match val.get("level_requirement") {
                    None => 0,
                    Some(n) => n.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(||
                        AssetError::Definition(format!("作物 {key} 的 level_requirement 必须是 0 至 255 的整数")))?,
                };
                let is_init = initial_keys.is_empty() || initial_keys.contains(key);
                candidates.push((ord, key.clone(), crop_uri.to_string(), lv, is_init));
            }
        }
        candidates.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

        let mut items = Vec::new();
        let mut key_to_id = HashMap::new();

        for (ord, key, uri, level_requirement, is_initial_default) in candidates {
            let row = &doc["crops"][&key];
            let giant = row.get("sh_core:giant").map(|r| GiantCrop::read(r, &key, resources)).transpose()?;
            let pollinatable = row.get("pollinatable").map(|v| v.as_bool()
                .ok_or_else(|| AssetError::Definition(format!("作物 {key} 的 pollinatable 必须为布尔值"))))
                .transpose()?.unwrap_or(true);
            let mut mature_models = Vec::new();
            if let Some(models) = row.get("mature_models") {
                let invalid = || AssetError::Definition(format!("作物 {key} 成熟模型无效"));
                for model in models.as_array().ok_or_else(invalid)? {
                    let path = registry.resolve_uri(model.as_str().ok_or_else(invalid)?, "stonehearth:farmer:all_crops")?;
                    if !vfs.contains_file(&path) { return Err(AssetError::Definition(format!("作物 {key} 缺少模型 {path}"))); }
                    mature_models.push(path);
                }
            }
            let vfs_path = registry.resolve_uri(&uri, "")?;
            let doc = registry.load_merged_json(vfs, &uri)?;
            let vfs_path = registry.entity_json_path(&vfs_path);
            let (stage_qb_paths, rot_qb_path, rot_stage) = extract_crop_stage_qbs(vfs, registry, &doc, &vfs_path, &key)?;
            if stage_qb_paths.len() + usize::from(rot_qb_path.is_some()) + mature_models.len() > 256 {
                return Err(AssetError::Definition(format!("作物 {key} 模型总数超过 256")));
            }

            let icon_path = doc
                .pointer("/entity_data/stonehearth:catalog/icon")
                .and_then(|v| v.as_str())
                .and_then(|s| registry.resolve_uri(s, &vfs_path).ok())
                .filter(|p| vfs.contains_file(p));

            let raw_name = doc
                .pointer("/entity_data/stonehearth:catalog/display_name")
                .and_then(|v| v.as_str())
                .unwrap_or(&key);
            let raw_desc = doc
                .pointer("/entity_data/stonehearth:catalog/description")
                .and_then(|v| v.as_str())
                .unwrap_or("");
            let display_name = resolve_text(raw_name);
            let description = resolve_text(raw_desc);

            let stage_duration = growth_time(&key, &doc["components"]["stonehearth:growing"], constants.sim_secs_per_hour)?;
            let preferred_by_biome = parse_preferred_seasons_by_biome(&doc, resources);
            let preferred_seasons = preferred_by_biome
                .get(&BiomeKind::TEMPERATE)
                .cloned()
                .unwrap_or_else(|| vec![Season::Spring, Season::Summer, Season::Autumn, Season::Winter]);
            let drop_resource = harvest_product(&doc, &key, resources)?;
            let stacks_per_harvest = row.get("stacks_per_harvest").map(|n| {
                n.as_u64().and_then(|v| u16::try_from(v).ok())
                    .filter(|&v| v != 0 && v <= resources.get(drop_resource).meta.max_stacks)
                    .ok_or_else(|| AssetError::Definition(format!("作物 {key} 的采收量必须为正数且不能超过篮子容量")))
            }).transpose()?.unwrap_or(1);
            let harvest_loot = doc["components"].get("stonehearth:loot_drops")
                .map(|table| reader.read(&uri, table)).transpose()?;
            let renewal = doc["components"]["stonehearth:crop"].get("sh_core:renewal")
                .map(|row| CropRenewal::load(&key, row, constants.sim_secs_per_hour)).transpose()?;
            let post_harvest_stage = doc["components"]["stonehearth:crop"].get("post_harvest_stage")
                .map(|v| v.as_u64().and_then(|n| u8::try_from(n).ok())
                    .filter(|&n| usize::from(n) + 1 < stage_qb_paths.len() && renewal.is_none())
                    .ok_or_else(|| AssetError::Definition(format!("作物 {key} 采后生长阶段无效或与结果期冲突"))))
                .transpose()?;
            let model_scale = doc
                .pointer("/components/render_info/scale")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32)
                .unwrap_or_else(|| default_crop_scale(&key));
            let ridge_y_offset = doc
                .pointer("/entity_data/sh_rust:crop_visual/ridge_y_offset")
                .and_then(|v| v.as_f64())
                .map(|v| v as f32);

            let id = CropId(items.len() as u16);
            key_to_id.insert(key.clone(), id);
            items.push(CropDef {
                id,
                key,
                uri,
                display_name,
                description,
                icon_path,
                field_appeal: crate::vanilla::appeal::entity_value(&doc),
                field_worth: doc.pointer("/entity_data/stonehearth:net_worth/value_in_gold")
                    .and_then(|n| n.as_f64()).unwrap_or(0.0),
                stage_qb_paths,
                mature_models, pollinatable, giant,
                rot_qb_path,
                stage_duration,
                off_season_rate: constants.fields.off_season_rate,
                preferred_seasons,
                preferred_by_biome,
                drop_resource,
                stacks_per_harvest,
                harvest_loot,
                renewal,
                post_harvest_stage,
                level_requirement,
                is_initial_default,
                rot_stage,
                model_scale,
                ridge_y_offset,
                ordinal: ord,
            });
        }

        let underfarm = doc.pointer("/field_types/underfarm").map(|rule| {
            let max_side = rule.pointer("/size/max").and_then(Value::as_u64)
                .and_then(|v| u8::try_from(v).ok()).filter(|v| *v > 0)
                .ok_or_else(|| AssetError::Definition("地下农田的 size.max 必须是正整数且不超过 255".into()))?;
            let dirt = rule["terrain"]["dirt"] == true;
            let rock = rule["terrain"]["rock"] == true;
            let allowed: Vec<_> = items.iter().map(|c| doc["crops"][&c.key]["field_types"]["underfarm"] == true).collect();
            if !(dirt || rock) || !allowed.contains(&true) {
                return Err(AssetError::Definition("地下农田至少需要一种允许的地面和一种可播种作物".into()));
            }
            let allow_disable_harvest = rule["allow_disable_harvest"] == true;
            Ok(Underfarm { max_side, dirt, rock, allowed, allow_disable_harvest })
        }).transpose()?;
        let layouts = FieldLayout::load(&doc, &items)?;
        let pollinators = Pollinator::load(reader, &doc)?;
        let fertilizers = Fertilizer::load(reader, &doc)?;
        let planters = planters::Planters::load(reader, &doc)?;
        Ok(Self { items, key_to_id, scoring: constants.fields, underfarm, layouts, pollinators, fertilizers, planters })
    }

    #[inline]
    pub fn get(&self, id: CropId) -> &CropDef {
        &self.items[id.0 as usize]
    }

    pub fn find(&self, key: &str) -> Option<CropId> {
        self.key_to_id.get(key).copied()
    }

    pub fn ids(&self) -> impl Iterator<Item = CropId> {
        (0..self.items.len()).map(|i| CropId(i as u16))
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

//以产物变空的阶段确定枯萎时间，未更换模型的阶段同样经过一个完整的生长周期。
fn extract_crop_stage_qbs(
    vfs: &ModVfs,
    registry: &ModRegistry,
    doc: &Value,
    vfs_path: &str,
    key: &str,
) -> crate::error::Result<(Vec<String>, Option<String>, Option<u8>)> {
    let variants = doc.pointer("/components/model_variants").and_then(|v| v.as_object());
    let harvest_thresh = doc
        .pointer("/components/stonehearth:crop/harvest_threshhold")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let stages = doc
        .pointer("/components/stonehearth:growing/growth_stages")
        .and_then(|v| v.as_array());

    let mut out = Vec::new();
    let mut rot_qb = None;
    let mut mature = false;
    let mut rot_stage = None;
    if let (Some(vars), Some(arr)) = (variants, stages) {
        for (index, st) in arr.iter().enumerate() {
            let model_name = st.get("model_name").and_then(Value::as_str).unwrap_or("");
            if mature {
                if doc["components"]["stonehearth:crop"]["resource_pairings"][model_name] == "" {
                    rot_stage = Some(u8::try_from(index)
                        .map_err(|_| AssetError::Definition(format!("作物 {key} 的枯萎阶段超出范围")))?);
                    rot_qb = lookup_variant_qb(vfs, registry, vars, model_name, vfs_path);
                    break;
                }
                continue;
            }
            //没有换模型的生长阶段也占一整个周期，不能因缺少新外观而提前成熟。
            let path = lookup_variant_qb(vfs, registry, vars, model_name, vfs_path)
                .or_else(|| out.last().cloned())
                .or_else(|| lookup_variant_qb(vfs, registry, vars, "default", vfs_path))
                .ok_or_else(|| AssetError::Definition(format!("作物 {key} 第 {} 阶段没有可用模型", index + 1)))?;
            out.push(path);
            mature = !model_name.is_empty() && model_name == harvest_thresh;
        }
    }
    if !mature || out.len() > usize::from(u8::MAX) {
        return Err(AssetError::Definition(format!("作物 {key} 的成熟阶段 {harvest_thresh} 未定义或超出范围")));
    }
    Ok((out, rot_qb, rot_stage))
}

//按生长阶段对应的模型名取出首个体素资源。
fn lookup_variant_qb(
    vfs: &ModVfs,
    registry: &ModRegistry,
    variants: &serde_json::Map<String, Value>,
    model_name: &str,
    base_path: &str,
) -> Option<String> {
    let models = variants.get(model_name)?.get("models")?;
    let first = match models {
        Value::Array(arr) => arr.first()?,
        Value::String(_) => models,
        _ => return None,
    };
    let raw = match first {
        Value::String(s) => s.as_str(),
        Value::Object(o) => o.get("value").and_then(|v| v.as_str())?,
        _ => return None,
    };
    let resolved = registry.resolve_uri(raw, base_path).ok()?;
    vfs.contains_file(&resolved).then_some(resolved)
}

//阶段时长优先采用明确的秒数，其余使用当前日历的游戏小时。
fn growth_time(key: &str, growing: &Value, seconds_per_hour: f32) -> crate::error::Result<f32> {
    let time = if let Some(raw) = growing.get("stage_duration_secs") {
        raw.as_f64().map(|n| n as f32)
    } else {
        growing["growth_period"].as_str().and_then(parse_duration_hours).map(|hours| hours * seconds_per_hour)
    };
    time.filter(|v| v.is_finite() && *v > 0.0)
        .ok_or_else(|| AssetError::Definition(format!("作物 {key} 需要有效的生长周期 growth_period 或 stage_duration_secs")))
}

//将每种群系的适宜季映射到模拟端枚举。
fn parse_preferred_seasons_by_biome(doc: &Value, resources: &ResourceCatalog) -> HashMap<BiomeKind, Vec<Season>> {
    let mut map = HashMap::new();
    let Some(ps) = doc.pointer("/components/stonehearth:growing/preferred_seasons").and_then(|v| v.as_object()) else {
        return map;
    };
    for (biome_uri, arr_val) in ps {
        let Some(biome) = resources.biomes.iter().find(|b| b.id == *biome_uri
            || b.kind.slot < 3 && b.kind.key() == biome_uri).map(|b| b.kind) else { continue };
        let mut seasons = Vec::new();
        if let Some(arr) = arr_val.as_array() {
            for s in arr {
                match s.as_str().unwrap_or("") {
                    "spring" => seasons.push(Season::Spring),
                    "summer" => seasons.push(Season::Summer),
                    "autumn" => seasons.push(Season::Autumn),
                    "winter" => seasons.push(Season::Winter),
                    _ => {}
                }
            }
        }
        map.insert(biome, seasons);
    }
    map
}

//采收只采用成熟阶段的指定产物，避免把幼果或其他作物发给农夫。
fn harvest_product(doc: &Value, key: &str, resources: &ResourceCatalog) -> crate::error::Result<ResourceId> {
    let crop = &doc["components"]["stonehearth:crop"];
    let threshold = crop["harvest_threshhold"].as_str().filter(|s| !s.is_empty())
        .ok_or_else(|| AssetError::Definition(format!("作物 {key} 缺少成熟阶段 harvest_threshhold")))?;
    let uri = crop["resource_pairings"][threshold].as_str().filter(|s| !s.is_empty())
        .ok_or_else(|| AssetError::Definition(format!("作物 {key} 的成熟阶段 {threshold} 缺少采收产物")))?;
    resources.find(uri).ok_or_else(|| AssetError::Definition(format!(
        "作物 {key} 的成熟阶段 {threshold} 引用了未登记的产物 {uri}")))
}

//没有单独设置尺寸的作物沿用对应外观的默认缩放。
fn default_crop_scale(key: &str) -> f32 {
    match key {
        "corn" | "silkweed" => 0.13,
        "wheat" => 0.10,
        _ => 0.11,
    }
}
