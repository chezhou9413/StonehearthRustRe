use crate::i18n as lang;
use std::collections::BTreeMap;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use super::ResourceId;
use crate::{error::{AssetError, Result}, vanilla::treasure::TableReader};

//品质概率按肥料本身的品级预先折算，行是肥料品级，列从高到低为作物的累计概率。
#[derive(Clone, Debug, Serialize)]
pub struct Fertilizer {
    pub doses: u16,
    pub rank: u8,
    pub quality: [[f32; 3]; 4],
    pub giant: f32,
    pub models: BTreeMap<String, String>,
}

//物品自带的肥力、成品概率表与可选的巨型作物倍率。
#[derive(Deserialize)]
struct Data {
    ilevel: u8,
    quality_chances: Vec<(u8, f32)>,
    megacrop_multiplier: Option<f32>,
    dirt_model: Option<Models>,
}

//不同田垄可使用不同的施肥覆盖模型。
#[derive(Deserialize)]
struct Models {
    models: BTreeMap<String, String>,
}

impl Fertilizer {
    //目录指定每种物品使用的实体数据字段，剂量取自同一件物品的堆叠组件。
    pub(super) fn load(reader: &TableReader<'_>, doc: &Value) -> Result<BTreeMap<ResourceId, Self>> {
        let mut out = BTreeMap::new();
        let Some(rows) = doc.get("sh_core:fertilizers") else { return Ok(out) };
        for (uri, key) in rows.as_object().ok_or_else(|| AssetError::Definition(lang::tr("assets.defs.fertilizer_catalogue_must_object").into()))? {
            let invalid = || AssetError::Definition(lang::trf("assets.defs.fertilizer_lack_objects_doses_quality", &[format_args!("{uri}")]));
            let id = reader.resources.find(uri).ok_or_else(|| AssetError::Definition(lang::trf("assets.defs.unregistered_fertilizer_items", &[format_args!("{uri}")])))?;
            let entity = reader.registry.load_merged_json(reader.vfs, uri)?;
            let doses = entity["components"]["stonehearth:stacks"]["max_stacks"].as_u64()
                .and_then(|n| u16::try_from(n).ok()).filter(|n| *n > 0).ok_or_else(invalid)?;
            let data: Data = serde_json::from_value(entity["entity_data"][key.as_str().ok_or_else(invalid)?].clone())
                .map_err(|e| AssetError::Definition(lang::trf("assets.defs.fertilizer_invalid_effect", &[format_args!("{uri}"), format_args!("{e}")])))?;
            let giant = data.megacrop_multiplier.unwrap_or(1.0);
            if !giant.is_finite() || giant < 1.0 { return Err(invalid()); }
            let mut base = [0.0; 3];
            for (rank, chance) in data.quality_chances {
                if !(2..=4).contains(&rank) || !(0.0..=1.0).contains(&chance) { return Err(invalid()); }
                base[4 - rank as usize] += chance;
            }
            let quality = std::array::from_fn(|grade| {
                let mut total = 0.0;
                std::array::from_fn(|i| {
                    let rank = 4 - i as i32;
                    total += base[i] * (1.0 + 2f32.powi(2 + grade as i32 - rank) - 2f32.powi(2 - rank));
                    total.min(1.0)
                })
            });
            let mut models = BTreeMap::new();
            if let Some(data) = data.dirt_model {
                for (field, path) in data.models {
                    if path.is_empty() { continue; }
                    let path = reader.registry.resolve_uri(&path, "")?;
                    models.insert(field, path);
                }
            }
            out.insert(id, Self { doses, rank: data.ilevel, quality, giant, models });
        }
        Ok(out)
    }
}
