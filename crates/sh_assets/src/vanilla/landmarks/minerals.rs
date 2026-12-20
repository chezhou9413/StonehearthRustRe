use crate::i18n as lang;
use std::collections::BTreeMap;

use crate::{color_map::parse_hex_rgb, error::{AssetError, Result}, i18n::resolve_text};
use crate::vanilla::treasure::TableReader;

//扩展地层沿用单字节体素，每个不同的地层色号占用一个槽。
pub const MINERAL_SLOTS: usize = 32;

//地层标签决定外观和画刷映射，开采类别决定产物。同一矿种可有多个色号。
#[derive(Debug, Clone, serde::Serialize)]
pub struct Mineral {
    pub tag: String,
    pub kind: String,
    pub color: [u8; 3],
    #[serde(skip)]
    pub name: Option<String>,
}

impl Mineral {
    //按地层编号排序，保证客户端、服务端和重新载入时的体素编号一致。
    pub(super) fn load(reader: &TableReader<'_>) -> Result<Vec<Self>> {
        let doc = reader.registry.load_merged_json(reader.vfs, "stonehearth:terrain_blocks")?;
        let Some(colors) = doc["default_colors"].as_object() else { return Ok(Vec::new()) };
        let mut ordered = BTreeMap::new();
        for (tag, color) in colors {
            let row = &doc["block_types"][tag];
            let err = |field: &str| AssetError::Definition(lang::trf("assets.vanilla.layer_s_invalid", &[format_args!("{tag}"), format_args!("{field}")]));
            let id = row["tag"].as_u64().ok_or_else(|| err("tag"))?;
            let kind = row["kind"].as_str().filter(|s| !s.is_empty()).ok_or_else(|| err("kind"))?;
            let color = parse_hex_rgb(color.as_str().ok_or_else(|| err("default_colors"))?)?;
            let name = if let Some(uri) = doc["selectable_kinds"][kind].as_str() {
                let block = reader.registry.load_merged_json(reader.vfs, uri)?;
                Some(resolve_text(block["entity_data"]["stonehearth:catalog"]["display_name"].as_str()
                    .ok_or_else(|| err("display_name"))?))
            } else { None };
            if ordered.insert(id, Self { tag: tag.clone(), kind: kind.to_owned(), color, name }).is_some() {
                return Err(AssetError::Definition(lang::trf("assets.vanilla.layer_numbering_repeat", &[format_args!("{tag}"), format_args!("{id}")])));
            }
        }
        if ordered.len() > MINERAL_SLOTS {
            return Err(AssetError::Definition(lang::trf("assets.vanilla.expand_layer_over_colours", &[format_args!("{MINERAL_SLOTS}")])));
        }
        Ok(ordered.into_values().collect())
    }
}
