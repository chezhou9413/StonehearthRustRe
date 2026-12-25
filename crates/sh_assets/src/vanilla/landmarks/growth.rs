use crate::i18n as lang;
use super::{LandmarkFlora, Landmarks};
use crate::defs::{CropCatalog, ResourceDef};
use crate::error::{AssetError, Result};
use crate::vanilla::{constants::parse_duration_hours, treasure::TableReader};

//每次只解析下一阶段与等待时长，运行时直接按编号推进。
#[derive(Clone, Debug, serde::Serialize)]
pub struct GrowthStep {
    next: Box<[u16]>,
    pub hours: f32,
    pub spread: f32,
}

impl GrowthStep {
    //基础时长必须为正，附加时长在每株开始这个阶段时抽取。
    fn read(uri: &str, next: Box<[u16]>, raw: &str) -> Result<Self> {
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

    //同一株的变种由稳定编号选择，预览、受阻重试和读档始终一致。
    pub fn next_for(&self, id: u32) -> u16 {
        self.next[id as usize % self.next.len()]
    }

    //固定时长不需要消耗世界随机序列。
    pub fn duration(&self, fraction: f32) -> f32 {
        self.hours + self.spread * fraction
    }
}

impl Landmarks {
    //农田、育苗盆和整株采收共用地面生长表，解锁作物的消耗品不参与种植。
    pub(crate) fn compile_saplings(&mut self, crops: &CropCatalog, reader: &TableReader<'_>) -> Result<()> {
        let products = crops.items.iter().map(|crop| reader.resources.get(crop.drop_resource));
        let seeds = reader.resources.items.iter()
            .filter(|item| item.meta.raw_category == "seed" && item.meta.unlock_crop.is_none());
        let potted = crops.planters.iter().flat_map(|p| &p.crops)
            .flat_map(|c| [Some(c.item), c.plant]).flatten().map(|id| reader.resources.get(id));
        for product in products.chain(seeds).chain(potted) {
            if product.meta.furniture.is_some() && !self.saplings.contains_key(&product.id) {
                self.compile_plant(product, reader)?;
            }
        }
        self.compile_vines(reader)
    }

    //可直接采摘的整株不需要演化阶段，装饰品不进入地面采集表。
    fn compile_plant(&mut self, product: &ResourceDef, reader: &TableReader<'_>) -> Result<()> {
        let doc = reader.registry.load_merged_json(reader.vfs, &product.uri)?;
        let c = &doc["components"];
        if doc["entity_data"]["stonehearth:evolve_data"].is_null()
            && c["stonehearth:resource_node"].is_null() && c["stonehearth:renewable_resource_node"].is_null() {
            return Ok(());
        }
        let species = self.compile_stage(&product.uri, &doc, reader, &mut Vec::new(), product.meta.raw_category == "seed")?;
        self.saplings.insert(product.id, species);
        Ok(())
    }

    //每条分支允许成熟蔬菜腐烂后回到本株种子，其他循环都视为定义错误。
    fn compile_stage(&mut self, uri: &str, doc: &serde_json::Value, reader: &TableReader<'_>,
        chain: &mut Vec<u16>, seed: bool) -> Result<u16> {
        let index = match self.flora.iter().position(|plant| plant.node.uri == uri) {
            Some(index) => index,
            None => {
                let plant = LandmarkFlora::read(uri, doc, reader).ok_or_else(||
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
        if chain.contains(&species) {
            if seed && chain[0] == species && chain.iter().any(|&i| self.flora[i as usize].harvestable) {
                return Ok(species);
            }
            let root = &self.flora[chain[0] as usize].node.uri;
            return Err(AssetError::Definition(lang::trf("assets.vanilla.plant_growth_chain_create_invalid", &[format_args!("{root}"), format_args!("{uri}")])));
        }
        if let Some(item) = plant.node.transplant { self.saplings.insert(item, species); }
        let evolve = &doc["entity_data"]["stonehearth:evolve_data"];
        if evolve.is_null() || plant.growth.is_some() { return Ok(species); }
        let stage = &evolve["next_stage"];
        let missing = || AssetError::Definition(lang::trf("assets.vanilla.plant_missing_next_stage", &[format_args!("{uri}")]));
        let targets = stage.as_array().map_or(std::slice::from_ref(stage), |items| items.as_slice());
        if targets.is_empty() { return Err(missing()); }
        let duration = evolve["evolve_time"].as_str()
            .ok_or_else(|| AssetError::Definition(lang::trf("assets.vanilla.plant_lack_growth_time", &[format_args!("{uri}")])))?;
        chain.push(species);
        let mut next = Vec::with_capacity(targets.len());
        for target in targets {
            let name = target.as_str().filter(|s| !s.is_empty()).ok_or_else(missing)?;
            let child = reader.registry.load_merged_json(reader.vfs, name)?;
            next.push(self.compile_stage(name, &child, reader, chain, seed)?);
        }
        chain.pop();
        self.flora[index].growth = Some(GrowthStep::read(uri, next.into_boxed_slice(), duration)?);
        Ok(species)
    }
}
