use crate::i18n::{self as lang, ExpectText as _};
use super::{LandmarkFlora, Landmarks};
use crate::defs::{CropCatalog, ResourceDef};
use crate::error::{AssetError, Result};
use crate::vanilla::{constants::parse_duration_hours, treasure::TableReader};
use std::collections::HashSet;

//每次只解析下一阶段与等待时长，运行时直接按编号推进。
#[derive(Clone, Copy, Debug, serde::Serialize)]
pub struct GrowthStep {
    pub next: u16,
    pub hours: f32,
    pub spread: f32,
}

impl GrowthStep {
    //基础时长必须为正，附加时长在每株开始这个阶段时抽取。
    fn read(uri: &str, next: u16, raw: &str) -> Result<Self> {
        let invalid = || AssetError::Definition(lang::trf("assets.vanilla.plant_growing_up_long_invalid", &[format_args!("{uri}"), format_args!("{raw}")]));
        let mut parts = raw.split('+');
        let hours = parts.next().and_then(parse_duration_hours).ok_or_else(invalid)?;
        let spread = match parts.next() {
            Some(extra) => parse_duration_hours(extra).ok_or_else(invalid)?,
            None => 0.0,
        };
        if parts.next().is_some() || hours <= 0.0 || spread < 0.0 || !(hours + spread).is_finite() {
            return Err(invalid());
        }
        Ok(Self { next, hours, spread })
    }

    //固定时长不需要消耗世界随机序列。
    pub fn duration(self, fraction: f32) -> f32 {
        self.hours + self.spread * fraction
    }
}

impl Landmarks {
    //农田树苗和可落地的实体种子共用物种编号，解锁作物的消耗品不参与种植。
    pub(crate) fn compile_saplings(&mut self, crops: &CropCatalog, reader: &TableReader<'_>) -> Result<()> {
        let products = crops.items.iter().map(|crop| reader.resources.get(crop.drop_resource));
        let seeds = reader.resources.items.iter()
            .filter(|item| item.meta.raw_category == "seed" && item.meta.unlock_crop.is_none());
        for product in products.chain(seeds) {
            if product.meta.furniture.is_some() && !self.saplings.contains_key(&product.id) {
                self.compile_plant(product, reader)?;
            }
        }
        self.compile_vines(reader)
    }

    //将每段生长编译为一次编号跳转。蔬菜成熟腐烂后可以重新落种。
    fn compile_plant(&mut self, product: &ResourceDef, reader: &TableReader<'_>) -> Result<()> {
        let seed = product.meta.raw_category == "seed";
        let mut uri = product.uri.clone();
        let mut visited = HashSet::new();
        let mut previous: Option<(usize, String)> = None;
        let mut matured = false;
        loop {
            if !visited.insert(uri.clone()) {
                if seed && matured && uri == product.uri {
                    let (from, duration) = previous.expect_text("assets.vanilla.back_growth_stage_before_seed");
                    let parent = &mut self.flora[from];
                    parent.growth = Some(GrowthStep::read(&parent.node.uri, self.saplings[&product.id], &duration)?);
                    break;
                }
                return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_growth_chain_create_invalid", &[format_args!("{}", product.uri), format_args!("{uri}")])));
            }
            let doc = reader.registry.load_merged_json(reader.vfs, &uri)?;
            let evolve = &doc["entity_data"]["stonehearth:evolve_data"];
            if previous.is_none() && (evolve.is_null() || !seed && doc["components"]["stonehearth:resource_node"].is_null()) {
                break;
            }
            let index = match self.flora.iter().position(|plant| plant.node.uri == uri) {
                Some(index) => index,
                None => {
                    let plant = LandmarkFlora::read(&uri, &doc, reader).ok_or_else(||
                        AssetError::Definition(lang::trf("assets.vanilla.plant_lack_model_collection_growth", &[format_args!("{uri}")])))?;
                    self.flora.push(plant);
                    self.flora.len() - 1
                }
            };
            let species = u16::try_from(index).map_err(|_| AssetError::Definition(lang::tr("assets.vanilla.type_plant_beyond_number").into()))?;
            let plant = &self.flora[index];
            if plant.node.model.is_none() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_lack_growth_phase_model", &[format_args!("{uri}")])));
            }
            if plant.harvestable && plant.node.harvest.is_none() && plant.node.loot.is_none() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_collection_products_registered", &[format_args!("{uri}")])));
            }
            matured |= plant.harvestable;
            if let Some(item) = plant.node.transplant {
                self.saplings.insert(item, species);
            }
            if let Some((from, duration)) = previous {
                let parent = &mut self.flora[from];
                parent.growth = Some(GrowthStep::read(&parent.node.uri, species, &duration)?);
            } else {
                self.saplings.insert(product.id, species);
            }
            if evolve.is_null() { break; }
            let next = evolve["next_stage"].as_str().filter(|s| !s.is_empty())
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.plant_missing_next_stage", &[format_args!("{uri}")])))?;
            let duration = evolve["evolve_time"].as_str()
                .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.plant_lack_growth_time", &[format_args!("{uri}")])))?;
            previous = Some((index, duration.to_owned()));
            uri = next.to_owned();
        }
        Ok(())
    }
}
