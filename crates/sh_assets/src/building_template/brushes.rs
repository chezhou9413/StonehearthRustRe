use crate::i18n as lang;
use super::{BrushCache, BuildMaterial, BuildVoxelKind, load_brush_qb, localize_brush_name, parse_hex_srgb, resolve_template_i18n};
use crate::{error::{AssetError, Result}, manifest::ModRegistry, vfs::ModVfs};
use serde::{Deserialize, Deserializer, de::{IgnoredAny, MapAccess, Visitor}};
use serde_json::Value;
use std::collections::{HashMap, HashSet};

//同一色板中有多个相同序号，按源文件的键顺序展示，不按色值或名称重排。
#[derive(Default)]
struct Keys(Vec<String>);

impl<'de> Deserialize<'de> for Keys {
    //只取颜色和图案的名称，属性仍由合并完成的定义提供。
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> std::result::Result<Self, D::Error> {
        struct Names;
        impl<'de> Visitor<'de> for Names {
            type Value = Keys;

            //指出错误的色板字段需要使用对象。
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str(lang::tr("assets.building_template.object_painting_mark"))
            }

            //读取每个源文件实际声明的顺序。
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> std::result::Result<Keys, M::Error> {
                let mut names = Vec::new();
                while let Some((key, _)) = map.next_entry::<String, IgnoredAny>()? { names.push(key); }
                Ok(Keys(names))
            }
        }
        deserializer.deserialize_map(Names)
    }
}

//每种建材在同一构件中分别声明纯色和图案。
#[derive(Default, Deserialize)]
#[serde(default)]
struct Group {
    colors: Keys,
    patterns: Keys,
}

//按合并顺序保存原包和补丁中的各组键。
#[derive(Default, Deserialize)]
#[serde(default)]
struct Source {
    always_available: HashMap<String, Group>,
    column: HashMap<String, Group>,
    voxel: HashMap<String, Group>,
    wall: HashMap<String, Group>,
    roof: HashMap<String, Group>,
    pattern: HashMap<String, Group>,
}

//渲染只需使用已解析的显示名、图标或纯色。
#[derive(Debug, Clone)]
pub struct BrushDef {
    pub uri: String,
    pub display_name: String,
    pub icon_path: Option<String>,
    pub color_srgb: Option<[u8; 3]>,
}

//同一原料下，楼板与楼梯共用方块画刷，地面图案只供楼板选择。
#[derive(Debug, Clone, Default)]
struct Palette {
    wall: Vec<BrushDef>,
    column: Vec<BrushDef>,
    floor: Vec<BrushDef>,
    voxel: Vec<BrushDef>,
    roof: Vec<BrushDef>,
}

//加载期编好分组和反查表，派工和编辑草图时共用同一建材归属。
#[derive(Debug, Clone, Default)]
pub struct BrushCatalog {
    palettes: Vec<Palette>,
    cache: BrushCache,
}

impl BrushCatalog {
    //构件专用画刷排在通用色之前。屋面只使用自己的画刷。
    pub fn load(vfs: &ModVfs, registry: &ModRegistry, rules: &[crate::vanilla::construction::BuildingResource]) -> Result<Self> {
        let mut files = Vec::new();
        let doc = registry.load_json_sources(vfs, "stonehearth:build:brushes", &mut files)?;
        let mut sources = Vec::new();
        for (uri, text) in files {
            let source: Source = serde_json::from_str(&text).map_err(|source| AssetError::Json { uri, source })?;
            sources.push(source);
        }
        let mut catalog = Self::default();
        for section in ["always_available", "column", "voxel", "wall", "roof", "pattern"] {
            let Some(groups) = doc[section].as_object() else { continue };
            for tag in groups.keys() {
                if tag != "-no material-" && !rules.iter().any(|r| &r.tag == tag) {
                    return Err(AssetError::Definition(lang::trf("assets.building_template.building_brushes_unregistered_building_materials", &[format_args!("{section}"), format_args!("{tag}")])));
                }
            }
        }
        for (slot, rule) in rules.iter().enumerate() {
            let material = BuildMaterial::at(slot);
            let tag = rule.tag.as_str();
            catalog.cache.tags.insert(tag.to_owned(), material);
            if slot < BuildMaterial::CORE.len() {
                catalog.cache.tags.insert(tag.trim_end_matches(" resource").to_owned(), material);
            }
            let mut read = |key: &str, select: fn(&Source) -> &HashMap<String, Group>| {
                let order: Vec<_> = sources.iter().filter_map(|s| select(s).get(tag)).collect();
                catalog.read_group(vfs, registry, material, &doc[key][tag], &order, key)
            };
            let shared = read("always_available", |s| &s.always_available)?;
            let mut wall = read("wall", |s| &s.wall)?;
            let mut column = read("column", |s| &s.column)?;
            let mut voxel = read("voxel", |s| &s.voxel)?;
            let roof = read("roof", |s| &s.roof)?;
            for row in [&mut wall, &mut column, &mut voxel] { append(row, &shared); }
            let mut floor = voxel.clone();
            append(&mut floor, &read("pattern", |s| &s.pattern)?);
            catalog.palettes.push(Palette { wall, column, floor, voxel, roof });
        }
        Ok(catalog)
    }

    //补丁覆盖已有画刷时保留原位，新画刷依次追加。脚本生成的键放在文件条目之后。
    fn read_group(&mut self, vfs: &ModVfs, registry: &ModRegistry, material: BuildMaterial,
                  group: &Value, order: &[&Group], section: &str) -> Result<Vec<BrushDef>> {
        let mut result = Vec::new();
        let mut seen = HashSet::new();
        for field in ["colors", "patterns"] {
            if section == "pattern" && field != "patterns" { continue; }
            let Some(items) = group[field].as_object() else { continue };
            let keys = order.iter().flat_map(|g| if field == "colors" { &g.colors.0 } else { &g.patterns.0 });
            for uri in keys.chain(items.keys()) {
                let Some(meta) = items.get(uri) else { continue };
                if !seen.insert(uri) { continue; }
                let color_srgb = parse_hex_srgb(uri);
                if color_srgb.is_none() && !self.cache.models.contains_key(uri) {
                    let model = load_brush_qb(vfs, registry, uri)
                        .map_err(|e| AssetError::Definition(lang::trf("assets.building_template.read_architectural_brushes_failed", &[format_args!("{uri}"), format_args!("{e}")])))?;
                    self.cache.models.insert(uri.clone(), Some(std::sync::Arc::new(model)));
                }
                if section == "roof" && color_srgb.is_none() && !self.cache.roof_grids.contains_key(uri) {
                    let model = self.cache.models[uri].as_ref().unwrap().clone();
                    self.cache.roof_grids.insert(uri.clone(), super::roof::RoofGrid::load(uri, model)?);
                }
                let raw = meta["display_name"].as_str().unwrap_or(uri);
                let display_name = if color_srgb.is_some() { resolve_template_i18n(raw) } else { localize_brush_name(uri, raw) };
                let icon_path = meta["icon"].as_str().map(|p| registry.resolve_uri(p, "stonehearth/data/build/building_brushes.json")).transpose()?;
                let key = uri.to_ascii_lowercase();
                if meta["type"] == "flat" { self.cache.flat_roofs.insert(key.clone()); }
                if self.cache.materials.insert(key, material).is_some_and(|old| old != material) {
                    return Err(AssetError::Definition(lang::trf("assets.building_template.building_brushes_each_building_materials", &[format_args!("{uri}")])));
                }
                result.push(BrushDef { uri: uri.clone(), display_name, icon_path, color_srgb });
            }
        }
        Ok(result)
    }

    //界面加载前可直接按画刷目录检查默认配置。
    pub fn materials(&self) -> impl ExactSizeIterator<Item = BuildMaterial> + use<> {
        (0..self.palettes.len()).map(BuildMaterial::at)
    }

    //道路沿用楼板图案，楼梯沿用方块色板。
    pub fn palette(&self, kind: BuildVoxelKind, material: BuildMaterial) -> &[BrushDef] {
        let Some(p) = self.palettes.get(material.slot()) else { return &[] };
        match kind {
            BuildVoxelKind::Wall => &p.wall,
            BuildVoxelKind::Column => &p.column,
            BuildVoxelKind::Roof => &p.roof,
            BuildVoxelKind::Block | BuildVoxelKind::Stairs => &p.voxel,
            BuildVoxelKind::Floor | BuildVoxelKind::Road => &p.floor,
        }
    }

    //识别平顶画刷供屋面设置、拖动和实际铺瓦使用。
    pub fn is_flat_roof(&self, brush: &str) -> bool { self.cache.flat_roofs.contains(brush) }

    //模板和编辑器共用已解析的模型，独立记录只在自定义蓝图中出现的画刷。
    pub fn cache(&self) -> BrushCache { self.cache.clone() }

    //联机核对画刷顺序、所属材料和会影响造价与碰撞的屋面矩阵。
    pub(crate) fn simulation_data(&self) -> impl serde::Serialize + '_ {
        self.palettes.iter().map(|p| {
            [&p.wall, &p.column, &p.floor, &p.voxel, &p.roof].map(|row| {
                row.iter().map(|b| (&b.uri, self.is_flat_roof(&b.uri),
                    self.cache.roof_grids.get(&b.uri).map(|g| g.data()))).collect::<Vec<_>>()
            })
        }).collect::<Vec<_>>()
    }

    //吸管采样的非标准颜色携带独立的原料标签。
    pub fn material_for_brush(&self, brush: &str, kind: BuildVoxelKind) -> BuildMaterial {
        self.cache.material(brush, kind)
    }
}

//同名画刷只占一个格子，后合并的定义决定展示内容。
fn append(target: &mut Vec<BrushDef>, additions: &[BrushDef]) {
    for b in additions {
        if let Some(existing) = target.iter_mut().find(|v| v.uri == b.uri) { existing.clone_from(b); }
        else { target.push(b.clone()); }
    }
}
