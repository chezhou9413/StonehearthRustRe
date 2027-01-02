use crate::i18n as lang;
use std::collections::HashMap;

use glam::{IVec3, Vec3};

use crate::defs::{ResourceCatalog, ResourceId};

//家具、门窗、围栏与装饰物件分类（用于放置目录筛选）
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CatalogCategory {
    Bed,
    ChairTable,
    DoorWindow,
    Light,
    Storage,
    Fence,
    Workshop,
    Decor,
}

impl CatalogCategory {
    pub const ALL: [CatalogCategory; 8] = [
        CatalogCategory::Bed,
        CatalogCategory::ChairTable,
        CatalogCategory::DoorWindow,
        CatalogCategory::Light,
        CatalogCategory::Storage,
        CatalogCategory::Fence,
        CatalogCategory::Workshop,
        CatalogCategory::Decor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            CatalogCategory::Bed => lang::tr("assets.catalog.bed"),
            CatalogCategory::ChairTable => lang::tr("assets.catalog.table_chairs"),
            CatalogCategory::DoorWindow => lang::tr("assets.catalog.doors_windows"),
            CatalogCategory::Light => lang::tr("assets.catalog.lighting"),
            CatalogCategory::Storage => lang::tr("assets.catalog.box"),
            CatalogCategory::Fence => lang::tr("assets.catalog.fence"),
            CatalogCategory::Workshop => lang::tr("assets.catalog.workshops"),
            CatalogCategory::Decor => lang::tr("assets.catalog.decorations"),
        }
    }
}

//单个可放置家具/建筑配件的动态元数据
#[derive(Debug, Clone)]
pub struct CatalogEntry {
    pub resource_id: Option<ResourceId>,
    pub uri: String,
    pub display_name: String,
    pub category: CatalogCategory,
    pub qb_path: String,
    pub icon_path: Option<String>,
    pub scale: f32,
    pub model_origin: Vec3,
    pub model_yaw: f32,
    pub static_pivot: bool,
    pub is_chair: bool,
    pub is_portal: bool,
    pub is_wall_mounted: bool,
    pub blocks_walk: bool,
    pub footprint_xz: IVec3,
    //家具材质的颜色替换和透明/发光样式，来自实体 render_info。
    pub material_remap: Option<crate::color_map::MaterialRemap>,
}

// 从统一物品目录筛选出的可放置家具/门窗/容器/工坊列表
#[derive(Debug, Default)]
pub struct EntityCatalog {
    pub entries: Vec<CatalogEntry>,
    uri_to_index: HashMap<String, usize>,
}

impl EntityCatalog {
    //复用已合并的物品表构建可放置目录。
    pub fn from_resources(resources: &ResourceCatalog, chime: &str) -> Self {
        let mut entries = Vec::new();
        for def in &resources.items {
            let Some(furn) = &def.meta.furniture else {
                continue;
            };
            let cat = classify_category(&def.uri, &def.meta.raw_category, furn);
            //组合模型先把挂点变回局部坐标，静态货位保留原坐标。
            let in_mesh = def.meta.siege_gizmo.is_some() || furn.door.is_some() || def.uri == chime
                || !furn.static_pivot && (furn.workshop.is_some() || furn.is_portal && def.meta.storage.is_none());
            let model_origin = if in_mesh {
                glam::Quat::from_rotation_y(-furn.model_yaw) * furn.model_origin
            } else { furn.model_origin };
            //祝福前后的纪念碑共用原版名称和图标，在放置目录里标清形态。
            let display_name = if def.uri.strip_suffix(":blessed").and_then(|base| resources.find(base))
                .is_some_and(|id| resources.get(id).display_name == def.display_name) {
                lang::trf("ui.hud.blessed_fixture", &[format_args!("{}", def.display_name)])
            } else { def.display_name.clone() };
            entries.push(CatalogEntry {
                resource_id: Some(def.id),
                uri: def.uri.clone(),
                display_name,
                category: cat,
                qb_path: furn.placed_qb.clone(),
                icon_path: def.icon_path.clone(),
                scale: def.scale,
                model_origin,
                model_yaw: furn.model_yaw,
                static_pivot: furn.static_pivot,
                is_chair: furn.is_chair,
                is_portal: furn.is_portal,
                is_wall_mounted: furn.placeable_on_walls && !furn.placeable_on_ground,
                blocks_walk: furn.blocks_walk,
                footprint_xz: furn.footprint,
                material_remap: furn.material_remap.clone(),
            });
        }

        entries.sort_by(|a, b| {
            a.category
                .cmp(&b.category)
                .then_with(|| a.display_name.cmp(&b.display_name))
        });

        let mut uri_to_index = HashMap::with_capacity(entries.len());
        for (idx, e) in entries.iter().enumerate() {
            uri_to_index.insert(e.uri.clone(), idx);
        }

        Self {
            entries,
            uri_to_index,
        }
    }

    pub fn get(&self, uri: &str) -> Option<&CatalogEntry> {
        self.uri_to_index.get(uri).map(|&i| &self.entries[i])
    }
}

fn classify_category(
    alias: &str,
    cat_str: &str,
    furn: &crate::vanilla::items::FurnitureSpec,
) -> CatalogCategory {
    let lower = format!("{alias} {cat_str}").to_ascii_lowercase();
    if furn.workshop.is_some() || cat_str == "workshops" {
        CatalogCategory::Workshop
    } else if lower.contains("fence") || lower.contains("gate") || lower.contains("portcullis") {
        CatalogCategory::Fence
    } else if furn.is_portal || cat_str == "door" || cat_str == "window" {
        CatalogCategory::DoorWindow
    } else if furn.is_bed {
        CatalogCategory::Bed
    } else if furn.is_chair || furn.is_table {
        CatalogCategory::ChairTable
    } else if lower.contains("lantern")
        || lower.contains("lamp")
        || lower.contains("candle")
        || lower.contains("brazier")
        || lower.contains("firepit")
    {
        CatalogCategory::Light
    } else if lower.contains("chest")
        || lower.contains("crate")
        || lower.contains("dresser")
        || lower.contains("shelf")
        || lower.contains("bin")
        || lower.contains("storage")
        || cat_str == "storage"
    {
        CatalogCategory::Storage
    } else {
        CatalogCategory::Decor
    }
}
