use crate::i18n as lang;
mod grants;
mod stage;
pub use stage::UnattendedStage;
pub mod work;

pub(super) use grants::{check_grants, geomancer_grants, recipe_grant, recipe_grants, town_recipes};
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

//本体职业使用短名，扩展职业保留命名空间。工坊和配方奖励共用同一编号。
fn recipe_id(job: &str, key: &str) -> String {
    let job = job.strip_prefix("stonehearth:jobs:").unwrap_or(job);
    format!("{job}:{key}")
}

//配方编号句柄（2 字节 Copy）
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RecipeId(pub u16);

//原料可指定一种物品，或按材质匹配一组可替代的物品。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RecipeIngredientMatcher {
    Exact(ResourceId),
    Material(Arc<[ResourceId]>),
}

impl RecipeIngredientMatcher {
    //指定物品也作为单元素切片，供工坊和联机校验直接读取。
    pub fn items(&self) -> &[ResourceId] {
        match self {
            Self::Exact(id) => std::slice::from_ref(id),
            Self::Material(ids) => ids,
        }
    }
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
    pub required_kingdom: Option<String>,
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
    pub currency: Option<ResourceId>,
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
                        return Err(AssetError::Definition(lang::trf("assets.vanilla.kingdom_s_recipe_request_level", &[format_args!("{kingdom}"),
                                format_args!("{alias}"),
                                format_args!("{}", recipe.full_id),
                                format_args!("{}", recipe.level_requirement),
                                format_args!("{}", job.max_level),
                                format_args!("{key}")])));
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
        currency: &str,
    ) -> Result<Self> {
        let mut cat = Self { currency: resources.find(currency), ..Self::default() };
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
                    AssetError::Definition(lang::trf("assets.vanilla.read_careers_list_formulations_failed", &[format_args!("{}", jdef.job_alias), format_args!("{list_path}"), format_args!("{e}")])))?;
                let Some(craft_cats) = merged.get("craftable_recipes").and_then(Value::as_object) else {
                    return Err(AssetError::Definition(lang::trf("assets.vanilla.list_formulations_lack_valid_craftable", &[format_args!("{list_path}")])));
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
                        .map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.category_quality_multiple_invalid", &[format_args!("{list_path}"), format_args!("{cat_key}"), format_args!("{e}")])))?;
                    let cat_name = cat_val
                        .get("name")
                        .and_then(|v| v.as_str())
                        .map(resolve_text)
                        .unwrap_or_else(|| cat_key.clone());
                    let Some(rec_map) = cat_val.get("recipes").and_then(|v| v.as_object()) else {
                        return Err(AssetError::Definition(lang::trf("assets.vanilla.category_missing_recipes", &[format_args!("{list_path}"), format_args!("{cat_key}")])));
                    };
                    let mut rec_entries: Vec<(&String, &Value)> = rec_map.iter().collect();
                    rec_entries.sort_by(|a, b| a.0.cmp(b.0));

                    for (rkey, rval) in rec_entries {
                        if rkey == "mixintypes" { continue; }
                        let Some(rpath) = rval.get("recipe").and_then(|v| v.as_str()) else {
                            return Err(AssetError::Definition(lang::trf("assets.vanilla.s_missing_path", &[format_args!("{list_path}"), format_args!("{cat_key}"), format_args!("{rkey}")])));
                        };
                        let resolved_rpath = registry.resolve_uri(rpath, list_path).map_err(|e|
                            AssetError::Definition(lang::trf("assets.vanilla.could_initialise_bonobo_recipe", &[format_args!("{list_path}"),
                                format_args!("{cat_key}"),
                                format_args!("{rkey}"),
                                format_args!("{e}")])))?;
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
                            cat.currency,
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
                            lang::trf("assets.vanilla.recipe_number_out_range_cannot", &[format_args!("{resolved_rpath}")])))?);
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
            .filter_map(|r| r.workshop_uri.as_deref())
            .chain(resources.native.hooks(crate::native::Point::Work).iter()
                .filter_map(|h| h.def.work.as_ref()?.station.as_deref()))
            .collect();
        for uri in workshops {
            let doc = registry.load_merged_json(vfs, uri).map_err(|e|
                AssetError::Definition(lang::trf("assets.vanilla.could_close_temporary_folder_s", &[format_args!("{uri}"), format_args!("{e}")])))?;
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
                (&i.material, i.matcher.items(), i.count)
            }).collect();
            (&r.full_id, r.kingdom_mask, &r.required_kingdom, &r.job_alias, r.level_requirement, r.manual_unlock, &r.workshop_uri,
                &r.work_effect, r.effort, r.work_units, ingredients, &r.produces, &r.quality_scale,
                &r.unattended_times, &r.variable_yields, r.ignore_recycling)
        }).collect();
        (rows, &self.workshop_equivalents, self.currency)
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
    currency: Option<ResourceId>,
    job: &super::jobs::VanillaJobDef,
    cat_key: &str,
    cat_name: &str,
    cat_ord: i32,
    quality_scale: Option<Box<QualityScale>>,
    recipe_key: &str,
    vfs_path: &str,
    kingdom_mask: u8,
) -> Result<VanillaRecipeDef> {
    let invalid = |detail: &str| AssetError::Definition(lang::trf("assets.vanilla.job_recipe", &[format_args!("{}", job.job_alias),
            format_args!("{cat_key}"),
            format_args!("{recipe_key}"),
            format_args!("{vfs_path}"),
            format_args!("{detail}")]));
    let doc = registry.load_merged_json(vfs, vfs_path).map_err(|e| invalid(&lang::trf("assets.vanilla.reading_failed", &[format_args!("{e}")])))?;
    //金币按每箱面额结算，普通物品仍按件数结算。
    let quantity = |row: &Value, field: &str, index: usize, stacks: Option<&Value>| -> Result<u16> {
        [row.get("count"), stacks].into_iter().flatten().try_fold(1u16, |n, raw| {
            n.checked_mul(u16::try_from(raw.as_u64()?).ok()?)
        }).filter(|&v| v != 0)
            .ok_or_else(|| invalid(&lang::trf("assets.vanilla.count_must_integer_number", &[format_args!("{field}"), format_args!("{index}")])))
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
        v.as_u64().and_then(|n| u8::try_from(n).ok()).ok_or_else(|| invalid(lang::tr("assets.vanilla.value_requirement_invalid")))
    ).transpose()?.unwrap_or(0);
    let required_kingdom = doc.get("required_kingdom").map(|v| v.as_str()
        .filter(|id| !id.is_empty()).map(str::to_owned)
        .ok_or_else(|| invalid("required_kingdom 应填写王国标识"))).transpose()?;
    let manual_unlock = doc.get("manual_unlock").and_then(|v| v.as_bool()).unwrap_or(false);
    let workshop_uri = doc
        .get("workshop")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string());
    let mut unattended_times = Vec::new();
    if let Some(raw) = doc.get("unattended_times") {
        if workshop_uri.is_none() { return Err(invalid(lang::tr("assets.vanilla.unattended_times_requires_fixed_workshop"))); }
        let waits = raw.as_array().filter(|v| !v.is_empty())
            .ok_or_else(|| invalid(lang::tr("assets.vanilla.unattended_times_should_non_empty")))?;
        for (i, value) in waits.iter().enumerate() {
            let stage = UnattendedStage::read(value, resources)
                .ok_or_else(|| invalid(&lang::trf("assets.vanilla.unattended_times_time_environment_multiple", &[format_args!("{i}"), format_args!("{value}")])))?;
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
        .ok_or_else(|| invalid(lang::tr("assets.vanilla.missing_valid_product_list")))?;
    let mut produces = Vec::with_capacity(products.len());
    let mut variable_yields = Vec::new();
    for (index, product) in products.iter().enumerate() {
        let uri = product["item"].as_str().ok_or_else(|| invalid(&lang::trf("assets.vanilla.produces_missing_item", &[format_args!("{index}")])))?;
        let rid = resources.find(uri).ok_or_else(|| invalid(&lang::trf("assets.vanilla.produces_unregistered_products_cited", &[format_args!("{index}"), format_args!("{uri}")])))?;
        let stacks = if Some(rid) == currency { product.get("stacks") } else { None };
        let count = quantity(product, "produces", index, stacks)?;
        if let Some(max) = product.get("max_count") {
            let upper = max.as_u64().and_then(|v| u16::try_from(v).ok()).filter(|&n| n >= count)
                .ok_or_else(|| invalid(&lang::trf("assets.vanilla.produces_max_count_must_integer", &[format_args!("{index}"), format_args!("{count}")])))?;
            if upper > count { variable_yields.push((index, upper)); }
        }
        produces.push((rid, count));
    }

    let mut ingredients = Vec::new();
    if let Some(raw) = doc.get("ingredients") {
        let arr = raw.as_array().ok_or_else(|| invalid(lang::tr("assets.vanilla.ingredients_must_arrays")))?;
        for (index, ing) in arr.iter().enumerate() {
            if let Some(uri) = ing.get("uri").and_then(|v| v.as_str()) {
                let Some(rid) = resources.find(uri) else {
                    return Err(invalid(&lang::trf("assets.vanilla.ingredients_unregistered_raw_materials_cited", &[format_args!("{index}"), format_args!("{uri}")])));
                };
                let stacks = if Some(rid) == currency { ing.get("min_stacks") } else { None };
                let count = quantity(ing, "ingredients", index, stacks)?;
                let label = if Some(rid) == currency { lang::tr("ui.shop.gold").to_owned() }
                    else { resources.get(rid).display_name.clone() };
                ingredients.push(VanillaIngredient {
                    matcher: RecipeIngredientMatcher::Exact(rid),
                    material: None,
                    count,
                    display_label: label,
                });
            } else if let Some(mat_expr) = ing.get("material").and_then(|v| v.as_str()) {
                let count = quantity(ing, "ingredients", index, None)?;
                //只在加载时求交集。候选按物品编号升序，运行时直接二分匹配。
                let Some((mask, extra_tags)) = materials.query_mask(mat_expr) else {
                    return Err(invalid(&lang::trf("assets.vanilla.ingredients_unregistered_material_cited", &[format_args!("{index}"), format_args!("{mat_expr}")])));
                };
                let candidates: Arc<[ResourceId]> = resources.ids().filter(|&id| {
                    let meta = &resources.get(id).meta;
                    meta.material_mask.contains_all(mask)
                        && extra_tags.iter().all(|tag| meta.extra_tags.contains(tag))
                }).collect();
                if candidates.is_empty() {
                    return Err(invalid(&lang::trf("assets.vanilla.ingredients_lack_simultaneous_satisfaction_items", &[format_args!("{index}"), format_args!("{mat_expr}")])));
                }
                let label = localize_material_expr(mat_expr);
                ingredients.push(VanillaIngredient {
                    matcher: RecipeIngredientMatcher::Material(candidates),
                    material: Some(mat_expr.to_owned()),
                    count,
                    display_label: label,
                });
            } else {
                return Err(invalid(&lang::trf("assets.vanilla.ingredients_missing_uri_material", &[format_args!("{index}")])));
            }
        }
    }

    let icon_path = portrait_path
        .clone()
        .or_else(|| resources.get(produces[0].0).icon_path.clone());
    let full_id = recipe_id(job_alias, recipe_key);

    Ok(VanillaRecipeDef {
        id: RecipeId(0),
        key: recipe_key.to_string(),
        full_id,
        kingdom_mask,
        required_kingdom,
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
        "wood" => lang::tr("assets.vanilla.arbitrary_timber").to_string(),
        "stone" => lang::tr("assets.vanilla.any_stone").to_string(),
        "clay" => lang::tr("assets.vanilla.any_clay").to_string(),
        "clay_brick" => lang::tr("assets.vanilla.sticky_bricks").to_string(),
        "fiber" => lang::tr("assets.vanilla.any_plant_fibre").to_string(),
        "thread" => lang::tr("assets.vanilla.sasquatch").to_string(),
        "cloth" => lang::tr("assets.vanilla.cloth").to_string(),
        "leather" => lang::tr("assets.vanilla.leather").to_string(),
        "pelt" => lang::tr("assets.vanilla.fur").to_string(),
        "herb" => lang::tr("assets.vanilla.any_herbs").to_string(),
        "food" | "raw_food" => lang::tr("assets.vanilla.food").to_string(),
        "meat" => lang::tr("assets.vanilla.meat").to_string(),
        "ingot" => lang::tr("assets.vanilla.metal_inn").to_string(),
        "ore" => lang::tr("assets.vanilla.ores").to_string(),
        _ => expr.to_string(),
    }
}
