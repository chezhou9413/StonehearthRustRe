use crate::i18n as lang;
use super::Catalog;
use crate::{defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, vanilla::{RecipeIngredientMatcher, VanillaRecipeDef}, vfs::ModVfs};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

//设备只在所属家具上提供命令，客户端不指定耗材、天气结果或商店库存。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Device {
    Weather { models: Vec<String>, blocked: Vec<String>, use_icon: String },
    Recycler,
    Concert { ceremony: String, radius: u8, height_cm: u16 },
    Market { shops: [String; 3], closed: String, restock_hours: u16 },
    Barrier { inactive: String, radius: u8, height: u8 },
}

impl super::alterations::Actions {
    //设备与普通现场作业共用已编译的家具索引。
    pub fn device(&self, uri: &str) -> Option<(u16, &Device)> {
        self.fixtures.get(uri)?.iter().find_map(|&n| Some((n, self.options[n as usize].device.as_ref()?)))
    }
}

//所有商人和庆典登记完成后再校验跨目录引用。
pub(super) fn prepare(out: &mut Catalog, resources: &ResourceCatalog, vfs: &ModVfs) -> Result<()> {
    for kingdom in &resources.vanilla.as_ref().unwrap().kingdoms {
        if let Some(b) = kingdom.nursery.as_ref().and_then(|n| n.basket.as_ref())
            && !b.merchants.iter().enumerate().all(|(i, id)| out.merchants.get(id).is_some_and(|m| m.min_tier as usize <= i + 1)) {
            return Err(AssetError::Definition(lang::trf("assets.encounters.corresponding_merchant_municipal_rank_invalid", &[format_args!("{}", b.item)])));
        }
    }
    let mut recycle = false;
    for a in &out.alterations.options {
        let Some(device) = &a.device else { continue };
        let valid = match device {
            Device::Weather { models, use_icon, .. } => a.inputs.len() == 1 && !models.is_empty()
                && models.len() <= u8::MAX as usize && models.iter().all(|p| vfs.contains_file(p)) && vfs.contains_file(use_icon),
            Device::Concert { ceremony, radius, .. } => *radius > 0 && a.music.is_some()
                && resources.vanilla.as_ref().unwrap().celebrations.festivals.contains_key(ceremony),
            Device::Market { shops, closed, restock_hours } => *restock_hours > 0 && vfs.contains_file(closed)
                && shops.iter().enumerate().all(|(i, key)| out.merchants.get(key).is_some_and(|m| m.min_tier as usize <= i + 1)),
            Device::Barrier { inactive, radius, height } => *radius > 0 && *height > 0 && vfs.contains_file(inactive),
            Device::Recycler => { recycle = true; a.inputs.is_empty() }
        };
        if !valid || a.landscape || a.auto || !a.keep {
            return Err(AssetError::Definition(lang::trf("assets.encounters.invalid_device_parameter_model_commission", &[format_args!("{}", a.source)])));
        }
    }
    if recycle {
        for (kingdom, table) in out.alterations.recovery.iter_mut().enumerate() {
            let mut book = BTreeMap::new();
            for recipe in &resources.vanilla.as_ref().unwrap().recipes.recipes {
                let &[(product, 1)] = recipe.produces.as_slice() else { continue };
                if recipe.kingdom_mask & (1 << kingdom) != 0 && !recipe.ignore_recycling
                    && recipe.variable_yields.is_empty() && !recipe.ingredients.is_empty()
                    && resources.get(product).meta.raw_category != "resources" {
                    book.insert(product, recipe);
                }
            }
            for &id in book.keys().filter(|&&id| resources.get(id).meta.shop_sellable) {
                let mut materials = BTreeMap::new();
                if decompose(resources, &book, id, 1, &mut BTreeSet::new(), &mut materials).is_some() {
                    table.insert(id, materials.into_iter().collect());
                }
            }
        }
    }
    Ok(())
}

//按原料递归展开。没有默认实物的材料组合、环状配方和溢出的产量不能拆解。
fn decompose(resources: &ResourceCatalog, book: &BTreeMap<ResourceId, &VanillaRecipeDef>, id: ResourceId,
    units: u16, visiting: &mut BTreeSet<ResourceId>, out: &mut BTreeMap<ResourceId, u16>) -> Option<()> {
    if !visiting.insert(id) { return None; }
    if let Some(recipe) = book.get(&id) {
        for input in &recipe.ingredients {
            let n = units.checked_mul(input.count)?;
            match &input.matcher {
                RecipeIngredientMatcher::Exact(item) => decompose(resources, book, *item, n, visiting, out)?,
                RecipeIngredientMatcher::Material(candidates) => {
                    let rules = &resources.vanilla.as_ref()?.constants.stack_rules;
                    let default = rules.get(input.material.as_deref()?).and_then(|r| resources.find(&r.default_resource_uri));
                    let item = default.or_else(|| (candidates.len() == 1).then(|| candidates[0]))?;
                    let count = out.entry(item).or_default();
                    *count = count.checked_add(n)?;
                }
            }
        }
    } else {
        let count = out.entry(id).or_default();
        *count = count.checked_add(units)?;
    }
    visiting.remove(&id);
    Some(())
}
