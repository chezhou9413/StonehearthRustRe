mod grants;
mod stage;
pub use stage::UnattendedStage;
pub mod work;

pub(super) use grants::{check_grants, recipe_grant, recipe_grants};
use std::collections::{BTreeMap, HashMap};

use serde_json::Value;

use crate::defs::{ResourceCatalog, ResourceId};
use crate::error::{AssetError, Result};
use crate::i18n::resolve_text;
use crate::manifest::ModRegistry;
use crate::vanilla::jobs::JobCatalog;
use crate::vanilla::materials::MaterialRegistry;
use std::sync::Arc;
use crate::vfs::ModVfs;

// 配方编号句柄（2 字节 Copy）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecipeId(pub u16);

// 单个配方原料要求（支持按具体物品 URI 或按材质标签位掩码匹配）
#[derive(Debug, Clone)]
pub enum RecipeIngredientMatcher {
    Exact(ResourceId),
    Material(Arc<[ResourceId]>),
}

#[derive(Debug, Clone)]
pub struct VanillaIngredient {
    pub matcher: RecipeIngredientMatcher,
    pub count: u16,
    pub display_label: String,
    pub material: Option<String>,
}

//同一工坊分类共享工匠组件和品质倍率。
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct QualityScale {
    pub component: String,
    pub field: String,
    pub maximum: std::num::NonZeroU32,
    pub bonus_percent: u16,
}

#[derive(Debug, Clone)]
pub struct VanillaRecipeDef {
    pub id: RecipeId,
    pub key: String,
    pub full_id: String,
    pub kingdom_mask: u8,
    pub job_alias: String,
    pub category_key: String,
    pub category_name: String,
    pub category_ordinal: i32,
    pub ordinal: i32,
    pub recipe_name: String,
    pub description: String,
    pub flavor: String,
    pub work_effect: String,
    pub icon_path: Option<String>,
    pub portrait_path: Option<String>,
    pub level_requirement: u8,
    pub manual_unlock: bool,
    pub ignore_recycling: bool,
    pub quality_scale: Option<Box<QualityScale>>,
    pub workshop_uri: Option<String>,
    //每段独立抽取附加时长，编译后保留基础小时数和浮动上限。
    pub unattended_times: Vec<UnattendedStage>,
    //计划按保底数量计算，收尾时再抽取有浮动的产物行。
    pub variable_yields: Vec<(usize, u16)>,
    pub effort: Option<f32>,
    pub work_units: f32,
    pub ingredients: Vec<VanillaIngredient>,
    pub produces: Vec<(ResourceId, u16)>,
}

//按王国和职业索引已加载的配方。
#[derive(Debug, Clone, Default)]
pub struct RecipeCatalog {
    pub recipes: Vec<VanillaRecipeDef>,
    by_kingdom_job: [HashMap<String, Vec<RecipeId>>; 3],
    pub workshop_equivalents: BTreeMap<String, Vec<String>>,
}

impl RecipeCatalog {
    //按王国校验实际开放的配方。共用文件的工匠也可能有各自的经验表。
    pub(super) fn validate_experience(&self, jobs: &JobCatalog) -> Result<()> {
        for (kingdom, book) in self.by_kingdom_job.iter().enumerate() {
            for (alias, ids) in book {
                let job = &jobs.by_kingdom[kingdom][alias];
                if job.no_levels { continue; }
                for &id in ids {
                    let recipe = self.get(id);
                    let key = format!("craft_level_{}", recipe.level_requirement);
                    if recipe.level_requirement > job.max_level || !job.xp_rewards.contains_key(&key) {
                        return Err(AssetError::Definition(format!(
                            "王国 {kingdom} 的 {alias} 配方 {} 要求 {} 级，职业上限 {} 级，需定义 xp_rewards.{key}",
                            recipe.full_id, recipe.level_requirement, job.max_level)));
                    }
                }
            }
        }
        Ok(())
    }

    //合并各王国的配方目录，为共享的制作流程编译物品和材质索引。
    pub fn load(
        vfs: &ModVfs,
        registry: &ModRegistry,
        resources: &ResourceCatalog,
        materials: &MaterialRegistry,
        jobs: &JobCatalog,
    ) -> Result<Self> {
        let mut cat = Self::default();
        let mut by_path_idx = HashMap::<_, usize>::new();

        for kidx in 0..3usize {
            let kbit = 1u8 << kidx;
            let mut job_list: Vec<&crate::vanilla::jobs::VanillaJobDef> =
                jobs.by_kingdom[kidx].values().collect();
            job_list.sort_by(|a, b| a.job_alias.cmp(&b.job_alias));

            for jdef in job_list {
                let Some(list_path) = jdef.recipe_list_path.as_deref() else {
                    continue;
                };
                let job_recipes = cat.by_kingdom_job[kidx].entry(jdef.job_alias.clone()).or_default();
                let merged = registry.load_merged_json(vfs, list_path).map_err(|e|
                    AssetError::Definition(format!("读取职业 {} 的配方清单 {list_path} 失败，{e}", jdef.job_alias)))?;
                let Some(craft_cats) = merged.get("craftable_recipes").and_then(Value::as_object) else {
                    return Err(AssetError::Definition(format!("配方清单 {list_path} 缺少有效的 craftable_recipes")));
                };

                let mut cat_entries: Vec<(i32, &String, &Value)> = craft_cats
                    .iter()
                    .map(|(k, v)| (v.get("ordinal").and_then(|x| x.as_i64()).unwrap_or(50) as i32, k, v))
                    .collect();
                cat_entries.sort_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(b.1)));

                for (cat_ord, cat_key, cat_val) in cat_entries {
                    //王国补丁可以留空整个分类，或只提供合并指令。
                    if cat_key == "mixintypes" || cat_val.as_object().is_some_and(|o| o.is_empty()) { continue; }
                    let quality: Option<Box<QualityScale>> = cat_val.get("sh_core:quality_scale")
                        .map(|v| serde_json::from_value(v.clone())).transpose()
                        .map_err(|e| AssetError::Definition(format!("{list_path} 的分类 {cat_key} 品质倍率无效，{e}")))?;
                    let cat_name = cat_val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(resolve_text)
                        .unwrap_or_else(|| cat_key.clone());
                    let Some(rec_map) = cat_val.get("recipes").and_then(|v| v.as_object()) else {
                        return Err(AssetError::Definition(format!("{list_path} 的分类 {cat_key} 缺少 recipes")));
                    };
                    let mut rec_entries: Vec<(&String, &Value)> = rec_map.iter().collect();
                    rec_entries.sort_by(|a, b| a.0.cmp(b.0));

                    for (rkey, rval) in rec_entries {
                        if rkey == "mixintypes" { continue; }
                        let Some(rpath) = rval.get("recipe").and_then(|v| v.as_str()) else {
                            return Err(AssetError::Definition(format!("{list_path} 的 {cat_key}:{rkey} 缺少 recipe 路径")));
                        };
                        let resolved_rpath = registry.resolve_uri(rpath, list_path).map_err(|e|
                            AssetError::Definition(format!("无法解析 {list_path} 的配方 {cat_key}:{rkey}，{e}")))?;
                        //同一文件可被不同职业或配方键引用，工匠默认动作也可能因王国而异。
                        let identity = (resolved_rpath.clone(), jdef.job_alias.clone(), rkey.clone(),
                            jdef.work_effect.clone(), quality.clone());
                        if let Some(&existing_idx) = by_path_idx.get(&identity) {
                            cat.recipes[existing_idx].kingdom_mask |= kbit;
                            let rid = cat.recipes[existing_idx].id;
                            if !job_recipes.contains(&rid) {
                                job_recipes.push(rid);
                            }
                            continue;
                        }
                        let mut rdef = parse_recipe_file(
                            vfs,
                            registry,
                            resources,
                            materials,
                            jdef,
                            cat_key,
                            &cat_name,
                            cat_ord,
                            quality.clone(),
                            rkey,
                            &resolved_rpath,
                            kbit,
                        )?;
                        let idx = cat.recipes.len();
                        let rid = RecipeId(u16::try_from(idx).map_err(|_| AssetError::Definition(
                            format!("配方编号超出范围，无法登记 {resolved_rpath}")))?);
                        rdef.id = rid;
                        by_path_idx.insert(identity, idx);
                        job_recipes.push(rid);
                        cat.recipes.push(rdef);
                    }
                }
            }
        }

        //配方要求基础工位时只接受实体明示的替代品，包括琥珀石底座和瑞亚升级窑。
        let workshops: std::collections::BTreeSet<_> = cat.recipes.iter()
            .filter_map(|r| r.workshop_uri.as_deref()).collect();
        for uri in workshops {
            let doc = registry.load_merged_json(vfs, uri).map_err(|e|
                AssetError::Definition(format!("无法读取工位 {uri} 的替代关系，原因是 {e}")))?;
            if let Some(names) = doc.pointer("/entity_data/stonehearth:workshop/equivalents").and_then(Value::as_array) {
                cat.workshop_equivalents.insert(uri.to_owned(), names.iter()
                    .filter_map(Value::as_str).map(str::to_owned).collect());
            }
        }
        Ok(cat)
    }

    //只对比参与结算的字段，语言、图标与配方说明不影响联机。
    pub(crate) fn simulation_data(&self) -> impl serde::Serialize + '_ {
        let rows: Vec<_> = self.recipes.iter().map(|r| {
            let ingredients: Vec<_> = r.ingredients.iter().map(|i| {
                let ids = match &i.matcher {
                    RecipeIngredientMatcher::Exact(id) => std::slice::from_ref(id),
                    RecipeIngredientMatcher::Material(group) => group.as_ref(),
                };
                (&i.material, ids, i.count)
            }).collect();
            (&r.full_id, r.kingdom_mask, &r.job_alias, r.level_requirement, r.manual_unlock, &r.workshop_uri,
                &r.work_effect, r.effort, r.work_units, ingredients, &r.produces, &r.quality_scale,
                &r.unattended_times, &r.variable_yields)
        }).collect();
        (rows, &self.workshop_equivalents)
    }

    #[inline]
    pub fn get(&self, id: RecipeId) -> &VanillaRecipeDef {
        &self.recipes[id.0 as usize]
    }

    //未声明清单与主动清空配方是两种不同的状态。
    pub fn recipes_for(&self, kingdom: usize, job_alias: &str) -> Option<&[RecipeId]> {
        self.by_kingdom_job.get(kingdom)?.get(job_alias).map(Vec::as_slice)
    }
}

//将配方所有原料和产物一次性解析为资源编号。
#[allow(clippy::too_many_arguments)]
fn parse_recipe_file(
    vfs: &ModVfs,
    registry: &ModRegistry,
    resources: &ResourceCatalog,
    materials: &MaterialRegistry,
    job: &super::jobs::VanillaJobDef,
    cat_key: &str,
    cat_name: &str,
    cat_ord: i32,
    quality_scale: Option<Box<QualityScale>>,
    recipe_key: &str,
    vfs_path: &str,
    kingdom_mask: u8,
) -> Result<VanillaRecipeDef> {
    let invalid = |detail: &str| AssetError::Definition(format!(
        "职业 {} 的配方 {cat_key}:{recipe_key}（{vfs_path}）{detail}", job.job_alias));
    let doc = registry.load_merged_json(vfs, vfs_path).map_err(|e| invalid(&format!("读取失败，{e}")))?;
    let quantity = |row: &Value, field: &str, index: usize| -> Result<u16> {
        let Some(raw) = row.get("count") else { return Ok(1) };
        raw.as_u64().and_then(|v| u16::try_from(v).ok()).filter(|&v| v != 0)
            .ok_or_else(|| invalid(&format!("{field}[{index}].count 必须是 1 至 65535 的整数")))
    };
    let recipe_name = doc
        .get("recipe_name")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_else(|| recipe_key.to_string());
    let description = doc
        .get("description")
        .and_then(|v| v.as_str())
        .map(resolve_text)
        .unwrap_or_default();
    let portrait_path = doc
        .get("portrait")
        .and_then(|v| v.as_str())
        .and_then(|s| registry.resolve_uri(s, vfs_path).ok())
        .filter(|p| vfs.contains_file(p));

    let level_requirement = doc.get("level_requirement").map(|v|
        v.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(|| invalid("level_requirement 无效"))
    ).transpose()?.unwrap_or(0);
    let manual_unlock = doc.get("manual_unlock").and_then(|v| v.as_bool()).unwrap_or(false);
    let workshop_uri = doc
        .get("workshop")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let mut unattended_times = Vec::new();
    if let Some(raw) = doc.get("unattended_times") {
        if workshop_uri.is_none() { return Err(invalid("unattended_times 需要指定固定工位 workshop")); }
        let waits = raw.as_array().filter(|v| !v.is_empty())
            .ok_or_else(|| invalid("unattended_times 应为非空时长数组"))?;
        for (i, value) in waits.iter().enumerate() {
            let stage = UnattendedStage::read(value, resources)
                .ok_or_else(|| invalid(&format!("unattended_times[{i}] 时长或环境倍率无效，收到 {value}")))?;
            unattended_times.push(stage);
        }
    }
    let effort = doc.get("effort").and_then(Value::as_f64).map(|v| v as f32);
    let flavor = doc.get("flavor").and_then(Value::as_str).map(resolve_text).unwrap_or_default();
    let job_alias = &job.job_alias;
    let work_effect = doc.get("work_effect").and_then(Value::as_str)
        .or(job.work_effect.as_deref()).unwrap_or_default().to_owned();
    let work_units = doc.get("work_units").and_then(|v| v.as_f64()).unwrap_or(1.0) as f32;
    let ordinal = doc.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(100) as i32;

    let products = doc["produces"].as_array().filter(|rows| !rows.is_empty())
        .ok_or_else(|| invalid("缺少有效的产物列表 produces"))?;
    let mut produces = Vec::with_capacity(products.len());
    let mut variable_yields = Vec::new();
    for (index, product) in products.iter().enumerate() {
        let uri = product["item"].as_str().ok_or_else(|| invalid(&format!("produces[{index}] 缺少 item")))?;
        let rid = resources.find(uri).ok_or_else(|| invalid(&format!("produces[{index}] 引用了未登记的产物 {uri}")))?;
        let count = quantity(product, "produces", index)?;
        if let Some(max) = product.get("max_count") {
            let upper = max.as_u64().and_then(|v| u16::try_from(v).ok()).filter(|&n| n >= count)
                .ok_or_else(|| invalid(&format!("produces[{index}].max_count 必须是 {count} 至 65535 的整数")))?;
            if upper > count { variable_yields.push((index, upper)); }
        }
        produces.push((rid, count));
    }

    let mut ingredients = Vec::new();
    if let Some(raw) = doc.get("ingredients") {
        let arr = raw.as_array().ok_or_else(|| invalid("ingredients 必须是数组"))?;
        for (index, ing) in arr.iter().enumerate() {
            let count = quantity(ing, "ingredients", index)?;
            if let Some(uri) = ing.get("uri").and_then(|v| v.as_str()) {
                let Some(rid) = resources.find(uri) else {
                    return Err(invalid(&format!("ingredients[{index}] 引用了未登记的原料 {uri}")));
                };
                let label = resources.get(rid).display_name.clone();
                ingredients.push(VanillaIngredient {
                    matcher: RecipeIngredientMatcher::Exact(rid),
                    material: None,
                    count,
                    display_label: label,
                });
            } else if let Some(mat_expr) = ing.get("material").and_then(|v| v.as_str()) {
                //只在加载时求交集。候选按物品编号升序，运行时直接二分匹配。
                let Some((mask, extra_tags)) = materials.query_mask(mat_expr) else {
                    return Err(invalid(&format!("ingredients[{index}] 引用了未注册的材质 {mat_expr}")));
                };
                let candidates: Arc<[ResourceId]> = resources.ids().filter(|&id| {
                    let meta = &resources.get(id).meta;
                    meta.material_mask.contains_all(mask)
                        && extra_tags.iter().all(|tag| meta.extra_tags.contains(tag))
                }).collect();
                if candidates.is_empty() {
                    return Err(invalid(&format!("ingredients[{index}] 缺少同时满足 {mat_expr} 的物品")));
                }
                let label = localize_material_expr(mat_expr);
                ingredients.push(VanillaIngredient {
                    matcher: RecipeIngredientMatcher::Material(candidates),
                    material: Some(mat_expr.to_owned()),
                    count,
                    display_label: label,
                });
            } else {
                return Err(invalid(&format!("ingredients[{index}] 缺少 uri 或 material")));
            }
        }
    }

    let icon_path = portrait_path
        .clone()
        .or_else(|| resources.get(produces[0].0).icon_path.clone());
    let job_short = job_alias.rsplit(':').next().unwrap_or(job_alias);
    let full_id = if job_alias.starts_with("stonehearth:jobs:") {
        format!("{job_short}:{recipe_key}")
    } else {
        format!("{job_alias}:{recipe_key}")
    };

    Ok(VanillaRecipeDef {
        id: RecipeId(0),
        key: recipe_key.to_string(),
        full_id,
        kingdom_mask,
        job_alias: job_alias.to_string(),
        category_key: cat_key.to_string(),
        category_name: cat_name.to_string(),
        category_ordinal: cat_ord,
        ordinal,
        recipe_name,
        description,
        flavor,
        work_effect,
        icon_path,
        portrait_path,
        level_requirement,
        manual_unlock,
        ignore_recycling: doc["ace_smart_crafter_ignore"] == true,
        quality_scale,
        workshop_uri,
        unattended_times,
        variable_yields,
        effort,
        work_units,
        ingredients,
        produces,
    })
}

fn localize_material_expr(expr: &str) -> String {
    let key = expr
        .split_whitespace()
        .find(|t| *t != "resource")
        .unwrap_or(expr)
        .to_ascii_lowercase();
    let i18n_key = format!("stonehearth.ui.data.constants.{key}_resource_name");
    let tr = crate::i18n::t(&i18n_key);
    if tr != i18n_key {
        return tr;
    }
    match key.as_str() {
        "wood" => "任意木材".to_string(),
        "stone" => "任意石料".to_string(),
        "clay" => "任意黏土".to_string(),
        "clay_brick" => "黏土砖".to_string(),
        "fiber" => "任意植物纤维".to_string(),
        "thread" => "纱线".to_string(),
        "cloth" => "布匹".to_string(),
        "leather" => "皮革".to_string(),
        "pelt" => "毛皮".to_string(),
        "herb" => "任意草药".to_string(),
        "food" | "raw_food" => "食材".to_string(),
        "meat" => "肉类".to_string(),
        "ingot" => "金属锭".to_string(),
        "ore" => "矿石".to_string(),
        _ => expr.to_string(),
    }
}
