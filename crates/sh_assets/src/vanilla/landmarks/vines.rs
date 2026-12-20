use crate::i18n as lang;
use super::{AssetError, BTreeMap, LandmarkFlora, Landmarks, Result};
use crate::vanilla::treasure::TableReader;
use serde::{Deserialize, Serialize};

//生长间隔按剩余扩散次数从高到低排列，方向依次为左右、前后、下上。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vine {
    pub planted: u8,
    pub wild: u8,
    pub periods: Vec<[u16; 3]>,
    pub directions: [u16; 6],
    pub walk: Option<[u8; 3]>,
    pub grass: bool,
    pub hanging: bool,
    pub structures: bool,
    pub faces: BTreeMap<String, BTreeMap<String, String>>,
}

impl Vine {
    //扩散有明确代数上限，每次成功后亲株和子株共用递减后的代数。
    pub(crate) fn valid(&self) -> bool {
        self.periods.first().is_some_and(|p| p[0] >= self.planted.max(self.wild) as u16)
            && self.periods.windows(2).all(|pair| pair[0][0] > pair[1][0])
            && self.periods.iter().all(|p| p[0] > 0 && p[1] > 0)
            && self.directions.iter().any(|&w| w != 0)
            && self.walk.is_none_or(|[lo, hi, _]| lo > 0 && lo <= hi && self.directions[4..] == [0, 0])
            && self.faces.keys().all(|f| matches!(f.as_str(), "top" | "side"))
    }
}

//采集点按附着面选择同一物种的模型，不改变掉落表和交互方式。
#[derive(Clone, Copy, Debug)]
pub struct VineFaces {
    pub ground: u16,
    pub side: Option<u16>,
    pub top: Option<u16>,
}

impl Landmarks {
    //地表地标和种子链加载完毕后再补齐贴墙、悬垂的外观。
    pub(super) fn compile_vines(&mut self, reader: &TableReader<'_>) -> Result<()> {
        for (uri, rule) in &reader.resources.activities.vines {
            let doc = reader.registry.load_merged_json(reader.vfs, uri)?;
            let first = self.flora.iter().position(|p| p.node.uri == *uri);
            let mut add = |face: Option<&str>| -> Result<u16> {
                let invalid = || AssetError::Definition(lang::trf("assets.vanilla.chicken_plants_invalid_attachment_collection", &[format_args!("{uri}")]));
                let mut entity = doc.clone();
                if let Some(face) = face {
                    let models = &rule.faces[face];
                    if !models.contains_key("default") { return Err(invalid()); }
                    for (season, path) in models {
                        if !reader.vfs.contains_file(path.trim_start_matches('/')) { return Err(invalid()); }
                        entity["components"]["model_variants"][season]["models"] = serde_json::json!([path]);
                    }
                }
                let mut plant = LandmarkFlora::read(uri, &entity, reader).filter(|f| f.harvestable).ok_or_else(invalid)?;
                plant.collision = [None; 4];
                let slot = u16::try_from(self.flora.len()).map_err(|_| invalid())?;
                self.flora.push(plant);
                Ok(slot)
            };
            let ground = if let Some(i) = first { i as u16 } else { add(None)? };
            let side = rule.faces.contains_key("side").then(|| add(Some("side"))).transpose()?;
            let top = rule.faces.contains_key("top").then(|| add(Some("top"))).transpose()?;
            let faces = VineFaces { ground, side, top };
            for (i, _) in self.flora.iter().enumerate().filter(|(_, f)| f.node.uri == *uri) {
                self.vines.insert(i as u16, faces);
            }
        }
        Ok(())
    }
}
