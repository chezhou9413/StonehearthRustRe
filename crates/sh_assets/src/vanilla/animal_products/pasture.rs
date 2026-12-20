use crate::i18n as lang;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::{error::{AssetError, Result}, palette::Season, vanilla::treasure::Reward};
use super::{Product, Renewal, TableReader, product, renewal_for};

//成畜实体同时定义屠宰产物和周期性产物。
#[derive(Debug, Clone, Serialize)]
pub struct PastureProducts {
    pub slaughter: Product,
    pub renewal: Renewal,
    pub seasons: [f32; 4],
    pub collect_node: bool,
    pub node_uri: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Options {
    #[serde(default)]
    collect_node: bool,
}

impl PastureProducts {
    //自动采集型产物保存地面节点，库存和提示只展示末端掉落。
    pub(crate) fn read(reader: &TableReader<'_>, uri: &str, options: &Value) -> Result<Self> {
        let error = |why: &str| AssetError::Definition(lang::trf("assets.vanilla.pasture_s_sh_core_animal", &[format_args!("{uri}"), format_args!("{why}")]));
        let Options { collect_node } = serde_json::from_value(options.clone()).map_err(|e| error(&e.to_string()))?;
        let entity = reader.registry.load_merged_json(reader.vfs, uri)?;
        let components = &entity["components"];
        let slaughter = product(reader, uri, &components["stonehearth:resource_node"])?;
        let node = &components["stonehearth:renewable_resource_node"];
        let mut node_uri = None;
        let output = if collect_node {
            let next = node["resource"].as_str().ok_or_else(|| error(lang::tr("assets.vanilla.lack_intermediate_resource_identifier")))?;
            node_uri = Some(next.to_owned());
            let target = reader.registry.load_merged_json(reader.vfs, next)?;
            let harvest = &target["components"]["stonehearth:resource_node"];
            if harvest["auto_harvest"] != true { return Err(error(lang::tr("assets.vanilla.intermediate_resources_must_allowed_collected"))); }
            let table = reader.read(next, &harvest["resource_loot_table"])?;
            let item = table.0.iter().flat_map(|g| &g.items).find_map(|entry| match &entry.reward {
                Reward::Item(id) => Some(*id),
                _ => None,
            }).ok_or_else(|| error(lang::tr("assets.vanilla.auto_collective_table_lacks_visible")))?;
            Product { item, extra: Some(table) }
        } else {
            product(reader, uri, node)?
        };
        let renewal = renewal_for(uri, &entity, output)?;
        if renewal.hours < 1.0 || renewal.hours > u16::MAX as f32 || renewal.rate <= 0.0 {
            return Err(error(lang::tr("assets.vanilla.base_period_must_between_hours")));
        }
        let mut seasons = [1.0; 4];
        if let Some(values) = node["seasons"].as_object() {
            for (key, value) in values {
                let season = Season::ALL.iter().position(|s| s.key() == key).ok_or_else(|| error(lang::tr("assets.vanilla.season_name_invalid")))?;
                seasons[season] = value["renewal_time_multiplier"].as_f64().map(|x| x as f32)
                    .filter(|x| x.is_finite() && *x > 0.0).ok_or_else(|| error(lang::tr("assets.vanilla.seasonality_rate_must_greater_than")))?;
            }
        }
        Ok(Self { slaughter, renewal, seasons, collect_node, node_uri })
    }

    //界面与模组接口读取当季每只成畜抽取间隔的上下限。
    pub fn interval_hours(&self, season: Season) -> [f32; 2] {
        let rule = &self.renewal;
        let factor = rule.rate * self.seasons[season as usize];
        [rule.hours * factor, (rule.hours + rule.jitter_seconds as f32 / 3600.0) * factor]
    }
}
