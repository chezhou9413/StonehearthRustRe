use crate::i18n as lang;
use std::collections::BTreeMap;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};

//存档和联机只传递玩家指定的值。未指定的选项由相同的群系定义决定。
pub type MapSettings = BTreeMap<String, u16>;

//选址控件按包内声明顺序排列，选项使用稳定的完整标识。
#[derive(Clone, Debug, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct MapOption {
    pub id: String,
    pub group: String,
    pub label: String,
    pub default: u16,
    pub max: u16,
    #[serde(default)]
    pub choices: Vec<String>,
    #[serde(default)]
    pub biomes: BTreeMap<String, u16>,
}

impl MapOption {
    //模组可为可选依赖的群系预设数值。
    pub fn initial(&self, biome: &str) -> u16 {
        self.biomes.get(biome).copied().unwrap_or(self.default)
    }
}

//只接收本包声明的控件，其他包可通过常规补丁调整群系预设。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Vec<MapOption>> {
    let mut options = Vec::<MapOption>::new();
    for package in registry.summaries() {
        let Some(path) = &package.map_options else { continue };
        let rows: Vec<MapOption> = registry.definition(vfs, path)?;
        for row in rows {
            if !row.id.split_once(':').is_some_and(|(ns, key)| ns == package.namespace && !key.trim().is_empty())
                || options.iter().any(|d| d.id == row.id) || row.label.trim().is_empty() || row.group.trim().is_empty()
                || row.max == 0 || row.default > row.max || row.biomes.values().any(|&v| v > row.max)
                || !row.choices.is_empty() && row.choices.len() != usize::from(row.max) + 1
                || row.choices.iter().any(|s| s.trim().is_empty()) {
                return Err(AssetError::Definition(lang::trf("assets.map_options.invalid_map_option_identification_name", &[format_args!("{path}"), format_args!("{}", row.id)])));
            }
            options.push(row);
        }
    }
    Ok(options)
}
