use crate::i18n as lang;
use crate::{error::{AssetError, Result}, manifest::ModRegistry, palette::{BiomeKind, Climate}, vfs::ModVfs};

//生态和生成表均使用清单别名或完整虚拟路径，允许独立合并补丁。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Definition {
    id: String,
    climate: Climate,
    ecology: String,
    generation: String,
    card: String,
    dragon_castle: Option<String>,
}

//显示顺序和存档目录使用同一编号，跨包引用使用完整标识。
#[derive(Clone, Debug)]
pub struct Biome {
    pub kind: BiomeKind,
    pub id: String,
    pub ecology: String,
    pub generation: String,
    pub card: String,
    pub dragon_castle: Option<String>,
}

//固定前三个内置编号，扩展按加载顺序追加。
pub(crate) fn load(vfs: &ModVfs, registry: &ModRegistry) -> Result<Vec<Biome>> {
    let mut out = BiomeKind::ALL.map(|kind| Biome {
        kind, id: format!("stonehearth:biome:{}", kind.key()),
        ecology: format!("stonehearth/data/biome/{}.json", kind.key()),
        generation: kind.generation_json_path().into(), card: kind.card_image().into(), dragon_castle: None,
    }).to_vec();
    for package in registry.summaries() {
        let Some(path) = &package.biome_defs else { continue };
        let defs: Vec<Definition> = registry.definition(vfs, path)?;
        for d in defs {
            if !d.id.split_once(':').is_some_and(|(ns, name)| ns == package.namespace && !name.trim().is_empty())
                || out.iter().any(|b| b.id == d.id) {
                return Err(AssetError::Definition(lang::trf("assets.biomes.duplicated", &[format_args!("{path}"), format_args!("{}", d.id)])));
            }
            let slot = u8::try_from(out.len()).map_err(|_| AssetError::Definition(lang::tr("assets.biomes.total_number_groups_exceeded").into()))?;
            let card = registry.resolve_uri(&d.card, path)?;
            if !vfs.contains_file(&card) { return Err(AssetError::Definition(lang::trf("assets.biomes.missing_group_image", &[format_args!("{path}"), format_args!("{card}")]))); }
            let dragon_castle = d.dragon_castle.map(|uri| registry.resolve_uri(&uri, path)).transpose()?;
            if let Some(brush) = &dragon_castle && !vfs.contains_file(brush) {
                return Err(AssetError::Definition(lang::trf("assets.biomes.lack_castle_landmarks", &[format_args!("{path}"), format_args!("{brush}")])));
            }
            out.push(Biome {
                kind: BiomeKind { slot, climate: d.climate }, id: d.id, card, dragon_castle,
                ecology: registry.resolve_uri(&d.ecology, path)?,
                generation: registry.resolve_uri(&d.generation, path)?,
            });
        }
    }
    Ok(out)
}
