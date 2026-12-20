use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use crate::{
    defs::{ResourceCatalog, ResourceId}, error::{AssetError, Result}, manifest::ModRegistry,
    vanilla::VanillaData, vfs::ModVfs,
};

//每个群系按自身 URI 单独配置，不会污染共享同种气候的其他地图。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    species: String,
    biomes: Vec<String>,
    spawn_per_mille: Option<u16>,
    breeding_per_mille: Option<u16>,
    yield_per_mille: Option<u16>,
    pasture: Option<bool>,
    product: Option<String>,
    renewable: Option<Renewable>,
}

//仅用于模组牧场成年动物的周期性产物。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Renewable {
    item: String,
    hours: u16,
}

//牧场通过固定序号读取饲养条件，野外巢穴仅首次发现时查表。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub spawn: u16,
    pub breeding: u16,
    pub production: u16,
    pub pasture: bool,
    pub product: Option<ResourceId>,
    pub renewable: Option<(ResourceId, u16)>,
}

#[derive(Default, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Catalog {
    pub species: Vec<String>,
    pub pastures: Vec<Vec<Rule>>,
    pub wild: Vec<BTreeMap<String, u16>>,
}

//野外目录与牧场允许同一物种，巢穴生成与引种准入分别控制。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry, items: &ResourceCatalog, data: &VanillaData) -> Result<Catalog> {
    let ecology = &data.ecology;
    let species: Vec<_> = ecology.pasture_indices.iter().map(|&i| ecology.pasture_animals[i].uri.clone()).collect();
    let defaults: Vec<_> = (0..species.len()).map(|i| Rule {
        spawn: 1000, breeding: 1000, production: 1000, pasture: i < 3, product: None, renewable: None,
    }).collect();
    let mut result = Catalog {
        species,
        pastures: vec![defaults; items.biomes.len()],
        wild: vec![BTreeMap::new(); items.biomes.len()],
    };
    for package in registry.summaries() {
        let Some(path) = &package.animal_defs else { continue };
        let entries: Vec<Definition> = registry.definition(vfs, path)?;
        for d in entries {
            let error = |why: &str| AssetError::Definition(lang::trf("assets.habitats.animals", &[format_args!("{path}"), format_args!("{}", d.species), format_args!("{why}")]));
            let index = result.species.iter().position(|s| s == &d.species);
            if index.is_none() {
                if !matches!(d.species.as_str(), "stonehearth:red_fox_wolf" | "stonehearth:racoon" |
                    "stonehearth:squirrel" | "stonehearth:deer" | "stonehearth:deer_horned" |
                    "stonehearth:bitsy_ant" | "stonehearth:beetle" | "stonehearth:doodles" |
                    "stonehearth:monsters:avian:duckduck" | "stonehearth:monsters:avian:ostrich") {
                    return Err(error(lang::tr("assets.habitats.unregistered_nest_rangeland_species")));
                }
                if d.pasture.is_some() || d.product.is_some() || d.breeding_per_mille.is_some() || d.yield_per_mille.is_some() {
                    return Err(error(lang::tr("assets.habitats.wild_species_only_support_nest")));
                }
            }
            let products = index.filter(|&i| i >= 3 && d.pasture == Some(true))
                .and_then(|i| ecology.pasture_animals[ecology.pasture_indices[i]].products.as_ref());
            if products.is_some() && (d.product.is_some() || d.renewable.is_some()) {
                return Err(error(lang::tr("assets.habitats.used_animal_entity_more_project")));
            }
            let rule = Rule {
                renewable: match d.renewable {
                    Some(r) if r.hours > 0 && index.is_some_and(|i| i >= 3) && d.pasture == Some(true) =>
                        Some((items.find(&r.item).ok_or_else(|| error(lang::tr("assets.habitats.unregistered_periodic_product")))?, r.hours)),
                    Some(_) => return Err(error(lang::tr("assets.habitats.periodically_produced_products_require_farmable"))),
                    None => products.map(|p| (p.renewal.product.item, p.renewal.hours.round() as u16)),
                },
                spawn: d.spawn_per_mille.unwrap_or(1000),
                breeding: d.breeding_per_mille.unwrap_or(1000),
                production: d.yield_per_mille.unwrap_or(1000),
                pasture: d.pasture.unwrap_or_else(|| index.is_some_and(|i| i < 3)),
                product: d.product.as_deref().map(|uri| items.find(uri)
                    .ok_or_else(|| error(&lang::trf("assets.habitats.butcher_s_product_invalid", &[format_args!("{uri}")])))).transpose()?
                    .or_else(|| products.map(|p| p.slaughter.item)),
            };
            if d.biomes.is_empty() || [rule.spawn, rule.breeding, rule.production].into_iter().any(|n| n > 10000) {
                return Err(error(lang::tr("assets.habitats.group_t_empty_multiplier_must")));
            }
            if let Some(i) = index && rule.pasture {
                let def = &ecology.pasture_animals[ecology.pasture_indices[i]];
                if def.feed_resource.is_none() || i >= 3 && rule.product.is_none() {
                    return Err(error(lang::tr("assets.habitats.lack_feed_custom_defined_animal")));
                }
            }
            for biome in d.biomes {
                let slot = items.biomes.iter().position(|b| b.id == biome)
                    .ok_or_else(|| error(&lang::trf("assets.habitats.cluster_does_exist", &[format_args!("{biome}")])))?;
                if result.wild[slot].insert(d.species.clone(), rule.spawn).is_some() {
                    return Err(error(&lang::trf("assets.habitats.duplicate_grouping", &[format_args!("{biome}")])));
                }
                if let Some(i) = index { result.pastures[slot][i] = rule; }
            }
        }
    }
    Ok(result)
}
