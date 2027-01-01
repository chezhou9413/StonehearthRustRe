use sh_assets::i18n as lang;
pub mod draft;
pub(crate) mod import;
mod blocks;
mod extrude;
mod design;
pub mod roof;
mod portal;
mod fixtures;
pub(crate) use fixtures::check_geometry;
pub mod tools;
mod structure;
mod layout;
mod rooms;
mod room_split;
mod remove;
mod relocate;
mod rotate;
mod stairs;
mod walls;
mod wall_selection;
mod materials;
pub mod handles;
mod levels;
mod support;
mod contacts;

use std::fs;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use glam::IVec3;
use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceCatalog;
use sh_assets::building_template::{
    BlueprintFixture, BlueprintVoxel, BuildMaterial, BuildVoxelKind, CompiledBlueprint, TemplateMeta,
    WallView,
};

pub use draft::BuildingDraft;
pub use rooms::apply_room_stroke;
pub use roof::{RoofStyle, apply_roof_stroke};
pub(crate) use tools::color_brush;
pub use tools::{
    apply_blocks_stroke, apply_eyedropper_click, apply_floor_stroke,
    apply_paint_stroke,
    apply_wall_stroke,
};

// 持久化自定义建筑模板文件的磁盘 JSON 结构
#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedTemplateVoxel {
    structure: u32,
    local: [i32; 3],
    color: [f32; 3],
    kind: BuildVoxelKind,
    mat: BuildMaterial,
    wall: WallView,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedTemplateFixture {
    quality: Option<u8>,
    uri: String,
    local_pos: [i32; 3],
    rotation_deg: i32,
    #[serde(default)]
    wall_mounted: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct SavedTemplateFile {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    material_tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    design: Option<sh_assets::building_template::design::Design>,
    id: String,
    display_name: String,
    size: [i32; 3],
    sunk_floor: bool,
    voxels: Vec<SavedTemplateVoxel>,
    fixtures: Vec<SavedTemplateFixture>,
}

impl SavedTemplateFile {
    //模板可以跨城镇复用。只为实际用到的扩展建材要求相同标签，编号按当前目录重排。
    fn bind_materials(&mut self, resources: &ResourceCatalog) -> Result<(), String> {
        let slots: Vec<_> = self.material_tags.iter().map(|tag| {
            resources.building_materials().find(|&mat| resources.building_resource(mat).tag == *tag)
        }).collect();
        let bind = |mat: &mut BuildMaterial| -> Result<(), String> {
            if let BuildMaterial::Extra(index) = *mat {
                let i = usize::from(index);
                *mat = slots.get(i).ok_or_else(|| lang::trf("client.build_editor.lack_extension_materials_tabs", &[format_args!("{i}")]))?
                    .ok_or_else(|| lang::trf("client.build_editor.building_materials_enabled", &[format_args!("{}", self.material_tags[i])]))?;
            }
            Ok(())
        };
        for v in &mut self.voxels { bind(&mut v.mat)?; }
        if let Some(design) = &mut self.design {
            for (_, v) in &mut design.portal_fill { bind(&mut v.mat)?; }
            for roof in &mut design.roofs {
                for (_, v) in &mut roof.edits { if let Some(v) = v { bind(&mut v.mat)?; } }
                for (_, v) in &mut roof.wall_edits { if let Some(v) = v { bind(&mut v.mat)?; } }
            }
        }
        Ok(())
    }
}

//返回自定义建筑模板存储目录。
pub fn custom_templates_dir(project_root: &Path) -> PathBuf {
    project_root.join("saves").join("templates")
}

//同名设计各自保留独立文件标识。
pub fn save_custom_template(
    project_root: &Path,
    bp: &CompiledBlueprint,
    resources: &ResourceCatalog,
) -> Result<PathBuf, String> {
    let safe_stem: String = bp
        .display_name
        .chars()
        .map(|c| if c.is_alphanumeric() || c == '_' || c == '-' { c } else { '_' })
        .collect();
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| lang::trf("client.build_editor.failed_read_template_save_time", &[format_args!("{e}")]))?.as_nanos();
    write_template(project_root, bp, resources, format!("custom_{}_{}", safe_stem.trim_matches('_'), stamp))
}

//手绘图和原版导入都保存为可编辑的独立副本，文件名只由客户端生成。
fn write_template(project_root: &Path, bp: &CompiledBlueprint, resources: &ResourceCatalog, id: String) -> Result<PathBuf, String> {
    let dir = custom_templates_dir(project_root);
    fs::create_dir_all(&dir).map_err(|e| lang::trf("client.build_editor.failed_create_building_template_directory", &[format_args!("{e}")]))?;
    let path = dir.join(format!("{id}.json"));
    let doc = SavedTemplateFile {
        material_tags: resources.building_materials().skip(BuildMaterial::CORE.len())
            .map(|mat| resources.building_resource(mat).tag.clone()).collect(),
        design: bp.design.clone(),
        id,
        display_name: bp.display_name.clone(),
        size: bp.size.to_array(),
        sunk_floor: bp.sunk_floor,
        voxels: bp
            .voxels
            .iter()
            .map(|v| SavedTemplateVoxel {
                local: v.local.to_array(),
                color: v.color,
                kind: v.kind,
                mat: v.mat,
                wall: v.wall,
                structure: v.structure,
            })
            .collect(),
        fixtures: bp
            .fixtures
            .iter()
            .map(|f| SavedTemplateFixture {
                quality: f.quality,
                uri: f.uri.clone(),
                local_pos: f.local_pos.to_array(),
                rotation_deg: f.rotation_deg,
                wall_mounted: f.wall_mounted,
            })
            .collect(),
    };
    let json = serde_json::to_string_pretty(&doc).map_err(|e| lang::trf("client.build_editor.sequencing_template_failed", &[format_args!("{e}")]))?;
    let mut file = fs::File::create_new(&path).map_err(|e| lang::trf("client.build_editor.failed_create_template_file", &[format_args!("{e}")]))?;
    file.write_all(json.as_bytes()).map_err(|e| lang::trf("client.build_editor.failed_write_template_file", &[format_args!("{e}")]))?;
    Ok(path)
}

//只接受单个文件名，允许玩家为副本使用空格、括号和中文。
fn valid_template_stem(id: &str) -> bool {
    !matches!(id, "" | "." | "..") && !id.contains(['/', '\\', ':', '\0'])
}

//删除列表实际载入的文件，副本中保存的旧编号不能用于定位原件。
pub fn delete_custom_template(project_root: &Path, template_id: &str) -> Result<(), String> {
    if !valid_template_stem(template_id) {
        return Err(lang::tr("client.build_editor.invalid_template_number").to_string());
    }
    let path = custom_templates_dir(project_root).join(format!("{template_id}.json"));
    fs::remove_file(&path).map_err(|e| lang::trf("client.build_editor.failed_remove_template_file", &[format_args!("{e}")]))
}

//以文件名区分同名和复制的模板，保证选择、缩略图和删除操作指向同一份文件。
pub fn load_saved_templates(project_root: &Path, resources: &ResourceCatalog) -> Vec<CompiledBlueprint> {
    let dir = custom_templates_dir(project_root);
    let entries = match fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Vec::new(),
        Err(e) => {
            log::warn!("{}", lang::trf("client.build_editor.read_building_template_directory_failed", &[format_args!("{}", dir.display()), format_args!("{e}")]));
            return Vec::new();
        }
    };
    let mut out = Vec::new();
    for entry in entries {
        let p = match entry {
            Ok(entry) => entry.path(),
            Err(e) => { log::warn!("{}", lang::trf("client.build_editor.failed_read_building_template_directory", &[format_args!("{e}")])); continue; }
        };
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()).filter(|id| valid_template_stem(id)) else {
            log::warn!("{}", lang::trf("client.build_editor.could_recognize_building_template_file", &[format_args!("{}", p.display())]));
            continue;
        };
        let raw = match fs::read_to_string(&p) {
            Ok(raw) => raw,
            Err(e) => { log::warn!("{}", lang::trf("client.build_editor.read_building_templates_failed", &[format_args!("{}", p.display()), format_args!("{e}")])); continue; }
        };
        let mut doc = match serde_json::from_str::<SavedTemplateFile>(&raw) {
            Ok(doc) => doc,
            Err(e) => { log::warn!("{}", lang::trf("client.build_editor.parsing_building_templates_failed", &[format_args!("{}", p.display()), format_args!("{e}")])); continue; }
        };
        if let Err(e) = doc.bind_materials(resources) {
            log::warn!("{}", lang::trf("client.build_editor.could_load_building_template", &[format_args!("{}", p.display()), format_args!("{e}")]));
            continue;
        }
        let voxels: Vec<BlueprintVoxel> = doc
            .voxels
            .into_iter()
            .map(|v| BlueprintVoxel {
                local: IVec3::from_array(v.local),
                color: v.color,
                kind: v.kind,
                mat: v.mat,
                wall: v.wall,
                structure: v.structure,
            })
            .collect();
        let material_voxels = BuildMaterial::counts(voxels.iter().map(|v| v.mat));
        let mut bp = CompiledBlueprint {
            design: doc.design,
            id: stem.to_owned(),
            display_name: doc.display_name,
            preview_png: None,
            size: IVec3::from_array(doc.size),
            sunk_floor: doc.sunk_floor,
            voxels,
            fixtures: doc
                .fixtures
                .into_iter()
                .map(|f| BlueprintFixture {
                    quality: f.quality,
                    uri: f.uri,
                    local_pos: IVec3::from_array(f.local_pos),
                    rotation_deg: f.rotation_deg,
                    wall_mounted: f.wall_mounted,
                })
                .collect(),
            material_voxels,
            meta: TemplateMeta {
                required_kingdom: None,
                required_city_tier: 1,
                required_job: None,
                category_key: "custom".to_string(),
                category_ordinal: 99,
                mod_name: lang::tr("client.build_editor.custom_templates").to_string(),
                is_custom: true,
                file_stem: Some(stem.to_owned()),
                fixture_conflicts: Vec::new(),
            },
        };
        if doc.id.starts_with("vanilla_") || stem.starts_with("vanilla_") {
            bp.align_imported_fixtures(resources);
        }
        out.push(bp);
    }
    out.sort_by(|a, b| a.display_name.cmp(&b.display_name).then_with(|| a.id.cmp(&b.id)));
    out
}
