use crate::i18n as lang;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use super::{LandmarkFlora, Landmarks};
use crate::error::{AssetError, Result};
use crate::vanilla::{terrain::TerrainProfile, treasure::TableReader};

//植被和选址蓝图共用的特征格边长。
pub const FEATURE_BLOCK_SIZE: usize = 16;

//单株、成片植株和成排浆果分别使用原表的落点规则。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
#[serde(tag = "placement_type", content = "parameters", rename_all = "snake_case")]
pub enum Placement {
    Single { exclusion_radius: i32, ground_radius: i32 },
    Dense { grid_multiple: f32, item_density: f32, exclusion_radius: i32 },
    Pattern { min_rows: i32, max_rows: i32, min_cols: i32, max_cols: i32, item_spacing: i32, item_density: f32 },
}

//同一物种在平原、丘陵和山地可以有不同的株距。
#[derive(Debug, Clone, Serialize)]
pub struct PlantSite {
    pub species: u16,
    pub placement: [Placement; 3],
}

//树种按林地噪声从小到大分档，只有大树可抽取古树。
#[derive(Debug, Clone, Serialize)]
pub struct TreeSizes {
    pub sizes: Vec<(f32, Option<u16>)>,
    pub ancient: Option<(f32, u16)>,
}

//每一层使用独立的树种、草本权重和噪声参数。
#[derive(Debug, Clone, Serialize)]
pub struct Band {
    pub height: i32,
    pub trees: Vec<(f32, TreeSizes)>,
    pub forest: Forest,
    pub plants: Vec<(f32, Option<u16>)>,
    pub scattered: Scattered,
    pub boulders: Scattered,
}

//林地先生成高斯噪声，再按密度疏林。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Forest {
    pub mean: f32,
    pub std_dev: f32,
    pub density: f32,
}

//散生植物与石堆分别取本层的噪声偏移和密度。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Scattered {
    pub probability: f32,
    pub density: f32,
}

//水域和坡地对周边分布均值的影响。
#[derive(Debug, Clone, Copy, Deserialize, Serialize)]
pub struct Offset {
    pub water: f32,
    pub boundary: f32,
}

//浆果分布与林地共用地形偏移规则。
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct Berries {
    pub mean: f32,
    pub std_dev: f32,
    pub mean_offset: Offset,
}

//物种编号与地标、树苗共用，落点编号只在本群系蓝图中使用。
#[derive(Debug, Clone, Serialize)]
pub struct Vegetation {
    pub bands: Vec<Band>,
    pub sites: Vec<PlantSite>,
    pub wild_growth: Vec<u16>,
    pub forest_offset: Offset,
    pub berries: Berries,
    pub tree_offset: f32,
    pub berry_site: Option<u16>,
    pub rock_sites: [u16; 6],
    pub rock_cutoffs: [f32; 2],
}

//加载时给出出错的群系字段或实体名。
fn parse<T: DeserializeOwned>(value: &Value, key: &str) -> Result<T> {
    serde_json::from_value(value.clone()).map_err(|e| AssetError::Definition(lang::trf("assets.vanilla.definition_vegetation_invalid", &[format_args!("{key}"), format_args!("{e}")])))
}

//各表分别继承最近一档，显式空表表示该层不生长。
fn variant<'a>(table: &'a Value, terrain: &str, step: i32) -> Result<&'a Value> {
    (1..=step).rev().find_map(|n| table[terrain].get(n.to_string()))
        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.lack_vegetation_i_don_t", &[format_args!("{terrain}"), format_args!("{step}")])))
}

//按标识稳定排序并预先累加小数权重，保证两端抽取顺序一致。
fn weights<T>(table: &Value, mut resolve: impl FnMut(&str) -> Result<T>) -> Result<Vec<(f32, T)>> {
    let values: BTreeMap<String, f32> = parse(table, "weights")?;
    let mut total = 0.0;
    let mut items = Vec::new();
    for (uri, weight) in values {
        if weight < 0.0 { return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_weights_negative", &[format_args!("{uri}")]))); }
        if weight == 0.0 { continue; }
        total += weight;
        items.push((total, resolve(&uri)?));
    }
    Ok(items)
}

//检查网格参数，避免无效间距进入地图生成循环。
fn placement(entry: &Value, uri: &str) -> Result<Placement> {
    let rule = parse(entry, uri)?;
    let valid = match rule {
        Placement::Single { exclusion_radius, ground_radius } => exclusion_radius >= 0 && ground_radius >= 0,
        Placement::Dense { grid_multiple, item_density, .. } =>
            (1.0..=FEATURE_BLOCK_SIZE as f32).contains(&grid_multiple) && (0.0..=1.0).contains(&item_density),
        Placement::Pattern { min_rows, max_rows, min_cols, max_cols, item_spacing, item_density } =>
            min_rows > 0 && max_rows >= min_rows && min_cols > 0 && max_cols >= min_cols
                && item_spacing > 0 && (max_rows.max(max_cols) - 1) <= (FEATURE_BLOCK_SIZE as i32 - 1) / item_spacing
                && (0.0..=1.0).contains(&item_density),
    };
    if !valid { return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_placement_parameters_beyond_range", &[format_args!("{uri}")]))); }
    Ok(rule)
}

impl Vegetation {
    //高程图已经按整层量化，直接定位对应的分布。
    pub fn band(&self, elevation: i32) -> &Band {
        &self.bands[self.bands.partition_point(|b| b.height < elevation)]
    }

    //从合并后的群系定义编译蓝图选择表和地表落点表。
    pub(crate) fn load(reader: &TableReader<'_>, landmarks: &mut Landmarks, doc: &Value, profile: TerrainProfile) -> Result<Self> {
        let landscape = &doc["landscape"];
        let trees = &landscape["trees"];
        let plants = &landscape["scattered"]["plants"];
        let rocks = &landscape["scattered"]["boulders"];
        let berries = &landscape["berries"]["placement"];
        let mut sites = Vec::new();
        let mut ids = BTreeMap::new();
        let mut site = |uri: &str| -> Result<Option<u16>> {
            //原表中部分标记仅占用特征格，没有对应的实体放置项。
            let Some(entry) = landscape["placement_table"].get(uri) else { return Ok(None); };
            if let Some(&id) = ids.get(uri) { return Ok(Some(id)); }
            let index = match landmarks.flora.iter().position(|f| f.node.uri == uri) {
                Some(i) => i,
                None => {
                    let entity = reader.registry.load_merged_json(reader.vfs, uri)?;
                    let flora = LandmarkFlora::read(uri, &entity, reader)
                        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.wild_plant_lack_model_collection", &[format_args!("{uri}")])))?;
                    landmarks.flora.push(flora);
                    landmarks.flora.len() - 1
                }
            };
            let species = u16::try_from(index).map_err(|_| AssetError::Definition(lang::tr("assets.vanilla.plant_number_out_range").into()))?;
            let mut rules = [placement(entry, uri)?; 3];
            for (rule, terrain) in rules.iter_mut().zip(["plains", "foothills", "mountains"]) {
                if let Some(custom) = entry.get(terrain) { *rule = placement(custom, uri)?; }
            }
            let id = u16::try_from(sites.len()).map_err(|_| AssetError::Definition(lang::tr("assets.vanilla.vegetation_landing_point_number_out").into()))?;
            sites.push(PlantSite { species, placement: rules });
            ids.insert(uri.to_owned(), id);
            Ok(Some(id))
        };
        let berry_uri = berries["uri"].as_str().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.unspecified_berries_plant_group").into()))?;
        let berry_site = site(berry_uri)?;
        let mut bands = Vec::new();
        let mut height = profile.height_base;
        for (terrain, levels) in [("plains", profile.plains), ("foothills", profile.foothills), ("mountains", profile.mountains)] {
            for step in 1..=levels.step_count {
                height += levels.step_size;
                let tree_types = weights(variant(&trees["weights"], terrain, step)?, |uri| {
                    let sizes = trees["sizes"][uri].as_object()
                        .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.missing_tree_species_size_zoom", &[format_args!("{uri}")])))?;
                    let mut thresholds = Vec::new();
                    let mut ancient = None;
                    for (size, value) in sizes {
                        let name = format!("{uri}:{size}");
                        if size == "ancient" {
                            let percent: f32 = parse(&value["percentage"], &name)?;
                            if percent > 0.0 { ancient = site(&name)?.map(|id| (percent, id)); }
                        } else {
                            thresholds.push((parse::<f32>(value, &name)?, site(&name)?));
                        }
                    }
                    thresholds.sort_by(|a, b| a.0.total_cmp(&b.0));
                    if thresholds.first().map(|row| row.0) != Some(0.0) {
                        return Err(AssetError::Definition(lang::trf("assets.vanilla.trees_missing_start_slots", &[format_args!("{uri}")])));
                    }
                    Ok(TreeSizes { sizes: thresholds, ancient })
                })?;
                bands.push(Band {
                    height, trees: tree_types,
                    forest: parse(variant(&trees["noise_map_parameters"]["terrain_based"], terrain, step)?, "forest")?,
                    plants: weights(variant(&plants["weights"], terrain, step)?, &mut site)?,
                    scattered: parse(variant(&plants["noise_map_parameters"]["terrain_based"], terrain, step)?, "scattered")?,
                    boulders: parse(variant(&rocks["noise_map_parameters"]["terrain_based"], terrain, step)?, "boulders")?,
                });
            }
        }
        let namespace = rocks["namespace"].as_str().ok_or_else(|| AssetError::Definition(lang::tr("assets.vanilla.s_rock_name_space_herd").into()))?;
        let mut rock = |name: &str| {
            let uri = format!("{namespace}:{name}");
            site(&uri)?.ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.s_shortage_rocks_clusters", &[format_args!("{uri}")])))
        };
        let rock_sites = [rock("small")?, rock("medium_1")?, rock("medium_2")?, rock("medium_3")?,
            rock("large_1")?, rock("large_2")?];
        let small = parse(&rocks["cutoffs"]["small"], "boulders.cutoffs.small")?;
        let medium = parse(&rocks["cutoffs"]["medium"], "boulders.cutoffs.medium")?;
        if !(0.0..=medium).contains(&small) || medium > 1.0 {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.slotting_rock_pile_must_between", &[format_args!("{namespace}")])));
        }
        //只补充本群系原本会生成、可以采摘的成熟植株。
        let category = &reader.resources.harvesting.wild_growth.category;
        let wild_growth = sites.iter().filter_map(|site| {
            let node = &landmarks.flora[site.species as usize].node;
            let item = reader.resources.get(node.transplant?);
            (node.harvest.is_some() && item.meta.raw_category == *category).then_some(site.species)
        }).collect();
        Ok(Self {
            bands, sites, wild_growth, berry_site, rock_sites, rock_cutoffs: [small, medium],
            forest_offset: parse(&trees["noise_map_parameters"]["mean_offset"], "forest_offset")?,
            berries: parse(berries, "berries")?,
            tree_offset: parse(&berries["mean_offset"]["tree"], "berries.mean_offset.tree")?,
        })
    }
}
