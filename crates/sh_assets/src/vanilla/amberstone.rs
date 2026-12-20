use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};

use super::{JobCatalog, MaterialRegistry, MonstersAndGmCatalog, TraitsAndThoughtsCatalog, treasure::TableReader};
use crate::error::{AssetError, Result};

mod dispatch;
pub use dispatch::{Dispatch, Seat, Visit};

//初次接触、物资援助和定居共用一份氏族定义。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Rules {
    vegetable_tags: String,
    #[serde(skip_deserializing)]
    pub vegetable_baskets: Vec<bool>,
    #[serde(skip_deserializing)]
    pub shared_recipes: Vec<String>,
    #[serde(skip_deserializing)]
    pub dispatches: BTreeMap<String, Dispatch>,
    #[serde(default)]
    pub partnerships: BTreeMap<String, Partnership>,
    #[serde(skip_deserializing)]
    pub visit: Visit,
    pub carrots: Delivery,
    pub trade: Delivery,
    pub heirbloom: Delivery,
    pub relief: Delivery,
    pub bandages: Delivery,
    pub rescue: Delivery,
    pub housing: Housing,
}

//各王国通过战役补丁指定本族可交付的物资、外派任务和返乡工艺。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Partnership {
    pub relief: Delivery,
    pub bandages: Delivery,
    pub rescue: Delivery,
    pub heirbloom: bool,
    pub borrow: Vec<String>,
    pub recipe_mission: String,
    pub workshop_mission: String,
    pub recipes: Vec<String>,
    pub dialogue: BTreeMap<String, BTreeMap<String, String>>,
}

//委托保留显示顺序，同一清单可包含指定物品和任意品种的菜篮。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Delivery {
    pub title: String,
    pub items: Vec<Supply>,
}

//指定物品使用跨包标识，菜篮按材料标签筛选。
#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Supply {
    Item { key: String, label: String, count: u32 },
    Vegetables { count: u32 },
}

//两位来访者各需要一张空床。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Housing {
    pub pedestal: String,
    pub radius: i32,
    pub min_appeal: f32,
    pub residents: [String; 2],
}

impl Rules {
    //先解析合并后的材料表达式，统计库存时直接用资源编号查表。
    pub(super) fn load(
        reader: &TableReader<'_>, materials: &MaterialRegistry, gm: &MonstersAndGmCatalog,
        jobs: &JobCatalog, thoughts: &TraitsAndThoughtsCatalog,
    ) -> Result<Self> {
        let mut rules: Self = reader.registry.definition(reader.vfs, "sh_core:amberstone")?;
        //氏族分别传授石匠与织工的手艺，两个节点在同一轮交谈结束时结算。
        let story = gm.campaigns.iter().find(|c| c.key == "amberstone")
            .ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.without_amberstone").into()))?;
        rules.load_dispatches(reader, story, jobs, thoughts)?;
        for key in ["40_grant_recipes_mason", "40_grant_recipes_weaver"] {
            let node = story.encounter(key)
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.amber_stone_s_missing_recipe", &[format_args!("{key}")])))?;
            rules.shared_recipes.extend(super::recipes::recipe_grants(&node["unlock_recipe_info"], key)?);
        }
        let invalid = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.sh_core_amberstone_s_invalid", &[format_args!("{field}")]));
        let (mask, extra) = materials.query_mask(&rules.vegetable_tags)
            .ok_or_else(|| invalid(&rules.vegetable_tags))?;
        rules.vegetable_baskets = reader.resources.items.iter().map(|item| {
            item.meta.material_mask.contains_all(mask)
                && extra.iter().all(|tag| item.meta.extra_tags.contains(tag))
        }).collect();
        for (name, order) in [
            ("carrots", &rules.carrots), ("trade", &rules.trade), ("heirbloom", &rules.heirbloom),
            ("relief", &rules.relief), ("bandages", &rules.bandages), ("rescue", &rules.rescue),
        ] {
            if order.title.trim().is_empty() || order.items.is_empty() {
                return Err(invalid(name));
            }
            for item in &order.items {
                match item {
                    Supply::Item { key, label, count } => {
                        if key.trim().is_empty() || label.trim().is_empty() || *count == 0 {
                            return Err(invalid(&lang::trf("assets.vanilla.items", &[format_args!("{name}"), format_args!("{key}")])));
                        }
                    }
                    Supply::Vegetables { count } => {
                        if *count == 0 || !rules.vegetable_baskets.contains(&true) {
                            return Err(invalid(&lang::trf("assets.vanilla.number_food_baskets_material_conditions", &[format_args!("{name}")])));
                        }
                    }
                }
            }
        }
        for (kingdom, p) in &rules.partnerships {
            for key in p.borrow.iter().chain([&p.recipe_mission, &p.workshop_mission]) {
                if !rules.dispatches.contains_key(key) {
                    return Err(invalid(&lang::trf("assets.vanilla.lack_field_missions", &[format_args!("{kingdom}"), format_args!("{key}")])));
                }
            }
            for order in [&p.relief, &p.bandages, &p.rescue] {
                if order.title.trim().is_empty() || order.items.is_empty() || order.items.iter().any(|item| match item {
                    Supply::Item { key, label, count } => reader.resources.find(key).is_none() || label.is_empty() || *count == 0,
                    Supply::Vegetables { count } => *count == 0,
                }) {
                    return Err(invalid(&lang::trf("assets.vanilla.mandate_delivery", &[format_args!("{kingdom}"), format_args!("{}", order.title)])));
                }
            }
        }
        let h = &rules.housing;
        if h.radius < 1 || !h.min_appeal.is_finite() || h.pedestal.is_empty()
            || h.residents.iter().any(|s| s.trim().is_empty()) {
            return Err(invalid("housing"));
        }
        Ok(rules)
    }
}
