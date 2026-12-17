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
    pub dispatches: std::collections::BTreeMap<String, Dispatch>,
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
            .ok_or_else(|| AssetError::Definition("缺少琥珀石村战役".into()))?;
        rules.load_dispatches(reader, story, jobs, thoughts)?;
        for key in ["40_grant_recipes_mason", "40_grant_recipes_weaver"] {
            let node = story.encounter(key)
                .ok_or_else(|| AssetError::Definition(format!("琥珀石村缺少配方传授节点 {key}")))?;
            rules.shared_recipes.extend(super::recipes::recipe_grants(&node["unlock_recipe_info"], key)?);
        }
        let invalid = |field: &str| AssetError::Definition(format!("sh_core:amberstone 的 {field} 无效"));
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
                            return Err(invalid(&format!("{name} 的物品 {key}")));
                        }
                    }
                    Supply::Vegetables { count } => {
                        if *count == 0 || !rules.vegetable_baskets.contains(&true) {
                            return Err(invalid(&format!("{name} 的菜篮数量或材料条件")));
                        }
                    }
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
