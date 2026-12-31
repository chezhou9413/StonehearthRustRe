use crate::i18n::{self as lang, ExpectText as _};
pub mod stairs;
pub mod design;
mod design_transform;
pub use design_transform::GridTransform;
mod preset_design;
mod preset_fixtures;
mod import;
pub use import::{import_player_template, player_template_name};
mod brushes;
mod roof;
mod blocks;
mod tower;
pub use tower::TowerLayout;
pub use blocks::BlockKind;
pub use brushes::{BrushCatalog, BrushDef};
pub use roof::RoofSurface;

use std::collections::HashMap;

use glam::{IVec2, IVec3};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::color_map::srgb_to_linear;
use crate::manifest::ModRegistry;
use crate::qb::{QbModel, parse_qb};
use crate::vfs::ModVfs;

// 建筑体素部件分类
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BuildVoxelKind {
    Floor,
    Wall,
    Column,
    Roof,
    Stairs,
    Block,
    Road,
}

//四种基础建材保留既有编号，扩展项按合并后的资源标签排序。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum BuildMaterial {
    #[default]
    Wood,
    Stone,
    Clay,
    ClayBrick,
    Extra(u16),
}

impl BuildMaterial {
    pub const CORE: [Self; 4] = [Self::Wood, Self::Stone, Self::Clay, Self::ClayBrick];
    pub(crate) const TAGS: [&'static str; 4] = ["wood resource", "stone resource", "clay resource", "clay_brick resource"];

    //热路径只用目录下标，不解析材质表达式。
    pub fn slot(self) -> usize {
        match self {
            Self::Wood => 0,
            Self::Stone => 1,
            Self::Clay => 2,
            Self::ClayBrick => 3,
            Self::Extra(i) => Self::CORE.len() + usize::from(i),
        }
    }

    //调用方只提供已经在加载期校验过的目录范围。
    pub(crate) fn at(index: usize) -> Self {
        Self::CORE.get(index).copied().unwrap_or_else(|| Self::Extra((index - Self::CORE.len()) as u16))
    }

    //独立蓝图只保存用到的下标范围。造价按生效目录逐项计算。
    pub fn counts(materials: impl Iterator<Item = Self>) -> Vec<u32> {
        let mut voxels = vec![0; Self::CORE.len()];
        for mat in materials {
            let i = mat.slot();
            if i >= voxels.len() { voxels.resize(i + 1, 0); }
            voxels[i] += 1;
        }
        voxels
    }

    //未在色板登记的旧模板按原有画刷名称判断基础建材。
    pub fn from_brush(brush: &str, kind: BuildVoxelKind) -> Self {
        let low = brush.to_ascii_lowercase();
        if low == "clay resource" {
            Self::Clay
        } else if low.contains("clay")
            || low.contains("adobe")
            || low.contains("terracotta")
            || low.contains("red_tile")
            || low.contains("desert")
            || low.contains("rayya")
            || low.contains("oasis")
            || low.contains("prickly_pear")
            || low.contains("sage")
            || matches!(low.as_str(), "#b86b42" | "#c87d52" | "#a85c38" | "#d89c6a" | "#e6c49a")
        {
            Self::ClayBrick
        } else if low.contains("stone")
            || low.contains("cobble")
            || low.contains("slate")
            || low.contains("brick")
            || low.contains("rock")
            || low.contains("marble")
            || low.contains("castle")
            || low.contains("granite")
            || matches!(low.as_str(), "#7a7a7a" | "#8c8c8c" | "#5f6368" | "#9fa4a9" | "#4e5257")
        {
            Self::Stone
        } else if low.contains("wood")
            || low.contains("timber")
            || low.contains("oak")
            || low.contains("plaster")
            || low.contains("log")
            || low.contains("shingle")
        {
            Self::Wood
        } else if matches!(kind, BuildVoxelKind::Road | BuildVoxelKind::Floor | BuildVoxelKind::Block) {
            Self::Stone
        } else {
            Self::Wood
        }
    }
}

//墙体在视图中的水平朝向，以及展平后是否保留该格。
#[derive(Debug, Default, Clone, PartialEq, Copy, Serialize, Deserialize)]
pub struct WallView {
    pub normal: [i8; 2],
    pub base: bool,
}

impl WallView {
    //剖视只需保存水平单位法线。
    pub fn new(normal: IVec3, base: bool) -> Self {
        Self { normal: [normal.x as i8, normal.z as i8], base }
    }
}

type VoxelMap = HashMap<IVec3, ([f32; 3], BuildVoxelKind, BuildMaterial, WallView, u32)>;

//编译后的单个建筑蓝图体素，坐标归一化到局部范围。
#[derive(Debug, Clone, Copy)]
pub struct BlueprintVoxel {
    //保留模板中的结构归属，供拆除时分结构计算用料。
    pub structure: u32,
    pub local: IVec3,
    pub color: [f32; 3],
    pub kind: BuildVoxelKind,
    pub mat: BuildMaterial,
    pub wall: WallView,
}

//建筑蓝图中携带的门窗与家具物件。
#[derive(Debug, Clone)]
pub struct BlueprintFixture {
    //保留图纸原始品质。安装时未指定和普通品质都可以使用未预留的高品质成品。
    pub quality: Option<u8>,
    pub uri: String,
    pub local_pos: IVec3,
    pub rotation_deg: i32,
    //安装在墙上时由朝向确定背后的支撑面，地面家具由下方承托。
    pub wall_mounted: bool,
}

impl BlueprintFixture {
    //识别可作为墙面挂点的蓝图窗框。
    pub fn window_frame(&self, catalog: &crate::defs::ResourceCatalog) -> Option<crate::vanilla::fixtures::WindowFrame> {
        if !self.wall_mounted { return None; }
        catalog.get(catalog.find(&self.uri)?).meta.furniture.as_ref()?.window_frame(self.local_pos, self.rotation_deg)
    }

    //墙上物件的正面由安装方向决定，地面物件即使旋转也始终由下方承托。
    pub fn support_normal(&self) -> IVec3 {
        if self.wall_mounted { crate::vanilla::fixtures::wall_normal(self.rotation_deg) } else { IVec3::Y }
    }
}

//建筑模板的所属派系、解锁条件和来源。
#[derive(Debug, Clone, Default)]
pub struct TemplateMeta {
    pub required_kingdom: Option<String>,
    pub required_city_tier: u8,
    pub required_job: Option<String>,
    pub category_key: String,
    pub category_ordinal: i32,
    pub mod_name: String,
    pub is_custom: bool,
    pub file_stem: Option<String>,
    //导入后仍与结构相交的家具和缺少支撑的挂件，按原始配件序号排列。
    pub fixture_conflicts: Vec<usize>,
}

//编译完成的建筑蓝图（适用于预设模板与玩家自定义房间/墙体/地板）
#[derive(Debug, Clone)]
pub struct CompiledBlueprint {
    pub design: Option<design::Design>,
    pub id: String,
    pub display_name: String,
    pub preview_png: Option<String>,
    pub size: IVec3,
    pub sunk_floor: bool,
    pub voxels: Vec<BlueprintVoxel>,
    pub fixtures: Vec<BlueprintFixture>,
    pub material_voxels: Vec<u32>,
    pub meta: TemplateMeta,
}

impl CompiledBlueprint {
    //旋转后把最小格移回局部原点，负方向取最后一格。
    fn rotation_shift(&self, steps: i32) -> IVec3 {
        match steps {
            0 => IVec3::ZERO,
            1 => IVec3::new(0, 0, self.size.x - 1),
            2 => IVec3::new(self.size.x - 1, 0, self.size.z - 1),
            _ => IVec3::new(self.size.z - 1, 0, 0),
        }
    }

    //鼠标始终抓住同一格。偶数宽的建筑转向时不能重新用新尺寸除二。
    pub fn placement_anchor(&self, rot_steps: i32) -> IVec3 {
        let steps = rot_steps.rem_euclid(4);
        let anchor = IVec3::new(self.size.x / 2, 0, self.size.z / 2);
        design_transform::rotate(anchor, steps) + self.rotation_shift(steps)
    }

    //绕竖轴按九十度的倍数旋转整座建筑蓝图，重新归一化到局部范围。
    pub fn rotated(&self, rot_steps: i32, catalog: &crate::defs::ResourceCatalog) -> Self {
        let steps = rot_steps.rem_euclid(4);
        if steps == 0 {
            return self.clone();
        }
        //在原占地矩形内旋转，地下室和高台的标高在四个朝向保持一致。
        let shift = self.rotation_shift(steps);
        let transform = GridTransform::new(steps, shift);
        let voxels = self.voxels.iter().map(|v| BlueprintVoxel {
            local: transform.point(v.local), wall: transform.view(v.wall), ..*v
        }).collect();
        let mut fixtures = self.fixtures.clone();
        for fixture in &mut fixtures { transform.fixture(fixture, catalog); }

        let mut design = self.design.clone();
        if let Some(d) = &mut design { d.transform(steps, shift); }
        Self {
            design,
            id: self.id.clone(),
            display_name: self.display_name.clone(),
            preview_png: self.preview_png.clone(),
            size: if steps % 2 == 0 { self.size } else { IVec3::new(self.size.z, self.size.y, self.size.x) },
            sunk_floor: self.sunk_floor,
            voxels,
            fixtures,
            material_voxels: self.material_voxels.clone(),
            meta: self.meta.clone(),
        }
    }
}


//优先显示当前语言包的名称，未翻译的常用图案保留中文名称。
fn localize_brush_name(uri: &str, raw_name: &str) -> String {
    if let Some(name) = crate::i18n::active_translation(raw_name) { return name; }
    if crate::i18n::current_language() != "zh-CN" { return resolve_template_i18n(raw_name); }
    let tail = uri.rsplit(':').next().unwrap_or(uri);
    match tail {
        "wooden_wall" => lang::tr("assets.building_template.wood_wall_walls").to_string(),
        "cobblestone_wall" => lang::tr("assets.building_template.pebbles_build_walls").to_string(),
        "plastered_wall" => lang::tr("assets.building_template.whitewood_wall").to_string(),
        "tan_clay_wall" => lang::tr("assets.building_template.brown_clay_wall").to_string(),
        "red_clay_wall" => lang::tr("assets.building_template.red_clay_wall").to_string(),
        "gray_clay_wall" => lang::tr("assets.building_template.ash_clay_wall").to_string(),
        "gold_clay_wall" => lang::tr("assets.building_template.gold_sand_clay_walls").to_string(),
        "clay_wall_oasis" => lang::tr("assets.building_template.oasis_clay_wall").to_string(),
        "clay_wall_sage" => lang::tr("assets.building_template.squid_wall").to_string(),
        "wood_dark_diagonal" => lang::tr("assets.building_template.dark_slash_floor").to_string(),
        "cobblestone" => lang::tr("assets.building_template.goose_pebbles_laid").to_string(),
        "brick_tiled" => lang::tr("assets.building_template.red_bricks").to_string(),
        "clay_tiles" => lang::tr("assets.building_template.tovar_brick").to_string(),
        "slate_blue_checkered" => lang::tr("assets.building_template.bluestone").to_string(),
        "wooden_peaked_roof" => lang::tr("assets.building_template.muwa_quote").to_string(),
        "blue_slate_peaked_roof" => lang::tr("assets.building_template.blue_slate_rock_man_top").to_string(),
        "red_clay_peaked_roof" => lang::tr("assets.building_template.red_tuvalent").to_string(),
        "thatch_peaked_roof" => lang::tr("assets.building_template.grassman_s_top").to_string(),
        "peaked_roof_oak_leaf" => lang::tr("assets.building_template.acorn_man_top").to_string(),
        "castle_roof" => lang::tr("assets.building_template.top_castle").to_string(),
        _ => resolve_template_i18n(raw_name),
    }
}

//翻译键缺失时只显示末段名称，避免把整条资源路径挤进列表。
fn resolve_template_i18n(raw: &str) -> String {
    let resolved = crate::i18n::resolve_text(raw);
    if resolved != raw { return resolved; }
    let Some(inner) = raw.strip_prefix("i18n(").and_then(|s| s.strip_suffix(')')) else {
        return raw.to_string();
    };
    inner.rsplit('.').next().unwrap_or(inner).replace('_', " ")
}

//缓存画刷模型，预设和手绘蓝图只共享只读数据。
#[derive(Debug, Clone, Default)]
pub struct BrushCache {
    models: HashMap<String, Option<std::sync::Arc<QbModel>>>,
    roof_grids: HashMap<String, roof::RoofGrid>,
    materials: HashMap<String, BuildMaterial>,
    tags: HashMap<String, BuildMaterial>,
    flat_roofs: std::collections::HashSet<String>,
}

impl BrushCache {
    //不依赖建筑目录的独立蓝图按用到的画刷加载。
    pub fn new() -> Self { Self::default() }

    //未登记画刷只查找一次，避免同一蓝图每个体素都重复读盘和报错。
    fn model(&mut self, vfs: &ModVfs, registry: &ModRegistry, brush: &str) -> Option<&QbModel> {
        if !self.models.contains_key(brush) {
            let model = match load_brush_qb(vfs, registry, brush) {
                Ok(qb) => Some(std::sync::Arc::new(qb)),
                Err(e) => {
                    log::warn!("{}", lang::trf("assets.building_template.read_blueprint_brushes_failed", &[format_args!("{brush}"), format_args!("{e}")]));
                    None
                }
            };
            self.models.insert(brush.to_string(), model);
        }
        self.models.get(brush)?.as_deref()
    }

    //预设模板的色号和图案沿用设计器读到的材质，避免按外观误判。
    fn material(&self, brush: &str, kind: BuildVoxelKind) -> BuildMaterial {
        if brush.starts_with('#') && let Some((_, tag)) = brush.split_once('@')
            && let Some(mat) = self.tags.get(tag) { return *mat; }
        self.materials.get(brush).or_else(|| self.materials.get(&brush.to_ascii_lowercase())).copied()
            .unwrap_or_else(|| BuildMaterial::from_brush(brush, kind))
    }

    //按当前墙面或楼板的局部坐标平铺图案。
    pub fn sample_color(
        &mut self,
        vfs: &ModVfs,
        registry: &ModRegistry,
        brush: &str,
        u: i32,
        y: i32,
        v: i32,
        fallback: [f32; 3],
    ) -> [f32; 3] {
        if let Some(rgb) = parse_hex_color(brush) {
            return rgb;
        }
        if brush.is_empty() || brush.contains("userdata") {
            return fallback;
        }
        let Some(model) = self.model(vfs, registry, brush) else { return fallback };
        let Some(mat) = model.matrices.first() else {
            return fallback;
        };
        if mat.size[0] == 0 || mat.size[1] == 0 || mat.size[2] == 0 {
            return fallback;
        }
        let lx = u.rem_euclid(mat.size[0] as i32) as u32;
        let ly = y.rem_euclid(mat.size[1] as i32) as u32;
        let lz = v.rem_euclid(mat.size[2] as i32) as u32;
        let c = mat.get(lx, ly, lz);
        if c[3] > 0 {
            return srgb_to_linear([c[0], c[1], c[2]]);
        }
        // 若当前格为空白，找该矩阵首颗非空体素作为稳定主色
        for px in &mat.voxels {
            if px[3] > 0 {
                return srgb_to_linear([px[0], px[1], px[2]]);
            }
        }
        fallback
    }

    //在现有瓦片上刷色时沿用原有几何，只采样命名的中央矩阵。
    pub fn sample_roof_color(&mut self, vfs: &ModVfs, registry: &ModRegistry, brush: &str,
        x: i32, z: i32, current: [f32; 3]) -> Option<[f32; 3]> {
        if let Some(grid) = self.roof_grids.get(brush) { return grid.paint(x, z); }
        Some(self.sample_color(vfs, registry, brush, x, 0, z, current))
    }
}

//只读取画刷实际指向的模型，解析错误保留路径和原因。
fn load_brush_qb(vfs: &ModVfs, registry: &ModRegistry, brush: &str) -> crate::error::Result<QbModel> {
    let path = registry.resolve_uri(brush, "")?;
    let bytes = vfs.read_bytes(&path)?;
    let model = parse_qb(&path, &bytes)?;
    if model.matrices.is_empty() {
        return Err(crate::error::AssetError::Definition(lang::trf("assets.building_template.paint_brush_body_matrix", &[format_args!("{path}")])));
    }
    Ok(model)
}

// 从 stonehearth:building_templates:index（自动合并三大派系与外部 Mod mixintos）动态加载全部建筑模板及解锁条件
pub fn load_all_preset_templates(vfs: &ModVfs, registry: &ModRegistry, catalog: &BrushCatalog, resources: &crate::defs::ResourceCatalog) -> Vec<CompiledBlueprint> {
    let index_vfs = registry
        .resolve_uri("stonehearth:building_templates:index", "")
        .unwrap_or_else(|_| "stonehearth/data/saved_objects/building_templates_index.json".to_string());
    let Ok(index_doc) = registry.load_merged_json(vfs, "stonehearth:building_templates:index") else {
        return Vec::new();
    };
    struct RawTemplateEntry {
        base_id: String,
        json_path: String,
        custom_name: Option<String>,
        meta: TemplateMeta,
    }

    let mut entries: Vec<RawTemplateEntry> = Vec::new();
    let mut seen_key = std::collections::HashSet::new();
    if let Some(tabs) = index_doc.get("template_tabs").and_then(|v| v.as_object()) {
        for (tab_key, tab_val) in tabs {
            if tab_val.get("is_custom").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            let required_kingdom = tab_val
                .get("required_kingdom")
                .and_then(|v| v.as_str())
                .map(|s| s.to_string());
            let mod_name = match tab_key.as_str() {
                "ascendancy" => lang::tr("assets.building_template.kingdom_dominance").to_string(),
                "rayyas_children" => lang::tr("assets.building_template.son_rhea").to_string(),
                "northern_alliance" => lang::tr("assets.building_template.northern_alliance").to_string(),
                other => other.replace('_', " "),
            };
            let Some(cats) = tab_val.get("categories").and_then(|v| v.as_object()) else {
                continue;
            };
            let mut cat_list: Vec<(i32, &String, &Value)> = cats
                .iter()
                .map(|(ck, c)| (c.get("ordinal").and_then(|v| v.as_i64()).unwrap_or(50) as i32, ck, c))
                .collect();
            cat_list.sort_by_key(|&(o, _, _)| o);

            for (cat_ord, cat_key, cat_val) in cat_list {
                let required_city_tier = cat_val
                    .get("required_city_tier")
                    .and_then(|v| v.as_u64())
                    .unwrap_or(1)
                    .clamp(1, 3) as u8;
                let Some(tmpls) = cat_val.get("templates").and_then(|v| v.as_object()) else {
                    continue;
                };
                //优先读取 *_new 模板，按派系和基础名称去重。
                let mut keys: Vec<&String> = tmpls.keys().collect();
                keys.sort_by(|a, b| {
                    b.ends_with("_new")
                        .cmp(&a.ends_with("_new"))
                        .then_with(|| a.cmp(b))
                });
                for key in keys {
                    let base_id = key.strip_suffix("_new").unwrap_or(key).to_string();
                    if !seen_key.insert((tab_key.clone(), base_id.clone())) {
                        continue;
                    }
                    let val = &tmpls[key];
                    let (file_expr, custom_name, required_job) = match val {
                        Value::String(s) => (s.as_str(), None, None),
                        Value::Object(obj) => {
                            let req_job = obj
                                .get("unlock_requirement")
                                .filter(|r| r.get("type").and_then(|t| t.as_str()) == Some("has_job"))
                                .and_then(|r| r.get("value").and_then(|v| v.as_str()))
                                .map(|s| s.to_string());
                            (
                                obj.get("file").and_then(|v| v.as_str()).unwrap_or(""),
                                obj.get("display_name").and_then(|v| v.as_str()).map(resolve_template_i18n),
                                req_job,
                            )
                        }
                        _ => ("", None, None),
                    };
                    if file_expr.is_empty() {
                        continue;
                    }
                    let Ok(json_path) = registry.resolve_uri(file_expr, &index_vfs) else {
                        continue;
                    };
                    entries.push(RawTemplateEntry {
                        base_id,
                        json_path,
                        custom_name,
                        meta: TemplateMeta {
                            required_kingdom: required_kingdom.clone(),
                            required_city_tier,
                            required_job,
                            category_key: cat_key.clone(),
                            category_ordinal: cat_ord,
                            mod_name: mod_name.clone(),
                            is_custom: false,
                            file_stem: Some(key.clone()),
                            fixture_conflicts: Vec::new(),
                        },
                    });
                }
            }
        }
    }

    let mut brushes = catalog.cache();
    let mut list = Vec::new();
    for entry in entries {
        let Ok(text) = vfs.read_string(&entry.json_path) else {
            continue;
        };
        let Ok(doc) = serde_json::from_str::<Value>(&text) else {
            continue;
        };
        let png_path = entry.json_path.replace(".json", ".png");
        let preview = if vfs.contains_file(&png_path) {
            Some(png_path)
        } else {
            None
        };
        let header_name = doc
            .pointer("/header/custom_name")
            .or_else(|| doc.pointer("/header/display_name"))
            .or_else(|| doc.pointer("/header/name"))
            .and_then(|v| v.as_str());
        let name = entry
            .custom_name
            .or_else(|| header_name.and_then(crate::i18n::active_translation))
            .or_else(|| localize_preset_template_name(&entry.base_id))
            .or_else(|| header_name.map(resolve_template_i18n))
            .unwrap_or_else(|| entry.base_id.replace('_', " "));
        if let Some(mut bp) = compile_building2_template(vfs, registry, &mut brushes, &entry.base_id, &name, preview, &doc, resources) {
            bp.meta = TemplateMeta { fixture_conflicts: bp.meta.fixture_conflicts, ..entry.meta };
            list.push(bp);
        }
    }
    list.sort_by(|a, b| {
        a.meta
            .required_kingdom
            .cmp(&b.meta.required_kingdom)
            .then_with(|| a.meta.required_city_tier.cmp(&b.meta.required_city_tier))
            .then_with(|| a.meta.required_job.is_some().cmp(&b.meta.required_job.is_some()))
            .then_with(|| a.meta.category_ordinal.cmp(&b.meta.category_ordinal))
            .then_with(|| a.display_name.cmp(&b.display_name))
    });
    list
}

//语言包缺项时保留三大王国的常用中文名称。
fn localize_preset_template_name(base_id: &str) -> Option<String> {
    if crate::i18n::current_language() != "zh-CN" { return None; }
    let zh = match base_id {
        // 优势王国（Ascendancy）
        "tiny_cottage" => lang::tr("assets.building_template.sweet_house"),
        "cottage_for_two" => lang::tr("assets.building_template.two_person_farmhouse"),
        "shared_sleeping_quarters" => lang::tr("assets.building_template.public_hostels"),
        "dining_hall" => lang::tr("assets.building_template.urban_cafeteria"),
        "carpenter_house" => lang::tr("assets.building_template.carpenter_workshop"),
        "blacksmith_house" => lang::tr("assets.building_template.blacksmith_s_shop"),
        "herbalist_house" => lang::tr("assets.building_template.herbal_pharmacist_s_cabin"),
        "weaver_house" => lang::tr("assets.building_template.weaverry"),
        "cozy_townhouse" => lang::tr("assets.building_template.two_storey_line_up"),
        "corner_house" => lang::tr("assets.building_template.corner_street"),
        "tall_townhouse" => lang::tr("assets.building_template.high_choice_row"),
        "tavern" => lang::tr("assets.building_template.town_tavern"),
        "black_forest_inn" => lang::tr("assets.building_template.black_forest_inn"),
        // 瑞亚之子（Rayya's Children）
        "clay_dormitory" => lang::tr("assets.building_template.clay_public_dormitories"),
        "clay_house_for_two" => lang::tr("assets.building_template.two_person_clay_dwelling"),
        "little_clay_house" => lang::tr("assets.building_template.little_tactile_house"),
        "clay_dining_hall" | "clay_dining_room" => lang::tr("assets.building_template.taste_canteen"),
        "pottery_studio" => lang::tr("assets.building_template.pottery_factory"),
        "weavers_hut" => lang::tr("assets.building_template.desert_weaver_house"),
        "masons_workshop" => lang::tr("assets.building_template.mason_workshop"),
        "herbalists_workshop" => lang::tr("assets.building_template.herbalist_workshop"),
        "communal_kitchen" => lang::tr("assets.building_template.public_kitchen"),
        "blacksmiths_workshop" => lang::tr("assets.building_template.desert_blacksmith_s"),
        "desert_lodge" => lang::tr("assets.building_template.sandhae_brigade"),
        "little_red_hut" => lang::tr("assets.building_template.hong_tao_xiao_seok"),
        "rayyas_shadow" => lang::tr("assets.building_template.ria_s_shaquille"),
        "red_clay_homes" => lang::tr("assets.building_template.red_tao_house"),
        "engineers_workshop" => lang::tr("assets.building_template.engineer_workshop"),
        // 北方联盟（Northern Alliance）
        "thatched_stone_hut" => lang::tr("assets.building_template.puddle_house"),
        "thatched_stone_cottage" => lang::tr("assets.building_template.powder_top_pebbles"),
        "stone_dining_hall" => lang::tr("assets.building_template.stone_cafeteria_north"),
        "stone_sleeping_quarters" => lang::tr("assets.building_template.stoneboard_public_dormitory"),
        "workshop_mason" => lang::tr("assets.building_template.northern_rockmaker_s_factory"),
        "workshop_carpenter" => lang::tr("assets.building_template.north_carpenter_s_factory"),
        "workshop_cook" => lang::tr("assets.building_template.kitchen_north"),
        "workshop_herbalist" => lang::tr("assets.building_template.north_herbs"),
        "workshop_potter" => lang::tr("assets.building_template.north_pottery"),
        "workshop_weaver" => lang::tr("assets.building_template.weaverry_north"),
        "cozy_stone_cottage" => lang::tr("assets.building_template.sweet_rock_built_farmhouse"),
        "cozy_stone_cottage_for_two" => lang::tr("assets.building_template.two_person_stone_farmhouses"),
        "great_hall" => lang::tr("assets.building_template.north_hall"),
        "workshop_engineer" => lang::tr("assets.building_template.north_engineers_workshop"),
        "workshop_blacksmith" => lang::tr("assets.building_template.blacksmith_s_north"),
        _ => return None,
    };
    Some(zh.to_string())
}

//解析 building2 模板的结构和配件。
fn compile_building2_template(
    vfs: &ModVfs,
    registry: &ModRegistry,
    brushes: &mut BrushCache,
    id: &str,
    name: &str,
    preview_png: Option<String>,
    doc: &Value,
    resources: &crate::defs::ResourceCatalog,
) -> Option<CompiledBlueprint> {
    let data = doc.get("data")?.as_object()?;
    let sunk_floor = doc
        .pointer("/header/sunk")
        .and_then(|v| v.as_bool())
        .unwrap_or(true);

    //先记录构件原点，配件按所属构件的编号计算位置。
    let mut bid_origins: HashMap<i64, IVec3> = HashMap::new();
    for (k, val) in data {
        if let Ok(bid) = k.parse::<i64>() {
            bid_origins.insert(bid, parse_ivec3(val.get("origin")));
        }
    }

    let mut voxel_map = VoxelMap::new();
    let mut fixtures: Vec<BlueprintFixture> = Vec::new();

    //房间和屋面沿用自身编号，每段围墙和山墙在顶层构件之后单独编号。
    let mut design = preset_design::PresetDesign::new(data, &bid_origins);
    for (index, val) in preset_design::layers(data, id)? {
        let structure = index as u32 + 1;
        if val.get("removed").and_then(|v| v.as_bool()).unwrap_or(false) {
            continue;
        }
        let class = val
            .get("__classname")
            .and_then(|v| v.as_str())
            .unwrap_or("");
        let origin = parse_ivec3(val.get("origin"));

        match class {
            "stonehearth:RoomData" => {
                let floor_brush = val.get("floor_brush").and_then(|v| v.as_str()).unwrap_or("");
                let mat = brushes.material(floor_brush, BuildVoxelKind::Floor);
                design.room(structure, val, origin, floor_brush);
                let holes = parse_boxes(val.get("hole_region"));
                let masks = parse_boxes(val.get("total_mask"));
                for (mn, mx) in parse_boxes(val.get("floor_shape")) {
                    for y in mn.y..mx.y {
                        for z in mn.z..mx.z {
                            for x in mn.x..mx.x {
                                let lp = IVec3::new(x, y, z);
                                if in_any_box(lp, &holes) || in_any_box(lp, &masks) {
                                    continue;
                                }
                                let col = brushes.sample_color(
                                    vfs,
                                    registry,
                                    floor_brush,
                                    x,
                                    0,
                                    z,
                                    [0.24, 0.16, 0.10],
                                );
                                voxel_map.insert(origin + lp, (col, BuildVoxelKind::Floor, mat, WallView::default(), structure));
                            }
                        }
                    }
                }
                emit_wall_map(vfs, registry, brushes, origin, val.get("wall_map"), None, structure, &mut design, &mut voxel_map);
            }
            "stonehearth:WallData" => {
                design.wall(structure, structure, val, origin, 0, false);
                let normal = parse_ivec3(val.get("normal"));
                let brush = val.get("brush").and_then(|v| v.as_str()).unwrap_or("");
                let col_brush = val.get("column_brush").and_then(|v| v.as_str()).unwrap_or("#332B1F");
                let column_mat = brushes.material(col_brush, BuildVoxelKind::Column);
                let wall_mat = brushes.material(brush, BuildVoxelKind::Wall);
                let height = val.get("height").and_then(|v| v.as_i64()).unwrap_or(5) as i32;
                let p1 = parse_point2_xz(val.get("p1"));
                let p2 = parse_point2_xz(val.get("p2"));
                let holes = parse_boxes(val.get("hole_region"));
                let masks = parse_boxes(val.get("total_mask"));
                let (x0, x1) = (p1.x.min(p2.x), p1.x.max(p2.x));
                let (z0, z1) = (p1.z.min(p2.z), p1.z.max(p2.z));
                for y in 0..height {
                    for z in z0..=z1 {
                        for x in x0..=x1 {
                            let lp = IVec3::new(x, y, z);
                            if (in_any_box(lp, &holes) || in_any_box(lp, &masks)) && !design.cuts.contains(&(origin + lp)) {
                                continue;
                            }
                            let is_corner = (x == p1.x && z == p1.z) || (x == p2.x && z == p2.z);
                            let u = (x - x0) + (z - z0);
                            let (b, kind, mat) = if is_corner {
                                (col_brush, BuildVoxelKind::Column, column_mat)
                            } else {
                                (brush, BuildVoxelKind::Wall, wall_mat)
                            };
                            let col = brushes.sample_color(vfs, registry, b, u, y, 0, [0.38, 0.30, 0.22]);
                            voxel_map.insert(origin + lp, (col, kind, mat, WallView::new(normal,y==0), structure));
                        }
                    }
                }
            }
            "stonehearth:RoofData" => {
                emit_roof_data(vfs, registry, brushes, origin, val, structure, &mut design, &mut voxel_map);
            }
            "stonehearth:BlocksData" | "stonehearth:RoadData" => {
                let road = class == "stonehearth:RoadData";
                let code = if road { 0 } else { val.get("kind").and_then(Value::as_i64).unwrap_or(0) };
                let Some(block) = BlockKind::from_preset(code) else {
                    log::warn!("{}", lang::trf("assets.building_template.building_templates_components_use_unknown", &[format_args!("{id}"), format_args!("{structure}"), format_args!("{code}")]));
                    return None;
                };
                let (mut kind, wall) = block.voxel(false);
                if road { kind = BuildVoxelKind::Road; }
                let brush = val.get("brush").and_then(|v| v.as_str()).unwrap_or("");
                let mat = brushes.material(brush, if road { BuildVoxelKind::Road } else { BuildVoxelKind::Block });
                design.part(structure, structure, val, origin, brush, "");
                let holes = parse_boxes(val.get("hole_region"));
                let masks = parse_boxes(val.get("total_mask"));
                if let Some(arr) = val.get("blocks").and_then(|v| v.as_array()) {
                    let base_y = arr.iter().map(|b| parse_ivec3(b.get("min")).y).min();
                    for b in arr {
                        let mn = parse_ivec3(b.get("min"));
                        let mx = parse_ivec3(b.get("max"));
                        let tag = b.get("tag").and_then(|v| v.as_u64()).unwrap_or(0) as u32;
                        let col = if tag != 0 {
                            unpack_tag_bgr_linear(tag)
                        } else {
                            brushes.sample_color(vfs, registry, brush, mn.x, mn.y, mn.z, [0.34, 0.30, 0.26])
                        };
                        for y in mn.y..mx.y {
                            for z in mn.z..mx.z {
                                for x in mn.x..mx.x {
                                    let p = IVec3::new(x, y, z);
                                    if (in_any_box(p, &holes) || in_any_box(p, &masks)) && !design.cuts.contains(&(origin + p)) { continue; }
                                    let face = WallView { base: kind == BuildVoxelKind::Wall && Some(y) == base_y, ..wall };
                                    voxel_map.insert(origin + p, (col, kind, mat, face, structure));
                                }
                            }
                        }
                    }
                }
            }
            "stonehearth:StairsData" => {
                emit_stairs_data(vfs, registry, brushes, origin, val, structure, &mut design, &mut voxel_map);
            }
            "stonehearth:FixtureData" => {
                if let Some(uri) = val.get("uri").and_then(|v| v.as_str()) {
                    let owner_origin = val
                        .get("owner_bid")
                        .and_then(|v| v.as_i64())
                        .and_then(|bid| bid_origins.get(&bid).copied())
                        .unwrap_or(IVec3::ZERO);
                    let rot = val.get("rotation").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
                    fixtures.push(BlueprintFixture {
                        quality: val.get("quality").and_then(|q| q.as_u64()).filter(|n| (1..=4).contains(n)).map(|n| n as u8),
                        wall_mounted: crate::vanilla::fixtures::wall_rotation(parse_ivec3(val.get("direction"))).is_some(),
                        uri: uri.to_string(),
                        local_pos: owner_origin + origin + preset_fixtures::anchor_offset(resources, uri, val, rot),
                        rotation_deg: rot,
                    });
                }
            }
            _ => {}
        }
    }

    let plan = design.finish(&mut voxel_map, sunk_floor)?;
    let conflicts = preset_fixtures::align(&mut fixtures, resources, |p| voxel_map.get(&p).map(|v| v.1));
    let mut bp = finalize_blueprint(id, name, preview_png, sunk_floor, voxel_map, fixtures)?;
    bp.meta.fixture_conflicts = conflicts;
    bp.design = Some(plan);
    Some(bp)
}

//将每段墙的柱子、墙身和门窗开孔归到同一构件。
fn emit_wall_map(
    vfs: &ModVfs,
    registry: &ModRegistry,
    brushes: &mut BrushCache,
    parent_origin: IVec3,
    wall_map_val: Option<&Value>,
    roof_clip: Option<&HashMap<IVec2, i32>>,
    owner: u32,
    design: &mut preset_design::PresetDesign,
    out: &mut VoxelMap,
) {
    let Some(lookup) = wall_map_val
        .and_then(|w| w.get("lookup"))
        .and_then(|l| l.as_object())
    else {
        return;
    };
    for wall_arr in lookup.values() {
        let Some(arr) = wall_arr.as_array() else { continue; };
        for w in arr {
            if w.get("removed").and_then(|v| v.as_bool()).unwrap_or(false) {
                continue;
            }
            design.next_wall += 1;
            let structure = design.next_wall;
            let w_origin = parent_origin + parse_ivec3(w.get("origin"));
            let brush = w.get("brush").and_then(|v| v.as_str()).unwrap_or("");
            let col_brush = w.get("column_brush").and_then(|v| v.as_str()).unwrap_or("#332B1F");
            let column_mat = brushes.material(col_brush, BuildVoxelKind::Column);
            let wall_mat = brushes.material(brush, BuildVoxelKind::Wall);
            let p1 = parse_point2_xz(w.get("p1"));
            let p2 = parse_point2_xz(w.get("p2"));
            let holes = parse_boxes(w.get("hole_region"));
            let masks = parse_boxes(w.get("total_mask"));

            let normal = parse_ivec3(w.get("normal"));
            let spans = parse_boxes(w.get("shape"));
            let base_y = spans.iter().map(|(min,_)| min.y).min();
            design.wall(structure, owner, w, w_origin, base_y.unwrap_or(1), roof_clip.is_some());
            for (mn, mx) in spans {
                for y in mn.y..mx.y {
                    for z in mn.z..mx.z {
                        for x in mn.x..mx.x {
                            let lp = IVec3::new(x, y, z);
                            if (in_any_box(lp, &holes) || in_any_box(lp, &masks)) && !design.cuts.contains(&(w_origin + lp)) {
                                continue;
                            }
                            if let Some(clip) = roof_clip
                                && let Some(&max_ry) = clip.get(&IVec2::new(x, z))
                                && y >= max_ry
                            {
                                continue;
                            }
                            let is_corner = (x == p1.x && z == p1.z) || (x == p2.x && z == p2.z);
                            let u = (x - mn.x) + (z - mn.z);
                            let (b, kind, mat) = if is_corner {
                                (col_brush, BuildVoxelKind::Column, column_mat)
                            } else {
                                (brush, BuildVoxelKind::Wall, wall_mat)
                            };
                            let col = brushes.sample_color(vfs, registry, b, u, y - mn.y, 0, [0.38, 0.30, 0.22]);
                            let base = roof_clip.is_none() && Some(y) == base_y;
                            out.insert(w_origin + lp, (col, kind, mat, WallView::new(normal, base), structure));
                        }
                    }
                }
            }
        }
    }
}

fn point_in_polygon_xz(px: f32, pz: f32, poly: &[IVec3]) -> bool {
    let n = poly.len();
    if n < 3 {
        return true;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let xi = poly[i].x as f32;
        let zi = poly[i].z as f32;
        let xj = poly[j].x as f32;
        let zj = poly[j].z as f32;
        let crosses = ((zi > pz) != (zj > pz))
            && (px < (xj - xi) * (pz - zi) / (zj - zi + 1e-6) + xi);
        if crosses {
            inside = !inside;
        }
        j = i;
    }
    inside
}

//顶点按墙线标记，沿墙线的整数格也属于原始轮廓。
fn on_roof_edge(x: i32, z: i32, poly: &[IVec3]) -> bool {
    poly.iter().zip(poly.iter().cycle().skip(1)).any(|(a,b)| {
        (a.x == b.x && a.x == x && (a.z.min(b.z)..=a.z.max(b.z)).contains(&z))
            || (a.z == b.z && a.z == z && (a.x.min(b.x)..=a.x.max(b.x)).contains(&x))
    })
}

//根据模板的画刷、挑檐、坡面和遮罩生成屋面与山墙。
fn emit_roof_data(
    vfs: &ModVfs,
    registry: &ModRegistry,
    brushes: &mut BrushCache,
    origin: IVec3,
    val: &Value,
    structure: u32,
    design: &mut preset_design::PresetDesign,
    out: &mut VoxelMap,
) {
    let Some(perim) = val.get("perimeter").and_then(|v| v.as_array()) else {
        return;
    };
    if perim.is_empty() {
        return;
    }
    let poly: Vec<IVec3> = perim.iter().map(|pt| parse_point2_xz(Some(pt))).collect();
    let mut bmin_x = i32::MAX;
    let mut bmax_x = i32::MIN;
    let mut bmin_z = i32::MAX;
    let mut bmax_z = i32::MIN;
    for &p in &poly {
        bmin_x = bmin_x.min(p.x);
        bmax_x = bmax_x.max(p.x);
        bmin_z = bmin_z.min(p.z);
        bmax_z = bmax_z.max(p.z);
    }

    let opts = val.get("options");
    let m_left = opts.and_then(|o| o.pointer("/margin/left")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let m_right = opts.and_then(|o| o.pointer("/margin/right")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let m_back = opts.and_then(|o| o.pointer("/margin/back")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let m_front = opts.and_then(|o| o.pointer("/margin/front")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let slope = opts.and_then(|o| o.get("slope")).and_then(|v| v.as_i64()).unwrap_or(1).max(1) as i32;
    let max_h = opts.and_then(|o| o.get("max_height")).and_then(|v| v.as_i64()).unwrap_or(4).max(0) as i32;
    let y_off = opts.and_then(|o| o.get("y_offset")).and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let drop_walls = opts.and_then(|o| o.get("drop_walls")).and_then(|v| v.as_bool()).unwrap_or(false);

    let g_left = opts.and_then(|o| o.pointer("/gradient/left")).and_then(|v| v.as_bool()).unwrap_or(false);
    let g_right = opts.and_then(|o| o.pointer("/gradient/right")).and_then(|v| v.as_bool()).unwrap_or(false);
    let g_front = opts.and_then(|o| o.pointer("/gradient/front")).and_then(|v| v.as_bool()).unwrap_or(false);
    let g_back = opts.and_then(|o| o.pointer("/gradient/back")).and_then(|v| v.as_bool()).unwrap_or(false);

    let roof_brush = val["roof_brush"].as_str().unwrap_or("");
    let walls = val["wall_brush"].as_str().unwrap_or("");
    let columns = val["column_brush"].as_str().unwrap_or("#332B1F");
    let flat = brushes.flat_roofs.contains(roof_brush);
    let style = if flat || max_h == 0 || !(g_left || g_right || g_back || g_front) { design::RoofStyle::Flat }
        else if (g_left && g_right && !g_front && !g_back) || (g_front && g_back && !g_left && !g_right) {
            design::RoofStyle::Gable
        } else { design::RoofStyle::Peaked };
    let cfg = if opts.is_some() {
        design::RoofConfig {
            style, slope_left: g_left, slope_right: g_right, slope_front: g_front, slope_back: g_back,
            slope, overhang: [m_left, m_right, m_back, m_front], max_height: max_h, y_offset: y_off, drop_walls,
        }
    } else { design::RoofConfig::default() };
    let mut cells = std::collections::HashSet::new();
    for z in bmin_z..=bmax_z {
        for x in bmin_x..=bmax_x {
            if poly.len() > 4 && !point_in_polygon_xz(x as f32, z as f32, &poly) && !on_roof_edge(x, z, &poly) { continue; }
            cells.insert(IVec2::new(x, z));
        }
    }
    let surface = brushes.roof_surface(roof_brush, &cfg, 0, &cells);
    let holes = parse_boxes(val.get("hole_region"));
    let masks = parse_boxes(val.get("total_mask"));
    let mat = brushes.material(roof_brush, BuildVoxelKind::Roof);
    let mut edits = Vec::new();
    let mut wall_edits = Vec::new();
    //山墙遮罩保留了九宫格铺瓦后的颜色。重叠构件的无色遮罩不属于瓦面。
    let mut colors = HashMap::new();
    if !flat && let Some(boxes) = val.pointer("/wall_map/total_mask").and_then(Value::as_array) {
        for region in boxes {
            let Some(tag) = region["tag"].as_u64() else { continue };
            let lo = parse_ivec3(region.get("min"));
            let hi = parse_ivec3(region.get("max"));
            if hi.y <= lo.y + 1 { continue; }
            for z in lo.z..hi.z {
                for x in lo.x..hi.x {
                    colors.insert(IVec3::new(x, lo.y, z), unpack_tag_bgr_linear(tag as u32));
                }
            }
        }
    }
    for (lp, color) in surface.tiles {
        let p = origin + lp;
        if in_any_box(lp, &holes) {
            if flat && lp.y > 0 { wall_edits.push((p, None)); }
            else { edits.push((IVec2::new(p.x, p.z), None)); }
            continue;
        }
        if in_any_box(lp, &masks) { continue; }
        let color = colors.get(&lp).copied().unwrap_or(color);
        out.insert(p, (color, BuildVoxelKind::Roof, mat, WallView::default(), structure));
    }

    let mut cells: Vec<_> = cells.into_iter().map(|p| p + IVec2::new(origin.x, origin.z)).collect();
    cells.sort_unstable_by_key(|p| (p.y, p.x));
    design.part(structure, structure, val, origin, roof_brush, columns);
    let gable = cfg.drop_walls && !flat && cfg.max_height > 0;
    design.plan.roofs.push(design::RoofPlan {
        structure, brush_turns: 0, cells, y: origin.y, tiles: roof_brush.into(),
        walls: walls.into(), columns: columns.into(), cfg, edits, wall_edits,
    });
    if gable {
        emit_wall_map(vfs, registry, brushes, origin, val.get("wall_map"), Some(&surface.rise), structure, design, out);
    }
}

//用台阶形状逐格着色，模板端点与手绘采用同一规则。
fn emit_stairs_data(
    vfs: &ModVfs,
    registry: &ModRegistry,
    brushes: &mut BrushCache,
    origin: IVec3,
    val: &Value,
    structure: u32,
    design: &mut preset_design::PresetDesign,
    out: &mut VoxelMap,
) {
    let p1 = parse_point2_xz(val.get("p1"));
    let p2 = parse_point2_xz(val.get("p2"));
    let shape = stairs::StairShape {
        min: p1.min(p2),
        max: p1.max(p2),
        height: val.get("height").and_then(Value::as_i64).unwrap_or(3).max(0) as i32,
        stride: val.get("stride").and_then(Value::as_i64).unwrap_or(1).max(1) as i32,
        style: match val.get("style").and_then(Value::as_str) {
            Some("free") => stairs::StairStyle::Free,
            Some("skeletal") => stairs::StairStyle::Skeletal,
            _ => stairs::StairStyle::Block,
        },
        facing: parse_point2_xz(val.get("facing")),
    };
    let brush = val.get("stairs_brush").and_then(Value::as_str).unwrap_or("#65573A");
    design.part(structure, structure, val, origin, brush, "");
    design.plan.stairs.insert(structure, design::Flight {
        brush: brush.to_owned(),
        shape: stairs::StairShape { min: origin + shape.min, max: origin + shape.max, ..shape },
    });
    let mat = brushes.material(brush, BuildVoxelKind::Stairs);
    let holes = parse_boxes(val.get("hole_region"));
    let masks = parse_boxes(val.get("total_mask"));
    shape.voxels(|p| {
        if in_any_box(p, &holes) || in_any_box(p, &masks) { return; }
        let col = brushes.sample_color(vfs, registry, brush, p.x, p.y, p.z, [0.35, 0.25, 0.16]);
        out.insert(origin + p, (col, BuildVoxelKind::Stairs, mat, WallView::default(), structure));
    });
}

pub const STARTER_CABIN: &str = "sh_core:starter_cabin";

//生成带敞开门洞的单材质小屋，不需要门窗工单。预览和实际施工共用同一张蓝图。
pub(crate) fn starter_cabin(brushes: &BrushCatalog, vfs: &ModVfs, registry: &ModRegistry,
                            rules: &crate::gameplay::BuildingRules) -> CompiledBlueprint {
    let plan = &rules.starter_cabin;
    let style = &rules.ascendancy;
    let floor = &brushes.palette(BuildVoxelKind::Floor, style.material)[0].uri;
    let mut cabin = compile_custom_room(brushes, vfs, registry, plan.width, plan.depth, plan.wall_height,
        &style.wall, floor, &style.roof, true, true);
    cabin.id = STARTER_CABIN.into();
    cabin.display_name = crate::i18n::t("ui.build.starter_cabin");
    cabin.meta.mod_name = "sh_core".into();
    cabin.fixtures.clear();
    for v in &mut cabin.voxels { v.mat = style.material; }
    cabin.material_voxels = BuildMaterial::counts(cabin.voxels.iter().map(|v| v.mat));
    cabin
}

//按已有建筑画刷生成带墙柱、木门和可选屋顶的矩形房屋。
#[allow(clippy::too_many_arguments)]
pub fn compile_custom_room(
    catalog: &BrushCatalog,
    vfs: &ModVfs,
    registry: &ModRegistry,
    width: i32,
    depth: i32,
    wall_height: i32,
    wall_brush: &str,
    floor_brush: &str,
    roof_brush: &str,
    with_roof: bool,
    with_door: bool,
) -> CompiledBlueprint {
    let mut brushes = catalog.cache();
    let mut voxel_map = VoxelMap::new();
    let mut fixtures = Vec::new();

    let w = width.clamp(4, 24);
    let d = depth.clamp(4, 24);
    let h = wall_height.clamp(3, 9);
    let col_brush = "#332B1F";
    let mat = brushes.material(floor_brush, BuildVoxelKind::Floor);
    let column_mat = brushes.material(col_brush, BuildVoxelKind::Column);
    let wall_mat = brushes.material(wall_brush, BuildVoxelKind::Wall);

    //在基准高度铺设地板。
    for z in 0..d {
        for x in 0..w {
            let col = brushes.sample_color(vfs, registry, floor_brush, x, 0, z, [0.24, 0.16, 0.10]);
            voxel_map.insert(IVec3::new(x, 0, z), (col, BuildVoxelKind::Floor, mat, WallView::default(), 1));
        }
    }

    //在前墙中央预留三格宽、四格高的木门洞。
    let door_x = w / 2;
    let has_door = with_door && w >= 5 && h >= 4;
    if has_door {
        fixtures.push(BlueprintFixture {
            quality: None,
            wall_mounted: true,
            uri: "stonehearth:portals:wooden_door".to_string(),
            local_pos: IVec3::new(door_x, 1, d - 1),
            rotation_deg: 180,
        });
    }

    //围墙四角使用木柱。
    for y in 1..=h {
        for z in 0..d {
            for x in 0..w {
                let on_edge = x == 0 || x == w - 1 || z == 0 || z == d - 1;
                if !on_edge {
                    continue;
                }
                if has_door && z == d - 1 && (x >= door_x - 1 && x <= door_x + 1) && y <= 4 {
                    continue;
                }
                let is_corner = (x == 0 || x == w - 1) && (z == 0 || z == d - 1);
                let (b, kind, mat) = if is_corner {
                    (col_brush, BuildVoxelKind::Column, column_mat)
                } else {
                    (wall_brush, BuildVoxelKind::Wall, wall_mat)
                };
                let col = brushes.sample_color(vfs, registry, b, x + z, y - 1, 0, [0.38, 0.30, 0.22]);
                let normal=IVec3::new(i32::from(x==w-1)-i32::from(x==0),0,i32::from(z==d-1)-i32::from(z==0));
                let segment = if x == 0 { 3 } else if x == w - 1 { 4 } else if z == 0 { 5 } else { 6 };
                voxel_map.insert(IVec3::new(x, y, z), (col, kind, mat, WallView::new(normal,y==1), segment));
            }
        }
    }

    //矩形房间也使用完整屋面，平顶画刷自带梁和垛口。
    if with_roof {
        let base_y = h + 1;
        let cfg = design::RoofConfig {
            slope_left: true, slope_right: true, slope_front: false, slope_back: false,
            max_height: ((w + 2) / 2).clamp(2, 6), ..Default::default()
        };
        let outline = (0..d).flat_map(|z| (0..w).map(move |x| IVec2::new(x, z))).collect();
        let surface = brushes.roof_surface(roof_brush, &cfg, 0, &outline);
        let mat = brushes.material(roof_brush, BuildVoxelKind::Roof);
        for (pos, color) in surface.tiles {
            voxel_map.insert(pos + IVec3::Y * base_y, (color, BuildVoxelKind::Roof, mat, WallView::default(), 2));
        }
        for (p, rise) in surface.rise {
            if !(0..w).contains(&p.x) || (p.y != 0 && p.y != d - 1) { continue; }
            let (normal, segment) = if p.y == 0 { (IVec3::NEG_Z, 7) } else { (IVec3::Z, 8) };
            for y in 0..rise {
                let color = brushes.sample_color(vfs, registry, wall_brush, p.x, y, 0, [0.38, 0.30, 0.22]);
                voxel_map.insert(IVec3::new(p.x, base_y + y, p.y),
                    (color, BuildVoxelKind::Wall, wall_mat, WallView::new(normal, false), segment));
            }
        }
    }

    finalize_blueprint(
        "custom_room",
        &lang::trf("assets.building_template.custom_house", &[format_args!("{w}"), format_args!("{d}")]),
        None,
        true,
        voxel_map,
        fixtures,
    )
    .expect_text("assets.building_template.custom_home_blueprints_empty")
}

fn finalize_blueprint(
    id: &str,
    name: &str,
    preview_png: Option<String>,
    sunk_floor: bool,
    voxel_map: VoxelMap,
    fixtures: Vec<BlueprintFixture>,
) -> Option<CompiledBlueprint> {
    if voxel_map.is_empty() {
        return None;
    }
    let mut min_p = IVec3::splat(i32::MAX);
    let mut max_p = IVec3::splat(i32::MIN);
    for &p in voxel_map.keys() {
        min_p = min_p.min(p);
        max_p = max_p.max(p);
    }
    let shift = IVec3::new(-min_p.x, -min_p.y, -min_p.z);

    let mut voxels: Vec<BlueprintVoxel> = voxel_map
        .into_iter()
        .map(|(p, (color, kind, mat, wall, structure))| BlueprintVoxel {
            structure,
            local: p + shift,
            color,
            kind,
            mat,
            wall,
        })
        .collect();
    voxels.sort_by_key(|v| (v.local.y, v.local.z, v.local.x));

    let norm_fixtures: Vec<BlueprintFixture> = fixtures
        .into_iter()
        .map(|mut f| {
            f.local_pos += shift;
            f
        })
        .collect();

    let material_voxels = BuildMaterial::counts(voxels.iter().map(|v| v.mat));

    Some(CompiledBlueprint {
        design: None,
        id: id.to_string(),
        display_name: name.to_string(),
        preview_png,
        size: (max_p - min_p) + IVec3::ONE,
        sunk_floor,
        voxels,
        fixtures: norm_fixtures,
        material_voxels,
        meta: TemplateMeta::default(),
    })
}

fn parse_ivec3(val: Option<&Value>) -> IVec3 {
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return IVec3::ZERO;
    };
    let x = obj.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let y = obj.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let z = obj.get("z").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    IVec3::new(x, y, z)
}

fn parse_point2_xz(val: Option<&Value>) -> IVec3 {
    let Some(obj) = val.and_then(|v| v.as_object()) else {
        return IVec3::ZERO;
    };
    let x = obj.get("x").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    let z = obj.get("y").and_then(|v| v.as_i64()).unwrap_or(0) as i32;
    IVec3::new(x, 0, z)
}

fn parse_boxes(val: Option<&Value>) -> Vec<(IVec3, IVec3)> {
    let Some(arr) = val.and_then(|v| v.as_array()) else {
        return Vec::new();
    };
    arr.iter()
        .map(|b| (parse_ivec3(b.get("min")), parse_ivec3(b.get("max"))))
        .collect()
}

fn in_any_box(p: IVec3, boxes: &[(IVec3, IVec3)]) -> bool {
    boxes.iter().any(|&(mn, mx)| {
        p.x >= mn.x && p.x < mx.x && p.y >= mn.y && p.y < mx.y && p.z >= mn.z && p.z < mx.z
    })
}

//吸管附带的材质只参与计价，不参与颜色解析。
//画刷采样与吸管色块都按相同规则读取原色和附带的材质标记。
pub fn parse_hex_srgb(s: &str) -> Option<[u8; 3]> {
    let hex = s.trim().strip_prefix('#')?;
    let hex = hex.split_once('@').map_or(hex, |(rgb, _)| rgb);
    if hex.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(hex, 16).ok()?;
    Some([((v >> 16) & 0xFF) as u8, ((v >> 8) & 0xFF) as u8, (v & 0xFF) as u8])
}

fn parse_hex_color(s: &str) -> Option<[f32; 3]> {
    parse_hex_srgb(s).map(srgb_to_linear)
}

// Stonehearth Region3 tag 以 0x00BBGGRR 打包 RGB
fn unpack_tag_bgr_linear(tag: u32) -> [f32; 3] {
    let r = (tag & 0xFF) as u8;
    let g = ((tag >> 8) & 0xFF) as u8;
    let b = ((tag >> 16) & 0xFF) as u8;
    srgb_to_linear([r, g, b])
}
